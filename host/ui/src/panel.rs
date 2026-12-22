//! The statistics panel: the groups `kymo::stats` makes of the kernel's instances
//! over a range, a table sorted by a column. A group's min, its max and its
//! worst instances each lead to the instance on the timeline.

use crate::meaning::Full;
use crate::palette::Palette;
use crate::timeline::{counted, grouped};
use eframe::egui;
use egui_extras::{Column as Size, TableBuilder};
use kymo::load::Covered;
use kymo::model::{Trace, nearest};
use kymo::stats::{self, Group, Instance, Point, Range, Report};
use std::collections::HashMap;

/// What the kernel found besides its instances, as the report counts it.
pub(crate) struct Found<'a> {
    pub contradictions: &'a [usize],
    /// The elements that are faults.
    pub faults: &'a [usize],
    pub known: &'a Covered,
}

/// The worst instances kept for each group, as kymo stats keeps by default.
const WORST: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Column {
    Subject,
    Metric,
    Count,
    Min,
    P50,
    Mean,
    P99,
    Max,
    Total,
    Share,
    Excluded,
}

impl Column {
    const ALL: [Self; 11] = [
        Self::Subject,
        Self::Metric,
        Self::Count,
        Self::Min,
        Self::P50,
        Self::Mean,
        Self::P99,
        Self::Max,
        Self::Total,
        Self::Share,
        Self::Excluded,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Subject => "subject",
            Self::Metric => "metric",
            Self::Count => "count",
            Self::Min => "min",
            Self::P50 => "p50",
            Self::Mean => "mean",
            Self::P99 => "p99",
            Self::Max => "max",
            Self::Total => "total",
            Self::Share => "share",
            Self::Excluded => "excluded",
        }
    }

    /// What the column holds, for its header's hover.
    fn meaning(self) -> &'static str {
        match self {
            Self::Subject => "The task, handler, mutex or duration; click one for its worst instances",
            Self::Metric => "What is measured; hover one for what it is",
            Self::Count => "The instances counted in the range",
            Self::Min => "The lowest; click it to go to its instance",
            Self::P50 => "The median",
            Self::Mean => "The mean",
            Self::P99 => "The 99th percentile",
            Self::Max => "The highest; click it to go to its instance",
            Self::Total => "The sum of the instances counted",
            Self::Share => "The total over the time the kernel's state is known: a task's CPU share for net",
            Self::Excluded => "The instances left out, at a loss or an overrun write",
        }
    }

    fn numeric(self) -> bool {
        !matches!(self, Self::Subject | Self::Metric)
    }
}

/// Whether a subject is shown, by its kind and its name in full.
type Shown<'a> = &'a dyn Fn(&str, &str) -> bool;

/// What tells a group from the others, whatever the range.
type Key = (&'static str, String, &'static str, Option<String>);

fn key(group: &Group) -> Key {
    (
        group.kind,
        group.subject.clone(),
        group.metric.name,
        group.detail.clone(),
    )
}

pub(crate) struct Panel {
    instances: Vec<Instance>,
    report: Option<(Range, Report)>,
    pub sort: Column,
    pub descending: bool,
    /// The group whose worst instances are listed.
    chosen: Option<Key>,
    /// Whether the groups without an instance in the range are listed.
    pub empty_groups: bool,
    /// The names in full, by kind and name shown; a detail's under the kind
    /// `detail`.
    full: Full,
}

impl Panel {
    fn new(instances: Vec<Instance>) -> Self {
        Self {
            instances,
            report: None,
            sort: Column::Subject,
            descending: false,
            chosen: None,
            empty_groups: false,
            full: HashMap::new(),
        }
    }

    /// The panel, its instances named short, with their names in full
    /// by kind and name shown.
    pub(crate) fn named(instances: Vec<Instance>, full: Full) -> Self {
        Self {
            full,
            ..Self::new(instances)
        }
    }

    /// The report over `range`, computed again only when the range is not
    /// the last one's.
    pub(crate) fn report(&mut self, trace: &Trace, found: Found, range: Range) -> &Report {
        if self.report.as_ref().is_none_or(|(last, _)| *last != range) {
            let found = stats::Found {
                instances: &self.instances,
                contradictions: found.contradictions,
                faults: found.faults,
                known: found.known,
            };
            let report = stats::compute(trace, found, range, WORST);
            self.report = Some((range, report));
        }
        &self.report.as_ref().expect("computed above").1
    }

    /// The range of the report last computed.
    pub(crate) fn range(&self) -> Option<Range> {
        self.report.as_ref().map(|(range, _)| *range)
    }

    /// Sorts by `column`, the other way round when it already sorts by it;
    /// a number highest first, a name in order.
    fn sort_by(&mut self, column: Column) {
        if self.sort == column {
            self.descending = !self.descending;
        } else {
            self.sort = column;
            self.descending = column.numeric();
        }
    }

    /// The groups of `report` in the table's order, those whose subject
    /// `shown` hides left out, and those without an instance unless `empty_groups`
    /// lists them; equals keep the report's.
    fn order(&self, report: &Report, shown: Shown) -> Vec<usize> {
        let mut order: Vec<usize> = (0..report.groups.len())
            .filter(|&n| {
                let group = &report.groups[n];
                let full = self.full.get(&(group.kind, group.subject.clone()));
                (self.empty_groups || group.count > 0 || group.lower_bound())
                    && shown(group.kind, full.unwrap_or(&group.subject))
            })
            .collect();
        order.sort_by(|&a, &b| {
            let (a, b) = (&report.groups[a], &report.groups[b]);
            let ordering = match self.sort {
                Column::Subject => a.subject.cmp(&b.subject),
                Column::Metric => (a.metric.name, &a.detail).cmp(&(b.metric.name, &b.detail)),
                column => sorted(a, column).cmp(&sorted(b, column)),
            };
            if self.descending { ordering.reverse() } else { ordering }
        });
        order
    }

    /// The instance that `point` of `group` starts.
    fn instance(&self, group: &Group, point: &Point) -> Option<&Instance> {
        self.instances.iter().find(|instance| {
            instance.from.element == point.element
                && instance.kind == group.kind
                && instance.metric == group.metric
                && instance.detail == group.detail
                && instance.subject == group.subject
        })
    }

    /// The faults of the range, each described, the table of the groups
    /// `shown` keeps, then the chosen group's worst instances. Returns the
    /// instance clicked, if any.
    pub(crate) fn show(&mut self, ui: &mut egui::Ui, title: &str, faults: &[String], shown: Shown) -> Option<Instance> {
        let Some((_, report)) = &self.report else {
            return None;
        };
        let frequency = report.frequency;
        let mut clicked: Option<(usize, Point)> = None;
        let mut sort = None;
        let mut chosen = None;
        let known = report.known;
        let mut empty = self.empty_groups;
        ui.horizontal(|ui| {
            ui.strong(title);
            ui.label(format!(
                "kernel's state known for {}; {}, {}, {} against the kernel's order, {}",
                stats::duration(report.known, frequency),
                counted(report.losses as u64, "gap", "gaps"),
                counted(report.suspects, "overrun write", "overrun writes"),
                report.contradictions,
                counted(report.faults as u64, "fault", "faults")
            ));
            ui.checkbox(&mut empty, "Groups without instances")
                .on_hover_text("Also list the subjects and metrics with no instance in the range");
        });
        self.empty_groups = empty;
        for fault in faults {
            ui.horizontal(|ui| {
                let (chip, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter().rect_filled(chip, 2.0, Palette::of(ui.visuals()).loss);
                ui.label(egui::RichText::new(fault).monospace());
            });
        }
        ui.separator();
        let order = self.order(report, shown);
        let chosen_group = self
            .chosen
            .as_ref()
            .and_then(|chosen| report.groups.iter().position(|group| key(group) == *chosen))
            .filter(|n| order.contains(n));
        if let Some(n) = chosen_group {
            egui::Panel::right("worst")
                .resizable(true)
                .default_size(340.0)
                .show(ui, |ui| {
                    let group = &report.groups[n];
                    ui.strong(format!("{} {}", group.subject, metric(group)));
                    let Some(distribution) = &group.distribution else {
                        ui.label("no instance in the range");
                        return;
                    };
                    ui.label(format!("the {} worst, then the min:", distribution.worst.len()));
                    egui::ScrollArea::vertical().id_salt("worst").show(ui, |ui| {
                        for point in distribution.worst.iter().chain([&distribution.min]) {
                            let text = format!("{}  at {}", stats::duration(point.value, frequency), at(point));
                            if ui.link(text).clicked() {
                                clicked = Some((n, point.clone()));
                            }
                        }
                    });
                });
        }
        let height = ui.spacing().interact_size.y;
        // A cell's text on one line, centred in its height; a numeric
        // column's cells, header included, at its right.
        let aligned = |ui: &mut egui::Ui, column: Column, add: &mut dyn FnMut(&mut egui::Ui)| {
            let layout = if column.numeric() {
                egui::Layout::right_to_left(egui::Align::Center)
            } else {
                egui::Layout::left_to_right(egui::Align::Center)
            };
            ui.with_layout(layout, add);
        };
        let mut table = TableBuilder::new(ui)
            .id_salt("groups")
            .striped(true)
            .resizable(true)
            .auto_shrink(false)
            // As short as the panel: by default a table takes 200 pixels at least.
            .min_scrolled_height(0.0)
            .column(Size::auto().at_least(120.0).clip(true))
            .column(Size::auto().at_least(220.0).clip(true));
        for _ in &Column::ALL[2..] {
            table = table.column(Size::auto().at_least(60.0));
        }
        table
            .header(height, |mut header| {
                for column in Column::ALL {
                    header.col(|ui| {
                        aligned(ui, column, &mut |ui| {
                            let sorting = self.sort == column;
                            // Room for the triangle, drawn: the fonts have no arrow.
                            let name = if sorting {
                                format!("{}     ", column.name())
                            } else {
                                column.name().to_owned()
                            };
                            let button = ui
                                .add(egui::Button::new(name).selected(sorting))
                                .on_hover_text(column.meaning());
                            if sorting {
                                triangle(ui, button.rect, self.descending);
                            }
                            if button.clicked() {
                                sort = Some(column);
                            }
                        });
                    });
                }
            })
            .body(|body| {
                body.rows(height, order.len(), |mut row| {
                    let n = order[row.index()];
                    let group = &report.groups[n];
                    let picked = chosen_group == Some(n);
                    row.set_selected(picked);
                    row.col(|ui| {
                        aligned(ui, Column::Subject, &mut |ui| {
                            let subject = ui.selectable_label(picked, &group.subject);
                            let subject = match self.full.get(&(group.kind, group.subject.clone())) {
                                Some(full) => subject.on_hover_text(full),
                                None => subject,
                            };
                            if subject.clicked() {
                                chosen = Some(key(group));
                            }
                        });
                    });
                    row.col(|ui| {
                        aligned(ui, Column::Metric, &mut |ui| {
                            let detail = group
                                .detail
                                .as_ref()
                                .and_then(|detail| self.full.get(&("detail", detail.clone())));
                            let label = ui.label(metric(group));
                            let what = meaning(group.metric.name).unwrap_or_default();
                            match detail {
                                Some(full) => label.on_hover_text(format!("{what}\n{full}")),
                                None if !what.is_empty() => label.on_hover_text(what),
                                None => label,
                            };
                        });
                    });
                    for &column in &Column::ALL[2..] {
                        row.col(|ui| {
                            aligned(ui, column, &mut |ui| {
                                let text = cell(group, column, frequency, known);
                                match point(group, column) {
                                    Some(point) => {
                                        if ui.link(text).on_hover_text(at(point)).clicked() {
                                            clicked = Some((n, point.clone()));
                                        }
                                    }
                                    None if column == Column::Excluded => {
                                        ui.label(text).on_hover_text(format!(
                                            "{} at a loss, {} on an overrun write, {} cut by the range",
                                            group.excluded_loss, group.excluded_suspect, group.cut
                                        ));
                                    }
                                    None => {
                                        ui.label(text);
                                    }
                                }
                            });
                        });
                    }
                });
            });
        if let Some(column) = sort {
            self.sort_by(column);
        }
        if chosen.is_some() {
            self.chosen = chosen;
        }
        let (n, point) = clicked?;
        let group = &self.report.as_ref()?.1.groups[n];
        self.instance(group, &point).cloned()
    }
}

/// The value a numeric column sorts by: none, lowest, for a group without
/// an instance counted, or for the share of a metric that has none.
fn sorted(group: &Group, column: Column) -> Option<i64> {
    let distribution = group.distribution.as_ref();
    match column {
        Column::Count => Some(group.count as i64),
        Column::Excluded => Some((group.excluded_loss + group.excluded_suspect) as i64),
        Column::Min => distribution.map(|distribution| distribution.min.value),
        Column::P50 => distribution.map(|distribution| distribution.p50),
        Column::Mean => distribution.map(|distribution| nearest(distribution.mean)),
        Column::P99 => distribution.map(|distribution| distribution.p99),
        Column::Max => distribution.map(|distribution| distribution.max.value),
        Column::Total | Column::Share => distribution
            .filter(|_| column == Column::Total || group.metric.share)
            .map(|distribution| distribution.total),
        Column::Subject | Column::Metric => None,
    }
}

/// What a metric measures, for its hover; none for one this panel does not
/// know.
fn meaning(metric: &str) -> Option<&'static str> {
    Some(match metric {
        "wake_latency" => "A task's activation: from its wake to its first run",
        "response" => "A task's activation: from its wake to its end",
        "net" => {
            "The time running itself: a task's runs in an activation less the handlers in them, a handler's run \
             less the handlers nested in it; its share is the CPU load"
        }
        "gross" => {
            "A task's activation from its first run to its end, preemptions included; a handler's run, the \
             handlers nested in it included"
        }
        "preempted_by_tasks" => "A task's activation: the time other tasks ran in it",
        "preempted_by_handlers" => "A task's activation: the time handlers ran in it",
        "period" => "From a wake of the task, or an entry of the handler, to the next; its spread is the jitter",
        "hold" => "How long the mutex is held",
        "wait" => "How long a task waits for the mutex",
        "adapter_entry" => "The adapter's cost at the handler's entry: from SWO's entry to isr_enter",
        "adapter_exit" => "The adapter's cost at the handler's exit: from isr_exit to SWO's exit",
        "duration" => "From a begin of the application to its end",
        _ => return None,
    })
}

/// The instance a cell leads to: the min's or the max's.
fn point(group: &Group, column: Column) -> Option<&Point> {
    let distribution = group.distribution.as_ref()?;
    match column {
        Column::Min => Some(&distribution.min),
        Column::Max => Some(&distribution.max),
        _ => None,
    }
}

/// A cell of a numeric column: the p99, the max and the total marked "≥"
/// when instances were excluded, as they may have been higher; the share
/// in percent of the time `known`.
fn cell(group: &Group, column: Column, frequency: Option<f64>, known: i64) -> String {
    let bound = if group.lower_bound() { "≥ " } else { "" };
    match column {
        Column::Count => group.count.to_string(),
        Column::Excluded => (group.excluded_loss + group.excluded_suspect).to_string(),
        Column::Subject | Column::Metric => String::new(),
        Column::Share => match group.share(known) {
            Some(share) if group.distribution.is_some() => format!("{bound}{:.1} %", share * 100.0),
            _ => "-".to_owned(),
        },
        column => match sorted(group, column) {
            None => "-".to_owned(),
            Some(value) => {
                let high = matches!(column, Column::P99 | Column::Max | Column::Total);
                format!("{}{}", if high { bound } else { "" }, stats::duration(value, frequency))
            }
        },
    }
}

/// The sort's triangle at the right of a column's button: pointing down
/// when the highest comes first.
fn triangle(ui: &egui::Ui, rect: egui::Rect, descending: bool) {
    let centre = egui::pos2(rect.right() - 12.0, rect.center().y);
    let (tip, base) = if descending { (4.0, -3.0) } else { (-4.0, 3.0) };
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            centre + egui::vec2(0.0, tip),
            centre + egui::vec2(-4.0, base),
            centre + egui::vec2(4.0, base),
        ],
        ui.visuals().widgets.active.fg_stroke.color,
        egui::Stroke::NONE,
    ));
}

fn metric(group: &Group) -> String {
    match &group.detail {
        Some(detail) => format!("{} ({detail})", group.metric.name),
        None => group.metric.name.to_owned(),
    }
}

/// Where an instance starts: its event's index, and its instant, from the
/// first event as the timeline counts it; in a trace of SWO alone, its
/// instant, or its cycles without a frequency.
fn at(point: &Point) -> String {
    let seconds = point.seconds.map(|seconds| format!("{} s", grouped(seconds, 9)));
    match (point.index, seconds) {
        (Some(index), Some(seconds)) => format!("#{index} at {seconds}"),
        (Some(index), None) => format!("#{index}"),
        (None, Some(seconds)) => format!("at {seconds}"),
        (None, None) => format!("at {} cycles", grouped(point.cycles as f64, 0)),
    }
}

#[cfg(test)]
mod tests;
