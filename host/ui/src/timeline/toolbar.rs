//! The toolbar: the capture, the range shown, and the view's controls.

use super::load::{Mode, Statistic};
use super::view::widest;
use super::{Timeline, times};
use crate::values::Values;
use eframe::egui;

impl Timeline {
    pub(super) fn toolbar(&mut self, ui: &mut egui::Ui, files: &mut dyn FnMut(&mut egui::Ui)) {
        ui.horizontal(|ui| {
            files(ui);
            ui.separator();
            ui.strong(&self.capture);
            ui.separator();
            let origin = self.origin();
            let selection = self
                .selection
                .map(|(from, to)| ((from - origin) as f64, (to - origin) as f64));
            let view = (self.start, self.start + self.span);
            // In monospace, every time and the duration padded to the widest
            // the view can reach, so that zooming does not shift what follows.
            let (first, last) = (self.first(), self.last());
            let widest = widest(first, last);
            let width = [first.min(0.0), last + widest]
                .map(|bound| self.time(bound).chars().count())
                .into_iter()
                .max()
                .unwrap_or(0);
            let long = times::short(widest.ceil() as i64, self.frequency()).chars().count();
            let text = range(
                selection,
                view,
                |cycles| format!("{:>width$}", self.time(cycles)),
                |cycles| format!("{:>long$}", times::short(cycles.round() as i64, self.frequency())),
            );
            ui.label(egui::RichText::new(text).monospace())
                .on_hover_text("From, to, and Δ: how long between them");
            if selection.is_some() && ui.button("×").on_hover_text("Clear the selection (Esc)").clicked() {
                self.selection = None;
                self.picked = None;
            }
            ui.separator();
            if ui
                .button("Whole")
                .on_hover_text("Show the whole capture (double click)")
                .clicked()
            {
                self.whole();
            }
            ui.separator();
            let title = if self.filter.active() {
                "Namespaces •"
            } else {
                "Namespaces"
            };
            ui.toggle_value(&mut self.filtering, title)
                .on_hover_text(match self.filter.active() {
                    true => "Show or hide the namespace filter; some namespaces are unticked",
                    false => "Show or hide the namespace filter",
                });
            if let Some(values) = &mut self.values {
                ui.separator();
                let title = format!("Values ({}/{})", values.chosen.len(), values.curves.len());
                ui.menu_button(title, |ui| curves_choice(ui, values))
                    .response
                    .on_hover_text("The numeric fields of the application's events, and the variables the DWT watched, to show as curves");
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                theme_menu(ui);
                if self.meaning.is_some() {
                    ui.separator();
                    mode_choice(ui, &mut self.mode);
                    ui.separator();
                    statistic_choice(ui, &mut self.binning.statistic);
                    ui.separator();
                    ui.add(
                        egui::DragValue::new(&mut self.binning.pixels)
                            .range(1..=256)
                            .suffix(" px"),
                    )
                    .on_hover_text("The narrowest a bin of the load is drawn");
                    ui.label("Bin");
                }
            });
        });
    }
}

/// The range shown, from and to, and how long it lasts: the selection when
/// there is one, else the view; its name padded so that the times stay put.
fn range(
    selection: Option<(f64, f64)>,
    view: (f64, f64),
    time: impl Fn(f64) -> String,
    duration: impl Fn(f64) -> String,
) -> String {
    let (name, (from, to)) = match selection {
        Some(selection) => ("Selection", selection),
        None => ("View", view),
    };
    format!("{name:<9} {} to {}  Δ {}", time(from), time(to), duration(to - from))
}

/// A box per curve the image declares, ticked when shown, in a list that
/// scrolls past the window's height.
fn curves_choice(ui: &mut egui::Ui, values: &mut Values) {
    egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
        for (n, curve) in values.curves.iter().enumerate() {
            let mut shown = values.chosen.contains(&n);
            if ui.checkbox(&mut shown, curve.to_string()).changed() {
                match shown {
                    true => values.chosen.insert(n),
                    false => values.chosen.remove(&n),
                };
            }
        }
    });
}

/// The theme's choices, in a menu named after the one chosen.
pub fn theme_menu(ui: &mut egui::Ui) {
    let choices = [
        (egui::ThemePreference::System, "System"),
        (egui::ThemePreference::Light, "Light"),
        (egui::ThemePreference::Dark, "Dark"),
    ];
    let chosen = ui.ctx().options(|options| options.theme_preference);
    let name = choices
        .iter()
        .find(|(preference, _)| *preference == chosen)
        .map_or("", |(_, name)| name);
    ui.menu_button(format!("Theme: {name}"), |ui| {
        let mut choice = chosen;
        for (preference, name) in choices {
            ui.selectable_value(&mut choice, preference, name);
        }
        if choice != chosen {
            ui.ctx().set_theme(choice);
            ui.close();
        }
    });
}

/// The modes of the kernel's rows, right to left.
fn mode_choice(ui: &mut egui::Ui, mode: &mut Mode) {
    for (choice, name) in [(Mode::Load, "Load"), (Mode::Bars, "Bars"), (Mode::Auto, "Auto")] {
        ui.selectable_value(mode, choice, name);
    }
}

/// The statistic each bin of the load shows, right to left.
fn statistic_choice(ui: &mut egui::Ui, chosen: &mut Statistic) {
    for (statistic, title, meaning) in [
        (Statistic::Max, "Max", "the sub-bin of the largest share"),
        (Statistic::Min, "Min", "the sub-bin of the smallest share"),
        (Statistic::Median, "Median", "the sub-bin of the median share"),
        (Statistic::Mean, "Mean", "its share of the whole bin"),
    ] {
        ui.selectable_value(chosen, statistic, title)
            .on_hover_text(format!("Each bin of the load shows {meaning}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(cycles: f64) -> String {
        format!("{cycles}")
    }

    #[test]
    fn the_range_is_the_selection_when_there_is_one() {
        assert_eq!(range(Some((3.0, 4.0)), (1.0, 9.0), time, time), "Selection 3 to 4  Δ 1");
        assert_eq!(range(None, (1.0, 9.0), time, time), "View      1 to 9  Δ 8");
    }
}
