//! The event list's lines out of the window: a line as text, to copy; the
//! lines listed as CSV, to copy or to save in a file, a line at a time.

use super::Timeline;
use crate::listing::Entry;

impl Timeline {
    /// A line as text: time, index, type and fields, apart by `separator`.
    pub(super) fn line_text(&self, entry: &Entry, separator: &str) -> String {
        let (index, kind, (fields, _), _) = self.cells(entry);
        let time = self.time((entry.cycles - self.origin()) as f64);
        [time, index, kind, fields].join(separator)
    }

    /// The lines of `entries` as CSV, a header first: time in seconds or
    /// cycles, index, type and fields, quoted.
    pub(super) fn csv(&self, entries: &[Entry]) -> String {
        let mut out = Vec::new();
        self.write_csv(entries, &mut out).expect("a Vec takes any write");
        String::from_utf8(out).expect("the CSV is text")
    }

    /// Writes the lines of `entries` as CSV to `out`, a line at a time.
    fn write_csv(&self, entries: &[Entry], out: &mut impl std::io::Write) -> std::io::Result<()> {
        writeln!(out, "time,index,type,fields")?;
        for entry in entries {
            let (index, kind, (fields, _), _) = self.cells(entry);
            let time = (entry.cycles - self.origin()) as f64;
            let time = match self.frequency() {
                Some(hz) => format!("{:.9}", time / hz),
                None => format!("{time:.0}"),
            };
            writeln!(out, "{time},{index},{},{}", quoted(&kind), quoted(&fields))?;
        }
        out.flush()
    }

    /// Saves the lines listed from `from` to `to` cycles as CSV, in the file
    /// a dialog asks for, a line at a time; an error writing it shows in a
    /// dialog too.
    pub(super) fn export(&mut self, from: i64, to: i64) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Export the lines listed")
            .set_file_name(exported(&self.capture))
            .add_filter("CSV", &["csv"])
            .save_file()
        else {
            return;
        };
        let entries = match &self.kept {
            Some(kept) => kept.entries.as_slice(),
            None => self.list.within(from, to),
        };
        let written =
            std::fs::File::create(&path).and_then(|file| self.write_csv(entries, &mut std::io::BufWriter::new(file)));
        if let Err(error) = written {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("Export")
                .set_description(format!("{}: {error}", path.display()))
                .show();
        }
    }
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
}
