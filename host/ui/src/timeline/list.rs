//! The bottom panel: the event list of the range (ADR-072) and, with the kernel's
//! meaning, the statistics.

use super::hover::marked;
use super::status::counted;
use super::times::grouped;
use super::view::centred;
use super::words::Words;
use super::{Kept, Timeline};
use crate::filter::Filter;
use crate::listing::Entry;
use crate::palette::{Palette, Shade};
use eframe::egui;
use egui_extras::{Column, TableBuilder};
use kymo::decode::{self, Decoded};
use kymo::events::Pointee;
use kymo::model::Element;
use std::cell::RefCell;
use std::ops::Range;

/// Whether `filter` keeps an event of a type in the namespace `space`, whose
/// pointers point at subjects in the namespaces `subjects`: one of them
/// ticked is enough.
fn kept<'a>(filter: &Filter, space: &str, mut subjects: impl Iterator<Item = &'a str>) -> bool {
    filter.shown(space) || subjects.any(|subject| filter.shown(subject))
}

/// Whether a line stays: a loss's or a suspect line's, without a `row`,
/// whatever the filters; an event's when the text filter keeps it, as
/// `words` says by its row, and `namespaces` keeps it.
fn stays(row: Option<usize>, words: impl FnOnce(usize) -> bool, namespaces: impl FnOnce(usize) -> bool) -> bool {
    row.is_none_or(|row| words(row) && namespaces(row))
}

/// How many lines the list shows of how many in its range.
fn of_all(shown: u64, all: u64) -> String {
    format!("{} / {}", grouped(shown as f64, 0), counted(all, "line", "lines"))
}

/// The width of the bar that marks a loss or a suspect line, in pixels.
const MARK: f32 = 4.0;
/// The room a cell leaves around its text, in pixels.
const CELL: f32 = 16.0;
/// The width of the text filter's box, in pixels.
const WORDS: f32 = 260.0;

/// A line's fields, and where in them each task is named, with its shade.
type Fields = (String, Vec<(Range<usize>, Shade)>);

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

/// How long the typing pauses before the search reads its words.
const SETTLE: std::time::Duration = std::time::Duration::from_millis(150);

/// The most lines copied as CSV at once: past them, Export writes a file.
const COPIED: usize = 100_000;

/// Whether this frame asks for a copy: Ctrl + C, as the window gives it.
fn copy_asked(input: &egui::InputState) -> bool {
    input.events.iter().any(|event| matches!(event, egui::Event::Copy))
}

/// What to copy: a line, or every line listed.
enum Copy {
    Line(Entry),
    All,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Tab {
    Events,
    Statistics,
}

impl Timeline {
    /// The tabs, when there is more than the list, then the tab chosen.
    pub(super) fn bottom(&mut self, ui: &mut egui::Ui) {
        if self.panel.is_some() {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Events, "Events");
                ui.selectable_value(&mut self.tab, Tab::Statistics, "Statistics");
            });
            ui.separator();
        }
        match self.tab {
            Tab::Statistics if self.panel.is_some() => self.statistics(ui),
            _ => self.list(ui),
        }
    }

    /// Whether the panel shows another range than the timeline's, for the
    /// next frame to show it.
    pub(super) fn behind(&self) -> bool {
        let range = self.range();
        let range = (range.from.unwrap_or_default(), range.to.unwrap_or_default());
        match self.tab {
            Tab::Statistics if self.panel.is_some() => self
                .panel
                .as_ref()
                .is_some_and(|panel| panel.range() != Some(self.range())),
            _ => self.listed != Some(range),
        }
    }

    /// The range's title: the selection's or the view's, whose times the
    /// toolbar gives.
    pub(super) fn range_title(&self, from: i64, to: i64) -> String {
        match self.selection == Some((from, to)) {
            true => "Of the selection (Esc to clear)".to_owned(),
            false => "Of the view (shift-drag to select a range)".to_owned(),
        }
    }

    /// The elements of the range the view had when it last stood still, a
    /// line each, only those scrolled to written. Clicking one goes to it.
    /// An event's fields, a subject by the name its row shows, anything else
    /// as decode names it.
    pub(super) fn fields(&self, event: &Decoded) -> String {
        self.fields_and_tasks(event).0
    }

    /// `fields`, and where in them each task is named, with its shade.
    fn fields_and_tasks(&self, event: &Decoded) -> (String, Vec<(Range<usize>, Shade)>) {
        let symbols = &self.catalogue.symbols;
        let tasks = RefCell::new(Vec::new());
        let shown = |out: &mut String, pointee: &Pointee, address: u64| {
            let meaning = self.meaning.as_ref();
            let from = out.len();
            match meaning.and_then(|meaning| meaning.shown_at(address)) {
                Some(name) => out.push_str(name),
                None => match symbols.name(pointee, address) {
                    Some(name) => out.push_str(&name),
                    None => return false,
                },
            }
            if let Some(meaning) = meaning
                && let Some(task) = meaning.task_at(address)
            {
                tasks.borrow_mut().push((from..out.len(), meaning.shades[task]));
            }
            true
        };
        let mut fields = String::new();
        decode::fields_named(&mut fields, &shown, event);
        (fields, tasks.into_inner())
    }

    /// A line's cells: index, type, fields and where they name tasks; a
    /// loss's or a suspect line's text in the fields; and the type and
    /// fields in full when they differ.
    fn cells(&self, entry: &Entry) -> (String, String, Fields, Option<String>) {
        match &self.trace.elements[entry.element] {
            Element::Event { event, .. } => {
                let (fields, tasks) = self.fields_and_tasks(event);
                let kind = self.rows[self.row_of(event)].name.clone();
                let mut in_full = String::new();
                decode::fields(&mut in_full, &self.catalogue.symbols, event);
                let full = (kind != event.event.name || fields != in_full)
                    .then(|| format!("{}  {in_full}", event.event.name).trim_end().to_owned());
                (event.index.to_string(), kind, (fields, tasks), full)
            }
            other => (
                String::new(),
                String::new(),
                (marked(other).unwrap_or_default(), Vec::new()),
                None,
            ),
        }
    }

    /// The row of an event's type.
    fn row_of(&self, event: &Decoded) -> usize {
        self.ids
            .binary_search(&event.event.id)
            .expect("an event of the catalogue")
    }

    /// A line as text: time, index, type and fields, apart by `separator`.
    fn line_text(&self, entry: &Entry, separator: &str) -> String {
        let (index, kind, (fields, _), _) = self.cells(entry);
        let time = self.time((entry.cycles - self.origin()) as f64);
        [time, index, kind, fields].join(separator)
    }

    /// The lines of `entries` as CSV, a header first: time in seconds or
    /// cycles, index, type and fields, quoted.
    fn csv(&self, entries: &[Entry]) -> String {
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

    fn list(&mut self, ui: &mut egui::Ui) {
        let reveal = self.reveal.take();
        let range = self.range();
        if !self.moving || self.listed.is_none() {
            self.listed = Some((range.from.unwrap_or_default(), range.to.unwrap_or_default()));
        }
        let (from, to) = self.listed.expect("set above");
        ui.horizontal(|ui| self.list_header(ui, from, to));
        let entries = match &self.kept {
            Some(kept) => &kept.entries,
            None => self.list.within(from, to),
        };
        ui.separator();
        let cells = |entry: &Entry| self.cells(entry);
        let height = ui.spacing().interact_size.y;
        let palette = Palette::of(ui.visuals());
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let digit = ui.fonts_mut(|fonts| fonts.glyph_width(&font, '0'));
        // The widest time, the last event's, and the widest index.
        let time = digit * self.time(self.last()).len() as f32 + CELL;
        let index = digit * 10.0 + CELL;
        let names = digit * self.rows.iter().map(|row| row.name.len()).max().unwrap_or_default() as f32 + CELL;
        let text = |ui: &mut egui::Ui, text: String, strong: bool| {
            let text = egui::RichText::new(text).font(font.clone());
            let text = if strong { text.strong() } else { text };
            ui.add(egui::Label::new(text).selectable(false).extend());
        };
        // The fields, each task named in its colour.
        let fields = |ui: &mut egui::Ui, (fields, tasks): Fields| {
            let plain = egui::TextFormat::simple(font.clone(), ui.visuals().text_color());
            let mut job = egui::text::LayoutJob::default();
            let mut at = 0;
            for (range, shade) in tasks {
                job.append(&fields[at..range.start], 0.0, plain.clone());
                let color = palette.task(shade);
                job.append(&fields[range.clone()], 0.0, egui::TextFormat { color, ..plain.clone() });
                at = range.end;
            }
            job.append(&fields[at..], 0.0, plain);
            ui.add(egui::Label::new(job).selectable(false).extend());
        };
        // A cell's text on one line, centred in its height; a number's at
        // the right.
        let right = egui::Layout::right_to_left(egui::Align::Center);
        let left = egui::Layout::left_to_right(egui::Align::Center);
        let mut clicked = None;
        let mut copied = None;
        let listed = entries.len();
        let mut table = TableBuilder::new(ui)
            .id_salt("events")
            .striped(true)
            .resizable(true)
            .sense(egui::Sense::click())
            .auto_shrink(false)
            // As short as the panel: by default a table takes 200 pixels at least.
            .min_scrolled_height(0.0)
            .cell_layout(left)
            .column(Column::initial(time).at_least(CELL))
            .column(Column::initial(index).at_least(CELL))
            .column(Column::initial(names).at_least(CELL).clip(true))
            .column(Column::remainder().clip(true));
        if let Some(element) = reveal
            && let Some(n) = entries.iter().position(|entry| entry.element == element)
        {
            table = table.scroll_to_row(n, Some(egui::Align::Center));
        }
        table
            .header(height, |mut header| {
                header.col(|ui| {
                    ui.with_layout(right, |ui| text(ui, "time".to_owned(), true));
                });
                header.col(|ui| {
                    ui.with_layout(right, |ui| text(ui, "index".to_owned(), true));
                });
                header.col(|ui| {
                    text(ui, "type".to_owned(), true);
                });
                header.col(|ui| {
                    text(ui, "fields".to_owned(), true);
                });
            })
            .body(|body| {
                body.rows(height, entries.len(), |mut row| {
                    let entry = entries[row.index()];
                    row.set_selected(self.chosen == Some(entry.element));
                    let (index, kind, line, full) = cells(&entry);
                    let mark = match self.trace.elements[entry.element] {
                        Element::Lost { .. } => Some(palette.loss),
                        Element::Suspect { .. } => Some(palette.suspect),
                        Element::Event { .. } => None,
                    };
                    let at = self.time((entry.cycles - self.origin()) as f64);
                    row.col(|ui| {
                        if let Some(mark) = mark {
                            let cell = ui.max_rect();
                            let bar = egui::Rect::from_min_size(cell.min, egui::vec2(MARK, cell.height()));
                            ui.painter().rect_filled(bar, 0.0, mark);
                        }
                        ui.with_layout(right, |ui| text(ui, at, false));
                    });
                    row.col(|ui| {
                        ui.with_layout(right, |ui| text(ui, index, false));
                    });
                    row.col(|ui| {
                        text(ui, kind, false);
                    });
                    row.col(|ui| {
                        fields(ui, line);
                    });
                    let response = row.response();
                    let response = match full {
                        Some(full) => response.on_hover_text(full),
                        None => response,
                    };
                    if response.clicked() {
                        clicked = Some(entry);
                    }
                    response.context_menu(|ui| {
                        if ui.button("Copy the line").clicked() {
                            copied = Some(Copy::Line(entry));
                            ui.close();
                        }
                        let all = ui
                            .add_enabled(listed <= COPIED, egui::Button::new("Copy every line listed, as CSV"))
                            .on_disabled_hover_text(format!(
                                "More than {} lines: Export saves them to a file",
                                grouped(COPIED as f64, 0)
                            ));
                        if all.clicked() {
                            copied = Some(Copy::All);
                            ui.close();
                        }
                    });
                });
            });
        // Ctrl + C copies the line chosen, unless a text field has the keyboard:
        // the window turns it into a copy event, not a key.
        if !ui.ctx().egui_wants_keyboard_input()
            && ui.input(copy_asked)
            && let Some(element) = self.chosen
            && let Some(&entry) = entries.iter().find(|entry| entry.element == element)
        {
            copied = Some(Copy::Line(entry));
        }
        match copied {
            Some(Copy::Line(entry)) => ui.ctx().copy_text(self.line_text(&entry, "  ")),
            Some(Copy::All) => ui.ctx().copy_text(self.csv(entries)),
            None => {}
        }
        if let Some(entry) = clicked {
            self.go_to_entry(entry);
        }
    }

    /// The list's title, the text filter, and how many lines it shows: of
    /// how many in the range while a filter leaves some out, the count a
    /// button that clears the text.
    fn list_header(&mut self, ui: &mut egui::Ui, from: i64, to: i64) {
        ui.strong(self.range_title(from, to));
        let typed = ui
            .add(
                egui::TextEdit::singleline(&mut self.words.text)
                    .hint_text("search (Ctrl+F): a word, +required, -left out")
                    .desired_width(WORDS),
            )
            .on_hover_text(
                "Keeps the lines whose type or fields hold one of the plain words, every word after +, \
                 none after -; case aside",
            );
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            typed.request_focus();
        }
        // The words read once the typing pauses: each read may go through
        // every line of the range.
        if typed.changed() {
            self.typed = Some(std::time::Instant::now());
        }
        if let Some(at) = self.typed {
            match SETTLE.checked_sub(at.elapsed()) {
                Some(left) if !left.is_zero() && !typed.lost_focus() => ui.ctx().request_repaint_after(left),
                _ => {
                    self.words.read();
                    self.typed = None;
                }
            }
        }
        self.keep(from, to);
        // The dialog at the next frame, as the window's own dialogs: none
        // blocks the frame that drew the button.
        if self.exporting {
            self.exporting = false;
            self.export(from, to);
        }
        let export = ui
            .button("Export…")
            .on_hover_text("Save the lines listed as CSV: time, index, type and fields");
        if export.clicked() {
            self.exporting = true;
            ui.ctx().request_repaint();
        }
        let all = self.list.within(from, to).len() as u64;
        let Some(kept) = &self.kept else {
            ui.label(counted(all, "line", "lines"));
            return;
        };
        let shown = of_all(kept.entries.len() as u64, all);
        if self.words.active() {
            if ui.button(shown).on_hover_text("Clear the text filter").clicked() {
                self.words.set("");
                self.keep(from, to);
            }
        } else {
            ui.label(shown);
        }
        if self.filter.active() {
            ui.weak("of the namespaces ticked");
        }
    }

    /// Saves the lines listed from `from` to `to` cycles as CSV, in the file
    /// a dialog asks for, a line at a time; an error writing it shows in a
    /// dialog too.
    fn export(&mut self, from: i64, to: i64) {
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

    /// The lines from `from` to `to` cycles the filters keep, none when they
    /// keep all; computed again only when the range or a filter changed.
    fn keep(&mut self, from: i64, to: i64) {
        if !self.filter.active() && !self.words.active() {
            self.kept = None;
            return;
        }
        let generation = self.filter.generation();
        let same = |kept: &Kept| kept.range == (from, to) && kept.generation == generation;
        if self
            .kept
            .as_ref()
            .is_some_and(|kept| same(kept) && kept.words == self.words.read)
        {
            return;
        }
        // The types the words keep on their names alone; the others' events
        // are read against their fields too.
        let types: Vec<bool> = self
            .catalogue
            .events
            .values()
            .map(|event| self.words.keeps(&event.name))
            .collect();
        // Words that only narrow the last ones filter the lines they kept,
        // not the whole range again.
        let narrowed = self.kept.take().filter(|kept| {
            let mut before = Words::default();
            before.set(&kept.words);
            same(kept) && self.words.narrows(&before)
        });
        let entries = match &narrowed {
            Some(kept) => kept.entries.as_slice(),
            None => self.list.within(from, to),
        };
        let entries = entries
            .iter()
            .copied()
            .filter(|entry| self.entry_kept(entry, &types))
            .collect();
        self.kept = Some(Kept {
            range: (from, to),
            generation,
            words: self.words.read.clone(),
            entries,
        });
    }

    /// Whether the filters keep the line of `entry`: a loss or a suspect
    /// line always, an event when the text filter keeps its type, by the
    /// row's entry of `types`, and its type's namespace is ticked or that
    /// of a subject one of its pointers points at.
    fn entry_kept(&self, entry: &Entry, types: &[bool]) -> bool {
        let event = match &self.trace.elements[entry.element] {
            Element::Event { event, .. } => Some(event),
            _ => None,
        };
        let row = event.map(|event| self.row_of(event));
        // An event whose type the words leave out stays when its type and
        // fields together keep it.
        let read = |row: usize| {
            (types[row] && !self.words.excludes()) || {
                let event = event.expect("a row is an event's");
                let text = format!("{} {}", self.catalogue.events[&self.ids[row]].name, self.fields(event));
                self.words.keeps(&text)
            }
        };
        stays(row, read, |row| {
            let spaces = &self.spaces;
            let payload = &event.expect("a row is an event's").payload;
            let subjects = spaces.pointers[row].iter().filter_map(|&(offset, size)| {
                let bytes = payload.get(offset..offset + size)?;
                let address = bytes
                    .iter()
                    .rev()
                    .fold(0u64, |value, byte| value << 8 | u64::from(*byte));
                spaces.at.get(&address).map(String::as_str)
            });
            kept(&self.filter, &spaces.types[row], subjects)
        })
    }

    /// Centres the view on `entry` at the same zoom, marks it on the
    /// timeline and in the list, and scrolls the list to it.
    fn go_to_entry(&mut self, entry: Entry) {
        let at = (entry.cycles - self.origin()) as f64;
        (self.start, self.span) = centred(at, self.span, self.first(), self.last());
        self.picked = Some((entry.cycles, entry.cycles));
        self.chosen = Some(entry.element);
        self.reveal = Some(entry.element);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An event stays when its type's namespace is ticked, or that of one
    /// of the subjects it names; else it leaves.
    #[test]
    fn an_event_stays_by_its_type_or_a_subject() {
        let mut filter = Filter::new(["kymo::opsy", "app::sensors", "app::comms"]);
        filter.toggle(filter.node("kymo").unwrap());
        filter.toggle(filter.node("app::comms").unwrap());
        assert!(kept(&filter, "app::sensors", std::iter::empty()));
        assert!(kept(&filter, "kymo::opsy", ["app::comms", "app::sensors"].into_iter()));
        assert!(!kept(&filter, "kymo::opsy", ["app::comms"].into_iter()));
        assert!(!kept(&filter, "kymo::opsy", std::iter::empty()));
    }

    /// A loss or a suspect line stays when the filters leave out every
    /// type; an event leaves when either filter leaves it out.
    #[test]
    fn a_loss_stays_whatever_the_filters() {
        assert!(stays(None, |_| false, |_| false));
        assert!(stays(Some(0), |_| true, |_| true));
        assert!(!stays(Some(0), |_| false, |_| true));
        assert!(!stays(Some(0), |_| true, |_| false));
    }

    /// The lines as CSV: a header, then each line, its time in cycles
    /// without a frequency, its text quoted, its quotes doubled; a loss's
    /// without index nor type.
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
        assert_eq!(quoted(r#"a "b""#), r#""a ""b""""#);
        assert_eq!(exported("run.kymo"), "run.csv");
        assert_eq!(exported("run"), "run.csv");
    }

    /// Ctrl + C reaches the list as the copy event the window makes of it,
    /// not as a key.
    #[test]
    fn a_copy_is_the_window_s_copy_event() {
        let asked = |events: Vec<egui::Event>| {
            let ctx = egui::Context::default();
            let mut asked = false;
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| asked = ui.input(copy_asked));
            output.textures_delta.clear();
            asked
        };
        assert!(asked(vec![egui::Event::Copy]));
        assert!(!asked(vec![egui::Event::Text("c".to_owned())]));
    }

    #[test]
    fn the_count_is_of_the_lines_shown_and_of_all() {
        assert_eq!(of_all(3, 12580), "3 / 12 580 lines");
        assert_eq!(of_all(12580, 12580), "12 580 / 12 580 lines");
        assert_eq!(of_all(0, 1), "0 / 1 line");
    }
}
