//! Each line shown, and its name: the spans, the load, the events, the
//! durations and the curves, in one mesh; the waits for a mutex hatched;
//! the names cut in their middle to fit, under their headings' guides.

use super::super::Timeline;
use super::super::load::{self, Drawn as Bins};
use super::super::rows::{self, Line};
use super::super::view::View;
use super::Layout;
use crate::band::Layer;
use crate::durations::Durations;
use crate::palette::Palette;
use crate::spans::{Band, Spans};
use crate::values;
use eframe::egui::{self, Color32, FontId, Rect, Stroke};
use kymo::load::Covered;
use kymo::meaning::Span;
use std::sync::Arc;

/// How far each heading indents the names under it, in pixels.
const GUIDE: f32 = 16.0;

/// The width of a heading's mark and the gap after it, in pixels.
const MARK: f32 = 13.0;

/// The height of the bar of a task's time ready, in pixels.
const READY: f32 = 3.0;

/// The radius of a curve's sample, zoomed in, in pixels.
pub(super) const DOT: f32 = 2.5;

/// The gap between the stripes of a hatched span, in pixels.
const HATCH: f32 = 5.0;

/// The opacity of a wait too narrow to hatch.
const THIN: f32 = 0.5;

/// What drawing the lines leaves for what goes over them and for the
/// pointer.
pub(super) struct Drawn {
    /// A mutex's holders, named in their bars wide enough.
    pub owners: Vec<Owner>,
    /// The load drawn, by line: the bins the pointer reads.
    pub rows: Vec<(usize, Vec<Bins>)>,
    /// Whether each name shown was cut.
    pub elided: Vec<bool>,
    /// The bounds of each curve's line: its top and height, its highest and
    /// lowest value.
    pub edges: Vec<(f32, f32, String, String)>,
    /// The handlers' bars scaled: the top of their section's title, and the
    /// share a full bar stands for.
    pub scales: Vec<(f32, String)>,
}

/// A hold's bar, to name its holder in: its columns, its middle, the task.
pub(super) struct Owner {
    pub from: f32,
    pub to: f32,
    pub y: f32,
    pub task: usize,
}

impl Timeline {
    /// Draws each line of `frame` and its name.
    pub(super) fn draw_lines(
        &self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        frame: &Layout,
        open: &kymo::meaning::Spans,
        palette: &Palette,
    ) -> Drawn {
        let (rect, area, view) = (frame.rect, frame.area, &frame.view);
        let visuals = ui.visuals();
        let labels = ui.painter_at(Rect::from_min_max(
            egui::pos2(rect.left(), area.top()),
            egui::pos2(area.left() - 4.0, rect.bottom()),
        ));
        let font = FontId::proportional(13.0);
        let heading = FontId::proportional(11.0);
        // The events and spans of all rows in one mesh: their rectangles sit
        // on whole pixels and need none of the anti-aliasing a shape each
        // would get.
        let mut mesh = egui::Mesh::default();
        let mut bars = Bars {
            mesh: &mut mesh,
            view,
            area,
        };
        let mut drawn = Drawn {
            owners: Vec::new(),
            rows: Vec::new(),
            elided: Vec::new(),
            edges: Vec::new(),
            scales: Vec::new(),
        };
        // The curves' samples, zoomed in; the waits for a mutex, hatched.
        let mut dots: Vec<egui::Pos2> = Vec::new();
        let mut hatched: Vec<Rect> = Vec::new();
        let loaded = self
            .meaning
            .as_ref()
            .is_some_and(|meaning| self.mode.load(load::busiest(meaning, view), view.width));
        let capture = self.bounds.unwrap_or_default();
        let subs = self
            .meaning
            .as_ref()
            .map(|meaning| load::Subs::new(view, self.binning, capture, &meaning.load.cpu));
        let open_durations = self.durations.as_ref().map(Durations::open).unwrap_or_default();
        // The handlers' bars share one scale: the highest bin of any of them
        // in view fills its row, so that a bar's height is its share of the
        // time, the same on every handler's row, and a load of a few percent
        // still shows. Written once, on the section's title.
        let mut handlers: std::collections::HashMap<usize, Vec<Bins>> = std::collections::HashMap::new();
        if let (Some(meaning), Some(subs), true) = (&self.meaning, &subs, loaded) {
            for (n, &line) in frame.lines.iter().enumerate().take(frame.shown) {
                if let Line::Handler(handler) = line
                    && let Some(covered) = meaning.load.handlers.get(handler)
                {
                    handlers.insert(n, load::handler(view, subs, covered));
                }
            }
        }
        let shared = load::scaled(
            handlers
                .values()
                .filter_map(|bins| load::peak(bins))
                .max_by(f64::total_cmp),
        );
        for (n, &line) in frame.lines.iter().enumerate() {
            let (top, height) = frame.row(n);
            if top > area.bottom() {
                break;
            }
            let (font, color) = match line {
                Line::Section(_) => (heading.clone(), visuals.strong_text_color()),
                Line::Group(_) => (font.clone(), visuals.strong_text_color()),
                _ => (font.clone(), visuals.text_color()),
            };
            drawn.elided.push(name(
                &labels,
                frame.name(n),
                rect.left(),
                area.left(),
                (top, height),
                font,
                color,
                visuals,
            ));
            let (high, low) = (top + 4.0, top + height - 4.0);
            let middle = top + height / 2.0;
            let meaning = self.meaning.as_ref();
            if let (Some(meaning), Some(subs)) = (meaning, &subs) {
                let rows = &meaning.load;
                let row = |covered: Option<&Covered>, color: Color32| {
                    covered.map(|covered| (load::row(view, subs, covered), vec![color], None))
                };
                let bins = match line {
                    Line::Cpu if loaded => {
                        // The first task's line on top, as the lines list them.
                        let order: Vec<usize> = rows::tasks(meaning).into_iter().rev().collect();
                        let colors = std::iter::once(palette.interrupt)
                            .chain(order.iter().map(|&task| meaning.task_color(Some(task), palette)))
                            .collect();
                        Some((
                            load::cpu(view, subs, &rows.cpu, &rows.unknown, &order),
                            colors,
                            Some(palette.lost),
                        ))
                    }
                    Line::Task(task) if loaded => row(
                        task.map_or(Some(&rows.idle), |task| rows.tasks.get(task)),
                        meaning.task_color(task, palette),
                    ),
                    Line::Handler(_) if loaded => handlers.remove(&n).map(|bins| (bins, vec![palette.interrupt], None)),
                    Line::Mutex(mutex) if loaded => row(rows.holds.get(mutex), palette.hold),
                    _ => None,
                };
                if let Some((bins, colors, unknown)) = bins {
                    let full = match line {
                        Line::Handler(_) => shared,
                        _ => 1.0,
                    };
                    let bar = load::Bar {
                        rows: (high, low),
                        gap: load::GAP,
                        colors: &colors,
                        unknown,
                        full,
                    };
                    load::paint(bars.mesh, &bins, area, &bar);
                    drawn.rows.push((n, bins));
                    continue;
                }
            }
            match line {
                Line::Section("INTERRUPTS") if loaded && shared < 1.0 => {
                    drawn
                        .scales
                        .push((top, format!("load: full height = {}", percent(shared))));
                }
                Line::Section(_) | Line::Group(_) => {}
                Line::Cpu => {
                    let Some(meaning) = meaning else { continue };
                    for (layer, spans) in meaning.band.layers() {
                        let color = match layer {
                            Layer::Unknown => palette.lost,
                            Layer::Task(task) => meaning.task_color(Some(task), palette),
                            Layer::Handlers => palette.interrupt,
                        };
                        bars.paint(Some(spans), std::iter::empty(), high, low, color);
                    }
                }
                Line::Duration(row, shown) => {
                    let durations = self.durations();
                    let of = &durations.types[row];
                    let open: Vec<_> = open_durations
                        .iter()
                        .filter(|placed| &placed.instance.subject == of)
                        .collect();
                    let used = open.iter().map(|placed| placed.lane + 1).max().unwrap_or(0);
                    for which in 0..durations.lanes[row].len().max(used) {
                        // The last lane shown holds the lanes past it.
                        let (high, low) = rows::lane((high, low), which.min(shown - 1), shown);
                        let open = open
                            .iter()
                            .filter(|placed| placed.lane == which)
                            .map(|placed| crate::durations::span(placed));
                        bars.paint(durations.lanes[row].get(which), open, high, low, palette.event);
                    }
                }
                Line::Value(curve) => {
                    let curve = values::drawn(&self.values().samples[curve], self.values().end, view);
                    if curve.bars.is_empty() {
                        continue;
                    }
                    // From the lowest value at the foot of the line to the
                    // highest at its head; a flat curve in its middle.
                    let range = curve.high - curve.low;
                    let y = |value: f64| match range > 0.0 {
                        true => low - ((value - curve.low) / range) as f32 * (low - high),
                        false => middle,
                    };
                    for bar in &curve.bars {
                        let (head, foot) = (y(bar.high), y(bar.low));
                        let grow = (1.0 - (foot - head)).max(0.0) / 2.0;
                        bars.mesh.add_colored_rect(
                            Rect::from_min_max(
                                egui::pos2(bar.from.max(area.left()), (head - grow).max(high - 1.0)),
                                egui::pos2(bar.to.min(area.right()), (foot + grow).min(low + 1.0)),
                            ),
                            palette.event,
                        );
                    }
                    dots.extend(curve.dots.iter().map(|&(x, value)| egui::pos2(x + 0.5, y(value))));
                    drawn
                        .edges
                        .push((top, height, values::edge(curve.high), values::edge(curve.low)));
                }
                Line::Event(row) => {
                    for (from, to) in self.rows[row].levels.columns(view) {
                        bars.mesh.add_colored_rect(
                            Rect::from_min_max(egui::pos2(from, high), egui::pos2(to, low)),
                            palette.event,
                        );
                    }
                }
                Line::Task(task) => {
                    let Some(meaning) = meaning else { continue };
                    // The time ready, a thin bar at the foot of the row: the
                    // runs, never at the same cycles, are drawn over it.
                    if let Some(ready) = task.and_then(|task| meaning.ready.get(task)) {
                        bars.paint(Some(ready), std::iter::empty(), low - READY, low, palette.ready);
                    }
                    let spans = task.map_or(Some(&meaning.idle), |task| meaning.runs.get(task));
                    let open = open.runs.iter().filter(|run| run.task == task).map(|run| run.span);
                    bars.paint(spans, open, high, low, meaning.task_color(task, palette));
                }
                Line::Handler(handler) => {
                    let Some(meaning) = meaning else { continue };
                    // Depth 0, or unknown, fills the row; a nested handler,
                    // the half below.
                    let depths = meaning.interrupts.get(handler).map_or(&[][..], Vec::as_slice);
                    let row = |interrupt: &kymo::meaning::Interrupt| interrupt.depth.unwrap_or(0);
                    let deepest = depths.len().max(1 + open.interrupts.iter().map(row).max().unwrap_or(0));
                    for depth in 0..deepest {
                        let open = open
                            .interrupts
                            .iter()
                            .filter(|interrupt| interrupt.handler == handler && row(interrupt) == depth)
                            .map(|interrupt| interrupt.span);
                        let high = if depth == 0 { high } else { middle };
                        bars.paint(depths.get(depth), open, high, low, palette.interrupt);
                    }
                }
                Line::Mutex(mutex) => {
                    let Some(meaning) = meaning else { continue };
                    let holders = open.holds.iter().filter(|hold| hold.mutex == mutex);
                    // The waits, hatched over the row once its holds are drawn.
                    for (task, waits) in meaning.waits.get(mutex).into_iter().flatten() {
                        let open = holders
                            .clone()
                            .filter(|hold| hold.waiting && hold.task == *task)
                            .map(|hold| hold.span);
                        let (_, columns) = bars.columns(Some(waits), open);
                        hatched.extend(columns.into_iter().map(|columns| bars.rect(columns, high, low)));
                    }
                    // Waiters not yet in a row: their waits are all open.
                    let in_a_row = |task: usize| {
                        meaning
                            .waits
                            .get(mutex)
                            .is_some_and(|waits| waits.iter().any(|wait| wait.0 == task))
                    };
                    for hold in holders.clone().filter(|hold| hold.waiting && !in_a_row(hold.task)) {
                        let (_, columns) = bars.columns(None, std::iter::once(hold.span));
                        hatched.extend(columns.into_iter().map(|columns| bars.rect(columns, high, low)));
                    }
                    let open: Vec<_> = holders.filter(|hold| !hold.waiting).collect();
                    let closed = meaning.holds.get(mutex);
                    for band in bars.paint(closed, open.iter().map(|hold| hold.span), high, low, palette.hold) {
                        // A band of more spans than pixels is not walked, so
                        // that a frame costs at most its width: a long hold
                        // among them is named once zoomed in.
                        if band.spans.len() as f32 > band.to - band.from {
                            continue;
                        }
                        for n in band.spans {
                            let (from, to, which) = closed.expect("bands come from spans").columns(n, view);
                            let task = meaning.kernel.closed.holds[which].task;
                            drawn.owners.push(Owner {
                                from,
                                to,
                                y: middle,
                                task,
                            });
                        }
                    }
                    for hold in open {
                        let (from, to) = open_columns(hold.span, view);
                        drawn.owners.push(Owner {
                            from,
                            to,
                            y: middle,
                            task: hold.task,
                        });
                    }
                }
            }
        }
        painter.add(egui::Shape::mesh(mesh));
        // A wait too narrow for its stripes is a translucent bar, all of them
        // in one mesh: a pixel's wait each would be a shape each.
        let mut thin = egui::Mesh::default();
        for rect in hatched {
            if rect.width() < 2.0 * HATCH {
                thin.add_colored_rect(rect, palette.wait.gamma_multiply(THIN));
            } else {
                hatch(painter, rect, palette.wait);
            }
        }
        painter.add(egui::Shape::mesh(thin));
        for dot in dots {
            painter.circle_filled(dot, DOT, palette.event);
        }
        drawn
    }
}

/// Draws `name` in the column of names from `left` to `right`, its line
/// from `top` over `height`: its guides, its heading's mark, its text cut in
/// the middle to fit, the end kept, a name's last scopes telling it apart.
/// Whether the text was cut.
#[allow(clippy::too_many_arguments)]
fn name(
    painter: &egui::Painter,
    name: &rows::Name,
    left: f32,
    right: f32,
    (top, height): (f32, f32),
    font: FontId,
    color: Color32,
    visuals: &egui::Visuals,
) -> bool {
    let left = left + 8.0 + name.indent;
    let guide = Stroke::new(1.0, visuals.weak_text_color());
    guides(painter, name, left, (top, top + height), guide);
    let mut x = left + GUIDE * name.depth as f32;
    if let Some((_, folded)) = name.heading {
        // Pointing down when open, right when folded.
        let (centre, half) = (egui::pos2(x + 4.0, top + height / 2.0), 4.0);
        let points = match folded {
            true => vec![
                centre + egui::vec2(-half / 2.0, -half),
                centre + egui::vec2(half, 0.0),
                centre + egui::vec2(-half / 2.0, half),
            ],
            false => vec![
                centre + egui::vec2(-half, -half / 2.0),
                centre + egui::vec2(half, -half / 2.0),
                centre + egui::vec2(0.0, half),
            ],
        };
        painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
        if !folded {
            // On to the guides of what is under it.
            let x = (x + 4.0).round() + 0.5;
            let from = egui::pos2(x, centre.y + half + 2.0);
            painter.line_segment([from, egui::pos2(x, top + height)], guide);
        }
        x += MARK;
    }
    let (galley, cut) = middle_cut(painter, &name.text, font, color, right - 8.0 - x);
    painter.galley(egui::pos2(x, top + (height - galley.size().y) / 2.0), galley, color);
    cut
}

/// Draws the guides of `name`, its column of names starting at `left`, in
/// the line from `top` to `bottom`: down past each heading above its own
/// that has more under it, and down to it from its own heading, then
/// across.
fn guides(painter: &egui::Painter, name: &rows::Name, left: f32, (top, bottom): (f32, f32), stroke: Stroke) {
    if name.depth == 0 {
        return;
    }
    // Under the middle of its heading's mark.
    let x = |depth: usize| (left + GUIDE * depth as f32 + 4.0).round() + 0.5;
    for (depth, &through) in name.guide.through.iter().enumerate() {
        if through {
            painter.line_segment([egui::pos2(x(depth), top), egui::pos2(x(depth), bottom)], stroke);
        }
    }
    let own = x(name.depth - 1);
    let middle = ((top + bottom) / 2.0).round() + 0.5;
    let end = if name.guide.last { middle } else { bottom };
    painter.line_segment([egui::pos2(own, top), egui::pos2(own, end)], stroke);
    painter.line_segment(
        [
            egui::pos2(own, middle),
            egui::pos2(left + GUIDE * name.depth as f32 - 3.0, middle),
        ],
        stroke,
    );
}

/// `text` laid out in `room` pixels at most: whole when it fits, else its
/// start and its end around an ellipsis, a third of the room for the start;
/// and whether it was cut.
fn middle_cut(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    color: Color32,
    room: f32,
) -> (Arc<egui::Galley>, bool) {
    let whole = painter.layout_no_wrap(text.to_owned(), font.clone(), color);
    if whole.size().x <= room {
        return (whole, false);
    }
    let chars: Vec<char> = text.chars().collect();
    let cut = |head: usize, tail: usize| -> String {
        chars[..head]
            .iter()
            .chain(['…'].iter())
            .chain(&chars[chars.len() - tail..])
            .collect()
    };
    let (head, tail) = middle_cut_counts(chars.len(), |head, tail| {
        painter.layout_no_wrap(cut(head, tail), font.clone(), color).size().x <= room
    });
    (painter.layout_no_wrap(cut(head, tail), font, color), true)
}

/// How many characters of a text `count` long to keep at its start and at
/// its end, the most that `fits`, a third of them at the start.
pub(super) fn middle_cut_counts(count: usize, fits: impl Fn(usize, usize) -> bool) -> (usize, usize) {
    let split = |kept: usize| {
        let head = kept / 3;
        (head, kept - head)
    };
    // The most characters kept that fit, by bisection.
    let (mut low, mut high) = (0, count.saturating_sub(1));
    while low < high {
        let middle = (low + high).div_ceil(2);
        let (head, tail) = split(middle);
        if fits(head, tail) {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    split(low)
}

/// A share in percent, to a decimal under ten, to two under one.
fn percent(share: f64) -> String {
    match share {
        _ if share < 0.01 => format!("{:.2} %", share * 100.0),
        _ if share < 0.1 => format!("{:.1} %", share * 100.0),
        _ => format!("{:.0} %", share * 100.0),
    }
}

/// The rectangles of a frame's rows, in one mesh.
struct Bars<'a> {
    mesh: &'a mut egui::Mesh,
    view: &'a View,
    area: Rect,
}

/// The pixel columns `from..to` of an open span.
pub(super) fn open_columns(span: Span, view: &View) -> (f32, f32) {
    (
        view.column(span.from.cycles),
        view.column(span.to.cycles.max(span.from.cycles)) + 1.0,
    )
}

impl Bars<'_> {
    /// Paints a row's closed spans, then its `open` ones, which start after
    /// them, from `high` to `low`; returns the closed spans' bands.
    fn paint(
        &mut self,
        closed: Option<&Spans>,
        open: impl Iterator<Item = Span>,
        high: f32,
        low: f32,
        color: Color32,
    ) -> Vec<Band> {
        let (bands, painted) = self.columns(closed, open);
        for rect in painted {
            self.mesh.add_colored_rect(self.rect(rect, high, low), color);
        }
        bands
    }

    /// A row's closed spans' bands, and the columns they and its `open`
    /// ones, which start after them, cover.
    fn columns(&self, closed: Option<&Spans>, open: impl Iterator<Item = Span>) -> (Vec<Band>, Vec<(f32, f32)>) {
        let view = self.view;
        let bands = closed.map(|spans| spans.bands(view)).unwrap_or_default();
        let mut painted: Vec<(f32, f32)> = bands.iter().map(|band| (band.from, band.to)).collect();
        let right = view.left + view.width as f32;
        for span in open {
            let (from, to) = open_columns(span, view);
            if to < view.left || from >= right {
                continue;
            }
            match painted.last_mut() {
                Some(last) if from <= last.1 => last.1 = last.1.max(to),
                _ => painted.push((from, to)),
            }
        }
        (bands, painted)
    }

    /// The columns `from..to`, within the data, from `high` to `low`.
    fn rect(&self, (from, to): (f32, f32), high: f32, low: f32) -> Rect {
        Rect::from_min_max(
            egui::pos2(from.max(self.area.left()), high),
            egui::pos2(to.min(self.area.right()), low),
        )
    }
}

/// `rect` hatched in `color`: outlined, and striped across at 45°.
fn hatch(painter: &egui::Painter, rect: Rect, color: Color32) {
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    painter.rect_stroke(rect, 0.0, Stroke::new(1.0, color), egui::StrokeKind::Inside);
    let height = rect.height();
    let mut x = (rect.left() / HATCH).floor() * HATCH - height;
    while x < rect.right() {
        painter.line_segment(
            [egui::pos2(x, rect.bottom()), egui::pos2(x + height, rect.top())],
            Stroke::new(1.0, color),
        );
        x += HATCH;
    }
}
