//! The event list's lines out of the window: a line as text, to copy; the
//! lines listed as CSV, to copy or to save in a file. The CSV is written on
//! a thread of its own, from what it needs taken from the timeline (`Lines`),
//! its progress shown and cancelled from the list's header.

use super::Timeline;
use super::status::counted;
use crate::listing::Entry;
use eframe::egui;
use kymo::decode::{self, Decoded};
use kymo::events::{Catalogue, Pointee};
use kymo::model::{Element, Trace};
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};

/// What a thread needs to write the lines as CSV, away from the timeline.
pub(super) struct Lines {
    trace: Arc<Trace<'static>>,
    catalogue: &'static Catalogue,
    /// The cycles the times count from, and their frequency.
    origin: i64,
    frequency: Option<f64>,
    /// The event types, as their rows name them, by their place among
    /// `ids`.
    ids: Vec<u16>,
    kinds: Vec<String>,
    short: Arc<crate::names::Short>,
    /// The names shown of the kernel's subjects, by address.
    subjects: HashMap<u64, String>,
}

/// Where the lines go: a file, or the clipboard.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Target {
    File(PathBuf),
    Clipboard,
}

/// The lines being written on a thread of their own: where, how many of
/// how many, a flag that stops it, and what it gives once done: the text,
/// for the clipboard.
pub(super) struct Writing {
    target: Target,
    total: usize,
    written: Arc<AtomicUsize>,
    cancelled: Arc<AtomicBool>,
    done: mpsc::Receiver<Result<Option<String>, String>>,
}

/// A writing let go, its capture closed or another writing in its place,
/// stops at its next batch: nobody waits for it.
impl Drop for Writing {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// How many lines a thread writes between two looks at its flag.
const BATCH: usize = 4096;

/// Why a writing stopped before its end: it was cancelled.
const CANCELLED: &str = "cancelled";

impl Lines {
    /// An event's fields, a subject by the name its row shows, any other
    /// symbol by its short name: as the list shows them.
    fn fields(&self, event: &Decoded) -> String {
        let symbols = &self.catalogue.symbols;
        let names = |out: &mut String, pointee: &Pointee, address: u64| match self.subjects.get(&address) {
            Some(name) => {
                out.push_str(name);
                true
            }
            None => symbols
                .name(pointee, address)
                .map(|name| out.push_str(&self.short.text(&name)))
                .is_some(),
        };
        let mut fields = String::new();
        decode::fields_named(&mut fields, &names, event);
        fields
    }

    /// Writes `entries` as CSV to `out`, a header first: time in seconds or
    /// cycles, index, type and fields, quoted; `written` counting the lines,
    /// until `cancelled` is set.
    fn write(
        &self,
        entries: &[Entry],
        out: &mut impl Write,
        written: &AtomicUsize,
        cancelled: &AtomicBool,
    ) -> std::io::Result<()> {
        writeln!(out, "time,index,type,fields")?;
        for (n, entry) in entries.iter().enumerate() {
            if n % BATCH == 0 {
                written.store(n, Ordering::Relaxed);
                if cancelled.load(Ordering::Relaxed) {
                    return Err(std::io::Error::other(CANCELLED));
                }
            }
            let time = (entry.cycles - self.origin) as f64;
            let time = match self.frequency {
                Some(hz) => format!("{:.9}", time / hz),
                None => format!("{time:.0}"),
            };
            match &self.trace.elements[entry.element] {
                Element::Event { event, .. } => {
                    let row = self
                        .ids
                        .binary_search(&event.event.id)
                        .expect("an event of the catalogue");
                    let (kind, fields) = (&self.kinds[row], self.fields(event));
                    writeln!(out, "{time},{},{},{}", event.index, quoted(kind), quoted(&fields))?;
                }
                other => {
                    let text = super::hover::marked(other).unwrap_or_default();
                    writeln!(out, "{time},,\"\",{}", quoted(&text))?;
                }
            }
        }
        written.store(entries.len(), Ordering::Relaxed);
        out.flush()
    }
}

impl Timeline {
    /// What a thread needs to write the lines.
    fn csv_lines(&self) -> Lines {
        Lines {
            trace: self.trace.clone(),
            catalogue: self.catalogue,
            origin: self.origin(),
            frequency: self.frequency(),
            ids: self.ids.clone(),
            kinds: self.rows.iter().map(|row| row.name.clone()).collect(),
            short: self.short.clone(),
            subjects: self
                .meaning
                .as_ref()
                .map(|meaning| meaning.shown_by_address())
                .unwrap_or_default(),
        }
    }

    /// A line as text: time, index, type and fields, apart by `separator`.
    pub(super) fn line_text(&self, entry: &Entry, separator: &str) -> String {
        let (index, kind, (fields, _), _) = self.cells(entry);
        let time = self.time((entry.cycles - self.origin()) as f64);
        [time, index, kind, fields].join(separator)
    }

    /// The lines of `entries` as CSV, written here: for the tests.
    #[cfg(test)]
    pub(super) fn csv(&self, entries: &[Entry]) -> String {
        let mut out = Vec::new();
        let (written, cancelled) = (AtomicUsize::new(0), AtomicBool::new(false));
        self.csv_lines()
            .write(entries, &mut out, &written, &cancelled)
            .expect("a Vec takes any write");
        String::from_utf8(out).expect("the CSV is text")
    }

    /// Writes `entries` as CSV to `target` on a thread of their own, in
    /// place of any writing; `ctx` repainted once it is done.
    pub(super) fn write_lines(&mut self, entries: Vec<Entry>, target: Target, ctx: &egui::Context) {
        self.cancel_writing();
        let lines = self.csv_lines();
        let written = Arc::new(AtomicUsize::new(0));
        let cancelled = Arc::new(AtomicBool::new(false));
        let (done, receiver) = mpsc::channel();
        let (thread_written, thread_cancelled) = (written.clone(), cancelled.clone());
        let (thread_target, ctx) = (target.clone(), ctx.clone());
        let total = entries.len();
        std::thread::spawn(move || {
            let result = match &thread_target {
                Target::File(path) => std::fs::File::create(path)
                    .and_then(|file| {
                        let mut out = std::io::BufWriter::new(file);
                        lines.write(&entries, &mut out, &thread_written, &thread_cancelled)
                    })
                    .map(|()| None)
                    .inspect_err(|_| {
                        // A file cut short is no export: it goes.
                        let _ = std::fs::remove_file(path);
                    }),
                Target::Clipboard => {
                    let mut out = Vec::new();
                    lines
                        .write(&entries, &mut out, &thread_written, &thread_cancelled)
                        .map(|()| Some(String::from_utf8_lossy(&out).into_owned()))
                }
            };
            // The window gone, nobody waits for the result.
            let _ = done.send(result.map_err(|error| error.to_string()));
            ctx.request_repaint();
        });
        self.written = None;
        self.writing = Some(Writing {
            target,
            total,
            written,
            cancelled,
            done: receiver,
        });
    }

    /// Stops the writing, if any, at its next batch of lines: let go, it
    /// sets its flag.
    pub(super) fn cancel_writing(&mut self) {
        self.writing = None;
    }

    /// The writing's progress in the list's header, and a button to cancel
    /// it; once done, what it gave: the text copied, or a word on the file
    /// written, or why it was not.
    pub(super) fn writing_ui(&mut self, ui: &mut egui::Ui) {
        if let Some(writing) = &self.writing {
            match writing.done.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    let written = writing.written.load(Ordering::Relaxed);
                    let share = 100 * written / writing.total.max(1);
                    let what = match &writing.target {
                        Target::File(path) => format!("Exporting to {}", file_name(path)),
                        Target::Clipboard => "Copying".to_owned(),
                    };
                    ui.spinner();
                    ui.label(format!("{what}: {share} %"));
                    if ui.button("Cancel").clicked() {
                        self.cancel_writing();
                    }
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                    return;
                }
                result => {
                    let result = result.unwrap_or_else(|_| Err("the writing stopped".to_owned()));
                    let lines = counted(writing.total as u64, "line", "lines");
                    self.written = Some(match (result, &writing.target) {
                        (Ok(Some(text)), _) => {
                            ui.ctx().copy_text(text);
                            Ok(format!("{lines} copied"))
                        }
                        (Ok(None), Target::File(path)) => Ok(format!("{lines} exported to {}", file_name(path))),
                        (Ok(None), Target::Clipboard) => Ok(format!("{lines} copied")),
                        (Err(error), _) => Err(error),
                    });
                    self.writing = None;
                }
            }
        }
        match &self.written {
            Some(Ok(done)) => {
                ui.weak(done);
            }
            Some(Err(error)) => {
                ui.colored_label(ui.visuals().error_fg_color, format!("Not exported: {error}"));
            }
            None => {}
        }
    }

    /// Asks where to save the lines listed from `from` to `to` cycles as
    /// CSV, then writes them there on a thread of their own.
    pub(super) fn export(&mut self, from: i64, to: i64, ctx: &egui::Context) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Export the lines listed")
            .set_file_name(exported(&self.capture))
            .add_filter("CSV", &["csv"])
            .save_file()
        else {
            return;
        };
        let entries = match &self.kept {
            Some(kept) => kept.entries.clone(),
            None => self.list.within(from, to).to_vec(),
        };
        self.write_lines(entries, Target::File(path), ctx);
    }
}

/// A path's file name, for a word on it.
fn file_name(path: &std::path::Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// A field of a CSV line, quoted, its quotes doubled.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// The file a capture's lines are exported to by default: its name, the
/// extension CSV's.
fn exported(capture: &str) -> String {
    std::path::Path::new(capture)
        .with_extension("csv")
        .display()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lines as CSV: a header, then each line, its time in cycles
    /// without a frequency, its text quoted, its quotes doubled; a loss's
    /// without index nor type. A line copied reads the same, apart by
    /// spaces.
    #[test]
    fn the_lines_read_as_csv() {
        let timeline = crate::timeline::jump::tests::timeline(&[Some(1000), None, Some(1500)]);
        let entries = timeline.list.within(i64::MIN, i64::MAX);
        let csv = timeline.csv(entries);
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines.len(), 4, "{csv}");
        assert_eq!(lines[0], "time,index,type,fields");
        assert!(lines[1].starts_with("0,0,\""), "{csv}");
        assert!(lines[2].starts_with("0,,\"\",\"gap between indexes 0 and 3"), "{csv}");
        assert!(lines[3].starts_with("500,2,\""), "{csv}");
        assert!(timeline.line_text(&entries[2], "  ").starts_with("500 cycles  2  "));
        assert_eq!(quoted(r#"a "b""#), r#""a ""b""""#);
        assert_eq!(exported("run.kymo"), "run.csv");
        assert_eq!(exported("run"), "run.csv");
    }

    /// Written on a thread, the lines reach the file, the same as written
    /// here; cancelled, the writing stops and leaves no file.
    #[test]
    fn the_lines_are_written_on_a_thread_and_cancelled() {
        let mut timeline = crate::timeline::jump::tests::timeline(&[Some(1000), None, Some(1500)]);
        let entries = timeline.list.within(i64::MIN, i64::MAX).to_vec();
        let directory = std::env::temp_dir().join(format!("kymo-ui-export-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("run.csv");
        let ctx = egui::Context::default();
        timeline.write_lines(entries.clone(), Target::File(path.clone()), &ctx);
        let writing = timeline.writing.take().expect("a writing");
        let result = writing.done.recv().expect("a result");
        assert_eq!(result, Ok(None));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), timeline.csv(&entries));
        // Cancelled before it starts: it stops at its first batch.
        let lines = timeline.csv_lines();
        let (written, cancelled) = (AtomicUsize::new(0), AtomicBool::new(true));
        let error = lines
            .write(&entries, &mut Vec::new(), &written, &cancelled)
            .unwrap_err();
        assert_eq!(error.to_string(), CANCELLED);
    }
}
