//! The status bar, and the times and durations it and the hovers print.

use super::{Timeline, times};
use crate::palette::Palette;
use eframe::egui;

impl Timeline {
    /// `cycles` as a duration, in seconds when the frequency is known.
    pub(super) fn duration(&self, cycles: i64) -> String {
        match self.frequency() {
            Some(_) => format!(
                "{} ({} cycles)",
                times::short(cycles, self.frequency()),
                times::grouped(cycles as f64, 0)
            ),
            None => times::short(cycles, None),
        }
    }

    /// The status bar's segments: the counts in weak text, what may be wrong
    /// in the colour of its mark, then the frame's cost.
    pub(super) fn status(&mut self, ui: &mut egui::Ui) {
        let palette = Palette::of(ui.visuals());
        // `text` in `color` when `warn`, weak otherwise; when `warn`, a
        // button that goes to the next one, `hint` saying so.
        let segment = |ui: &mut egui::Ui, text: String, warn: bool, color, hint: &str| {
            let text = egui::RichText::new(text);
            if warn {
                ui.add(egui::Button::new(text.color(color)).frame(false))
                    .on_hover_text(hint)
                    .clicked()
            } else {
                ui.label(text.weak());
                false
            }
        };
        ui.label(counted(self.events as u64, "event", "events"));
        ui.separator();
        let gaps = format!(
            "{} ({} lost)",
            counted(self.losses as u64, "gap", "gaps"),
            counted(self.lost, "slot", "slots")
        );
        let next = "Go to the next one after the middle of the view";
        if segment(ui, gaps, self.losses > 0, palette.loss, next) {
            let starts = self.losses();
            self.jump(&starts, true);
        }
        if self.suspects > 0 {
            ui.separator();
            let writes = counted(self.suspects, "write", "writes");
            let text = format!("{writes} overrun: nearby events may be wrong");
            if segment(ui, text, true, palette.suspect, next) {
                let starts = self.suspect_starts();
                self.jump(&starts, true);
            }
        }
        if let Some(meaning) = &self.meaning {
            ui.separator();
            let against = meaning.kernel.contradictions.len();
            let text = format!("{against} against the kernel's order");
            if segment(ui, text, against > 0, palette.suspect, next) {
                let starts = self.contradictions();
                self.jump(&starts, true);
            }
        }
        ui.separator();
        let frequency = match (self.frequency(), self.trace.measured) {
            (Some(hz), Some((measured, _))) if hz == measured => format!("{} Hz measured", hz.round()),
            (Some(hz), _) => format!("{} Hz", hz.round()),
            (None, _) => "no frequency: in cycles".to_owned(),
        };
        segment(ui, frequency, false, palette.loss, "");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(egui::Button::new("? Shortcuts").frame(false))
                .on_hover_text("The keys and gestures of the timeline (?)")
                .clicked()
            {
                self.shortcuts = !self.shortcuts;
            }
            // The frame's cost, measured only.
            if self.measure.is_some() {
                ui.separator();
                ui.weak(format!("laid out in {:.2} ms", self.painted));
            }
        });
    }

    /// `cycles` from the origin, as seconds when the frequency is known.
    pub(super) fn time(&self, cycles: f64) -> String {
        times::time(cycles, self.frequency())
    }
}

/// `n`, its digits grouped by three, and the noun that counts it: `one`
/// for 1, `many` otherwise.
pub(crate) fn counted(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", times::grouped(n as f64, 0), if n == 1 { one } else { many })
}
