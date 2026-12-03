//! Bookmarks: instants named by the user (M), to come back to and to point
//! a colleague at. They are kept for the next runs, by capture, and drawn in
//! the ruler.

use super::Timeline;
use super::view::centred;
use eframe::egui;

/// An instant marked: its cycles, absolute, and its name.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Bookmark {
    pub cycles: i64,
    pub name: String,
}

/// The bookmarks as saved: a line each, its cycles then a tab then its name.
pub(super) fn saved(bookmarks: &[Bookmark]) -> String {
    bookmarks
        .iter()
        .map(|bookmark| format!("{}\t{}", bookmark.cycles, bookmark.name.replace(['\t', '\n'], " ")))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The bookmarks `saved` keeps, by time; a line that does not read is left
/// out.
pub(super) fn restored(saved: &str) -> Vec<Bookmark> {
    let mut bookmarks: Vec<Bookmark> = saved
        .lines()
        .filter_map(|line| {
            let (cycles, name) = line.split_once('\t')?;
            Some(Bookmark {
                cycles: cycles.parse().ok()?,
                name: name.to_owned(),
            })
        })
        .collect();
    bookmarks.sort_by_key(|bookmark| bookmark.cycles);
    bookmarks
}

/// The key a capture's bookmarks are saved under.
pub(super) fn key(capture: &str) -> String {
    format!("bookmarks of {capture}")
}

impl Timeline {
    /// Marks the instant `cycles`, absolute, named after how many bookmarks
    /// came before it.
    pub(super) fn bookmark(&mut self, cycles: i64) {
        let name = format!("mark {}", self.bookmarks.len() + 1);
        let at = self.bookmarks.partition_point(|bookmark| bookmark.cycles <= cycles);
        self.bookmarks.insert(at, Bookmark { cycles, name });
    }

    /// The menu of the bookmarks: each one's name, to edit, its time, a
    /// button to go to it and one to remove it.
    pub(super) fn bookmarks_menu(&mut self, ui: &mut egui::Ui) {
        if self.bookmarks.is_empty() {
            ui.label("None yet: press M over the timeline to mark the instant under the pointer.");
            return;
        }
        let origin = self.origin();
        let frequency = self.frequency();
        let mut go = None;
        let mut removed = None;
        egui::Grid::new("bookmarks").num_columns(4).show(ui, |ui| {
            for (n, bookmark) in self.bookmarks.iter_mut().enumerate() {
                ui.add(egui::TextEdit::singleline(&mut bookmark.name).desired_width(160.0));
                ui.monospace(super::times::time((bookmark.cycles - origin) as f64, frequency));
                if ui.button("Go").clicked() {
                    go = Some(bookmark.cycles);
                }
                if ui.button("×").on_hover_text("Remove it").clicked() {
                    removed = Some(n);
                }
                ui.end_row();
            }
        });
        if let Some(cycles) = go {
            let at = (cycles - origin) as f64;
            (self.start, self.span) = centred(at, self.span, self.first(), self.last());
            ui.close();
        }
        if let Some(n) = removed {
            self.bookmarks.remove(n);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Saved then restored, the bookmarks come back the same, by time; a
    /// line that does not read is left out, and a name keeps to its line.
    #[test]
    fn bookmarks_come_back_as_saved() {
        let bookmarks = vec![
            Bookmark {
                cycles: 10,
                name: "wake late".to_owned(),
            },
            Bookmark {
                cycles: -5,
                name: "a\tb".to_owned(),
            },
        ];
        let text = saved(&bookmarks);
        let back = restored(&format!("{text}\nnot a bookmark"));
        assert_eq!(
            back,
            [
                Bookmark {
                    cycles: -5,
                    name: "a b".to_owned()
                },
                bookmarks[0].clone()
            ]
        );
    }
}
