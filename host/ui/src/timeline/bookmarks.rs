//! Bookmarks: instants named by the user (M), to come back to and to point
//! a colleague at. They are kept for the next runs, by capture, the capture
//! told by its content and not its name, and drawn in the ruler.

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

/// The key the bookmarks of a capture are saved under: its name, for who
/// reads the file, and the fingerprint of its content, so that another
/// capture of the same name has its own.
pub(super) fn key(capture: &str, fingerprint: u64) -> String {
    format!("bookmarks of {capture} {fingerprint:016x}")
}

/// The name of the next bookmark among `bookmarks`: `mark n`, past the
/// highest `n` they hold.
pub(super) fn next_name(bookmarks: &[Bookmark]) -> String {
    let highest = bookmarks
        .iter()
        .filter_map(|bookmark| bookmark.name.strip_prefix("mark ")?.parse::<usize>().ok())
        .max()
        .unwrap_or(0);
    format!("mark {}", highest + 1)
}

impl Timeline {
    /// Marks the instant `cycles`, absolute, after those at the same cycles.
    pub(super) fn bookmark(&mut self, cycles: i64) {
        let name = next_name(&self.bookmarks);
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

    /// A new bookmark is named past the highest number held, so that none
    /// shares a name after one is removed.
    #[test]
    fn a_new_bookmark_takes_a_name_of_its_own() {
        let named = |names: &[&str]| -> Vec<Bookmark> {
            names
                .iter()
                .map(|name| Bookmark {
                    cycles: 0,
                    name: (*name).to_owned(),
                })
                .collect()
        };
        assert_eq!(next_name(&[]), "mark 1");
        assert_eq!(next_name(&named(&["mark 2"])), "mark 3");
        assert_eq!(next_name(&named(&["wake", "mark 1", "mark x"])), "mark 2");
    }

    /// Two captures of one name keep their bookmarks apart.
    #[test]
    fn the_key_tells_captures_of_one_name_apart() {
        assert_ne!(key("run.kcap", 1), key("run.kcap", 2));
        assert!(key("run.kcap", 1).contains("run.kcap"));
    }
}
