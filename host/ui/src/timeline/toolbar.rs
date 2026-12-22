//! The toolbar: the capture, the range shown, and the view's controls.

use super::load::{Mode, Statistic};
use super::view::widest;
use super::{Timeline, times};
use crate::values::Values;
use eframe::egui;
use kymo::model::nearest;

impl Timeline {
    /// The toolbar's controls in a row, wrapped onto a second one in a
    /// narrow window rather than drawn over each other.
    pub(super) fn toolbar(&mut self, ui: &mut egui::Ui, files: &mut dyn FnMut(&mut egui::Ui)) {
        ui.horizontal_wrapped(|ui| {
            files(ui);
            ui.separator();
            ui.strong(&self.capture);
            ui.separator();
            let origin = self.origin();
            let selection = self
                .selection
                .map(|(from, to)| ((from - origin) as f64, (to - origin) as f64));
            let view = (self.start, self.start + self.span);
            let (time, duration) = self.range_texts();
            let text = range(selection, view, time, duration);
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
            ui.separator();
            let title = format!("Bookmarks ({})", self.bookmarks.len());
            ui.menu_button(title, |ui| self.bookmarks_menu(ui))
                .response
                .on_hover_text("The instants marked with M, kept for this capture");
            if self.meaning.is_some() {
                ui.separator();
                let title = format!("Rows: {}", self.mode.name());
                ui.menu_button(title, |ui| self.display(ui))
                    .response
                    .on_hover_text("How the kernel's rows are drawn: spans, or their load per bin");
            }
            ui.separator();
            theme_menu(ui);
        });
    }

    /// A time and a duration of the toolbar's range, from cycles, each
    /// padded to the widest the view can reach, so that in monospace zooming
    /// does not shift what follows: the time to the earliest and the latest
    /// a view shows, the duration to the widest view's or to three digits
    /// and three decimals of a finer unit.
    fn range_texts(&self) -> (impl Fn(f64) -> String + '_, impl Fn(f64) -> String + '_) {
        let (first, last) = (self.first(), self.last());
        let widest = widest(first, last);
        let width = [first.min(0.0), last + widest]
            .map(|bound| self.time(bound).chars().count())
            .into_iter()
            .max()
            .unwrap_or(0);
        let finer = if self.frequency().is_some() {
            "999.999 ms".chars().count()
        } else {
            0
        };
        let long = times::short(nearest(widest.ceil()), self.frequency())
            .chars()
            .count()
            .max(finer);
        (
            move |cycles: f64| format!("{:>width$}", self.time(cycles)),
            move |cycles: f64| format!("{:>long$}", times::short(nearest(cycles), self.frequency())),
        )
    }

    /// The menu of how the kernel's rows are drawn: the mode, then, for the
    /// load, the statistic of a bin and its width.
    fn display(&mut self, ui: &mut egui::Ui) {
        let inactive = self.inactive();
        ui.add_enabled(
            inactive > 0 || self.quiet,
            egui::Checkbox::new(&mut self.quiet, format!("Lines without activity ({inactive})")),
        )
        .on_hover_text(
            "Show the tasks, handlers and mutexes with no span in the capture: a handler the adapter traces \
             where SWO traces it too, a task never run",
        );
        ui.separator();
        ui.label(egui::RichText::new("Drawn as").weak());
        mode_choice(ui, &mut self.mode);
        ui.separator();
        let loaded = self.mode != Mode::Bars;
        ui.add_enabled_ui(loaded, |ui| {
            ui.label(egui::RichText::new("Each bin of the load shows").weak());
            statistic_choice(ui, &mut self.binning.statistic);
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Bin, at least");
                ui.add(
                    egui::DragValue::new(&mut self.binning.pixels)
                        .range(1..=256)
                        .suffix(" px"),
                )
                .on_hover_text("The narrowest a bin of the load is drawn");
            });
        })
        .response
        .on_disabled_hover_text("Bars draws every span: no load to bin");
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
pub(crate) fn theme_menu(ui: &mut egui::Ui) {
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

/// The modes of the kernel's rows, a line each.
fn mode_choice(ui: &mut egui::Ui, mode: &mut Mode) {
    for (choice, meaning) in [
        (
            Mode::Auto,
            "bars zoomed in, the load once a row shows more than a span per 4 pixels",
        ),
        (Mode::Bars, "every span, at any zoom"),
        (Mode::Load, "the share of each bin, at any zoom"),
    ] {
        ui.radio_value(mode, choice, choice.name()).on_hover_text(meaning);
    }
}

/// The statistic each bin of the load shows, a line each.
fn statistic_choice(ui: &mut egui::Ui, chosen: &mut Statistic) {
    for (statistic, meaning) in [
        (Statistic::Mean, "its share of the whole bin"),
        (Statistic::Median, "the sub-bin of the median share"),
        (Statistic::Min, "the sub-bin of the smallest share"),
        (Statistic::Max, "the sub-bin of the largest share"),
    ] {
        ui.radio_value(chosen, statistic, statistic.name())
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

    /// The range's text is as wide at any zoom, in seconds or in cycles.
    #[test]
    fn the_range_keeps_its_width_at_any_zoom() {
        for frequency in [None, Some(1e9)] {
            let mut timeline = crate::timeline::jump::tests::timeline(&[Some(0), Some(30_000_000_000)]);
            std::sync::Arc::get_mut(&mut timeline.trace)
                .expect("the trace shared with no thread")
                .frequency = frequency;
            let widths: Vec<usize> = [100.0, 999_999.6, 1_234_567.0, 30e9]
                .into_iter()
                .map(|span| {
                    let (time, duration) = timeline.range_texts();
                    range(None, (0.0, span), &time, &duration).chars().count()
                })
                .collect();
            assert!(
                widths.windows(2).all(|pair| pair[0] == pair[1]),
                "{frequency:?}: {widths:?}"
            );
        }
    }
}
