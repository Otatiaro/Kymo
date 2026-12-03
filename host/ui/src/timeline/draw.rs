//! A frame of the timeline: the view moved by the pointer, then every line drawn.

use super::load::{self, Drawn};
use super::rows;
use super::rows::Line;
use super::view::{View, edged, ticks};
use super::{LABELS, RULER, Timeline};
use crate::band::Layer;
use crate::durations::Durations;
use crate::palette::{BAND, Palette};
use crate::spans::{Band, Spans};
use crate::values;
use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Stroke};
use kymo::load::Covered;
use kymo::meaning::Span;
use kymo::model::Element;
use std::time::Instant;

impl Timeline {
    pub(super) fn timeline(&mut self, ui: &mut egui::Ui) {
        let began = Instant::now();
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        let area = Rect::from_min_max(egui::pos2(rect.left() + LABELS, rect.top() + RULER), rect.max);
        let width = f64::from(area.width().max(1.0));
        let dt = f64::from(ui.input(|input| input.unstable_dt));
        if self.glide(dt, width, response.is_pointer_button_down_on()) {
            ui.ctx().request_repaint();
        }
        if response.double_clicked() {
            self.whole();
        }
        // Dragged with shift held, a range is selected; else the view scrolls.
        let at = |timeline: &Self, x: f32| {
            timeline.origin() + (timeline.start + f64::from(x - area.left()) / width * timeline.span).round() as i64
        };
        if response.drag_started()
            && ui.input(|input| input.modifiers.shift)
            && let Some(pointer) = response.interact_pointer_pos()
        {
            self.anchor = Some(at(self, pointer.x));
        }
        self.moving = response.dragged() && response.drag_delta() != egui::Vec2::ZERO;
        if response.dragged() {
            match (self.anchor, response.interact_pointer_pos()) {
                (Some(anchor), Some(pointer)) => {
                    let to = at(self, pointer.x);
                    self.selection = (to != anchor).then(|| (anchor.min(to), anchor.max(to)));
                }
                _ => self.start -= f64::from(response.drag_delta().x) * self.span / width,
            }
        }
        let let_go = response.drag_stopped() && self.anchor.take().is_none();
        if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.selection = None;
            self.picked = None;
        }
        if response.hovered() {
            let (scroll, zoom) = ui.input(|input| (input.smooth_scroll_delta, input.zoom_delta()));
            self.moving |= scroll != egui::Vec2::ZERO || zoom != 1.0;
            if (scroll.y != 0.0 || zoom != 1.0)
                && let Some(pointer) = response.hover_pos()
            {
                let at = (f64::from(pointer.x - area.left()) / width).clamp(0.0, 1.0);
                self.zoom(at, (-f64::from(scroll.y) * 0.002).exp() / f64::from(zoom));
            }
            self.start -= f64::from(scroll.x) * self.span / width;
        }
        self.clamp();
        // Let go during a scroll, the view glides on, from the view as this
        // frame leaves it.
        if let_go {
            self.release(f64::from(ui.input(|input| input.pointer.velocity().x)));
            ui.ctx().request_repaint();
        }
        self.moving |= self.glide.is_some();
        let (lines, names) = self.layout();
        let tops = rows::tops(&lines, area.height());
        let line_at = |y: f32| rows::at(&tops, y - area.top());
        let open = self
            .meaning
            .as_ref()
            .map(|meaning| meaning.kernel.open())
            .unwrap_or_default();
        let pointed = response
            .hover_pos()
            .filter(|pointer| pointer.y >= area.top())
            .and_then(|pointer| line_at(pointer.y))
            .map(|n| lines[n]);
        self.keys(ui, pointed, &open);

        let view = View {
            origin: self.origin(),
            start: self.start,
            span: self.span,
            left: area.left(),
            width,
        };
        let painter = ui.painter_at(rect);
        let visuals = ui.visuals();
        let text = visuals.text_color();
        let faint = visuals.faint_bg_color;
        let grid = visuals.widgets.noninteractive.bg_stroke.color;
        let palette = Palette::of(visuals);
        // The time unknown on the CPU's line, in the colour of the losses' bands.
        let lost = palette.lost;
        let labels = ui.painter_at(Rect::from_min_max(
            egui::pos2(rect.left(), area.top()),
            egui::pos2(area.left() - 4.0, rect.bottom()),
        ));
        let font = FontId::proportional(13.0);
        let heading = FontId::proportional(11.0);
        let strong = visuals.strong_text_color();
        let shown = lines.len().min(tops.partition_point(|&top| top < area.height()).max(1));
        let bottom = (area.top() + tops[lines.len()]).min(area.bottom());

        // The backgrounds first: the column of names and the headers on the
        // surface, every other data row striped; then the grid, under the data.
        painter.rect_filled(
            Rect::from_min_max(rect.min, egui::pos2(area.left(), rect.bottom())),
            0.0,
            palette.surface,
        );
        for (n, &line) in lines.iter().enumerate().take(shown) {
            let (top, height) = (area.top() + tops[n], tops[n + 1] - tops[n]);
            let header = matches!(line, Line::Section(_));
            if header || n % 2 == 1 {
                painter.rect_filled(
                    Rect::from_min_max(egui::pos2(area.left(), top), egui::pos2(area.right(), top + height)),
                    0.0,
                    if header { palette.surface } else { faint },
                );
            }
            if header {
                painter.line_segment(
                    [
                        egui::pos2(rect.left(), top + height - 0.5),
                        egui::pos2(area.right(), top + height - 0.5),
                    ],
                    Stroke::new(1.0, grid),
                );
            }
        }
        let ticks = ticks(view.start, view.span, view.width, self.frequency());
        for (at, _) in &ticks {
            let x = view.x(*at);
            painter.line_segment(
                [egui::pos2(x, rect.top() + RULER - 6.0), egui::pos2(x, bottom)],
                Stroke::new(1.0, grid),
            );
        }
        painter.line_segment(
            [
                egui::pos2(area.left() - 0.5, rect.top()),
                egui::pos2(area.left() - 0.5, rect.bottom()),
            ],
            Stroke::new(1.0, grid),
        );

        // The events and spans of all rows in one mesh: their rectangles sit
        // on whole pixels and need none of the anti-aliasing a shape each
        // would get.
        let mut mesh = egui::Mesh::default();
        let mut bars = Bars {
            mesh: &mut mesh,
            view: &view,
            area,
        };
        // A mutex's holders, named in their bars wide enough.
        let mut owners: Vec<(f32, f32, f32, usize)> = Vec::new();
        // The load drawn, by line: the bins the pointer reads.
        let mut drawn_rows: Vec<(usize, Vec<Drawn>)> = Vec::new();
        // Whether each label shown was cut.
        let mut elided: Vec<bool> = Vec::new();
        let capture = self.bounds.unwrap_or_default();
        let loaded = self
            .meaning
            .as_ref()
            .is_some_and(|meaning| self.mode.load(load::busiest(meaning, &view), width));
        let subs = self
            .meaning
            .as_ref()
            .map(|meaning| load::Subs::new(&view, self.binning, capture, &meaning.load.cpu));
        let open_durations = self.durations.as_ref().map(Durations::open).unwrap_or_default();
        // The curves' samples, zoomed in, and the bounds of each curve's line:
        // its top and height, its highest and lowest value.
        let mut marks: Vec<egui::Pos2> = Vec::new();
        let mut edges: Vec<(f32, f32, String, String)> = Vec::new();
        for (n, &line) in lines.iter().enumerate() {
            let (top, height) = (area.top() + tops[n], tops[n + 1] - tops[n]);
            if top > area.bottom() {
                break;
            }
            let (font, color) = match line {
                Line::Section(_) => (heading.clone(), strong),
                Line::Group(_) => (font.clone(), strong),
                _ => (font.clone(), text),
            };
            let name = &names[n];
            let left = rect.left() + 8.0 + name.indent;
            let guide = Stroke::new(1.0, visuals.weak_text_color());
            guides(&labels, name, left, (top, top + height), guide);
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
                labels.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
                if !folded {
                    // On to the guides of what is under it.
                    let x = (x + 4.0).round() + 0.5;
                    let from = egui::pos2(x, centre.y + half + 2.0);
                    labels.line_segment([from, egui::pos2(x, top + height)], guide);
                }
                x += MARK;
            }
            // Cut with an ellipsis at the column's edge.
            let mut job = egui::text::LayoutJob::simple_singleline(name.text.clone(), font, color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(area.left() - 8.0 - x);
            let galley = labels.layout_job(job);
            elided.push(galley.elided);
            labels.galley(egui::pos2(x, top + (height - galley.size().y) / 2.0), galley, color);
            let (high, low) = (top + 4.0, top + height - 4.0);
            let middle = top + height / 2.0;
            let meaning = self.meaning.as_ref();
            if let (Some(meaning), Some(subs)) = (meaning, &subs) {
                let rows = &meaning.load;
                let row = |covered: Option<&Covered>, color: Color32| {
                    covered.map(|covered| (load::row(&view, subs, covered), vec![color], None))
                };
                let drawn = match line {
                    Line::Cpu if loaded => {
                        // The first task's line on top, as the lines list them.
                        let order: Vec<usize> = super::rows::tasks(meaning).into_iter().rev().collect();
                        let colors = std::iter::once(palette.interrupt)
                            .chain(order.iter().map(|&task| meaning.task_color(Some(task), &palette)))
                            .collect();
                        Some((
                            load::cpu(&view, subs, &rows.cpu, &rows.unknown, &order),
                            colors,
                            Some(lost),
                        ))
                    }
                    Line::Task(task) if loaded => row(
                        task.map_or(Some(&rows.idle), |task| rows.tasks.get(task)),
                        meaning.task_color(task, &palette),
                    ),
                    Line::Handler(handler) if loaded => rows
                        .handlers
                        .get(handler)
                        .map(|covered| (load::handler(&view, subs, covered), vec![palette.interrupt], None)),
                    Line::Mutex(mutex) if loaded => row(rows.holds.get(mutex), palette.hold),
                    _ => None,
                };
                if let Some((bins, colors, unknown)) = drawn {
                    load::paint(bars.mesh, &bins, area, (high, low), load::GAP, &colors, unknown);
                    drawn_rows.push((n, bins));
                    continue;
                }
            }
            match line {
                Line::Section(_) | Line::Group(_) => {}
                Line::Cpu => {
                    let Some(meaning) = meaning else { continue };
                    for (layer, spans) in meaning.band.layers() {
                        let color = match layer {
                            Layer::Unknown => lost,
                            Layer::Task(task) => meaning.task_color(Some(task), &palette),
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
                    let drawn = values::drawn(&self.values().samples[curve], self.values().end, &view);
                    if drawn.bars.is_empty() {
                        continue;
                    }
                    // From the lowest value at the foot of the line to the
                    // highest at its head; a flat curve in its middle.
                    let range = drawn.high - drawn.low;
                    let y = |value: f64| match range > 0.0 {
                        true => low - ((value - drawn.low) / range) as f32 * (low - high),
                        false => middle,
                    };
                    for bar in &drawn.bars {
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
                    let dots = drawn.dots.iter().map(|&(x, value)| egui::pos2(x + 0.5, y(value)));
                    marks.extend(dots);
                    edges.push((top, height, values::edge(drawn.high), values::edge(drawn.low)));
                }
                Line::Event(row) => {
                    for (from, to) in self.rows[row].levels.columns(&view) {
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
                    bars.paint(spans, open, high, low, meaning.task_color(task, &palette));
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
                    for (task, waits) in meaning.waits.get(mutex).into_iter().flatten() {
                        let open = holders
                            .clone()
                            .filter(|hold| hold.waiting && hold.task == *task)
                            .map(|hold| hold.span);
                        bars.paint(Some(waits), open, high, low, palette.wait);
                    }
                    // Waiters not yet in a row: their waits are all open.
                    for hold in holders.clone().filter(|hold| {
                        hold.waiting
                            && !meaning
                                .waits
                                .get(mutex)
                                .is_some_and(|waits| waits.iter().any(|wait| wait.0 == hold.task))
                    }) {
                        bars.paint(None, std::iter::once(hold.span), high, low, palette.wait);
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
                            let (from, to, which) = closed.expect("bands come from spans").columns(n, &view);
                            owners.push((from, to, middle, meaning.kernel.closed.holds[which].task));
                        }
                    }
                    for hold in open {
                        let (from, to) = open_columns(hold.span, &view);
                        owners.push((from, to, middle, hold.task));
                    }
                }
            }
        }
        painter.add(egui::Shape::mesh(mesh));
        for mark in marks {
            painter.circle_filled(mark, DOT, palette.event);
        }
        // A curve's bounds at the left edge of its line, the highest at its
        // head, the lowest at its foot.
        let bound = FontId::proportional(10.0);
        for (top, height, highest, lowest) in edges {
            for (text, y, align) in [
                (highest, top + 1.0, Align2::LEFT_TOP),
                (lowest, top + height - 1.0, Align2::LEFT_BOTTOM),
            ] {
                painter.text(
                    egui::pos2(area.left() + 3.0, y),
                    align,
                    text,
                    bound.clone(),
                    visuals.weak_text_color(),
                );
            }
        }
        if let Some(meaning) = &self.meaning {
            // Small enough that the descenders stay inside the bar's 14 pixels.
            let small = FontId::proportional(11.0);
            for (from, to, y, owner) in owners {
                let name = &meaning.names[0][owner];
                let (from, to) = (from.max(area.left()), to.min(area.right()));
                // An estimate of the name's width: a narrower bar stays bare.
                if to - from >= 6.0 * name.chars().count() as f32 + 6.0 {
                    painter.text(
                        egui::pos2(from + 3.0, y - 1.0),
                        Align2::LEFT_CENTER,
                        name,
                        small.clone(),
                        palette.owner,
                    );
                }
            }
        }
        // An application event: a flag pointing down at the head of the row
        // of the context that emitted it, as wide as the columns of the
        // events it stands for.
        if let Some(meaning) = &self.meaning {
            for (context, levels, _) in &meaning.instants {
                let Some(n) = rows::context_row(&lines[..shown], *context) else {
                    continue;
                };
                let top = area.top() + tops[n] + 1.0;
                for (from, to) in levels.columns(&view) {
                    if to <= area.left() || from >= area.right() {
                        continue;
                    }
                    let points = vec![
                        egui::pos2(from - INSTANT, top),
                        egui::pos2(to + INSTANT, top),
                        egui::pos2(to, top + 2.0 * INSTANT),
                        egui::pos2(from, top + 2.0 * INSTANT),
                    ];
                    painter.add(egui::Shape::convex_polygon(
                        points,
                        palette.event,
                        Stroke::new(1.0, palette.surface),
                    ));
                }
            }
        }
        // A fault: a red diamond, outlined, on the row it came in.
        if let Some(meaning) = &self.meaning {
            for faulted in &meaning.kernel.faults {
                let Some(n) = rows::context_row(&lines[..shown], faulted.context) else {
                    continue;
                };
                let x = view.column(faulted.edge.cycles) + 0.5;
                if x < area.left() || x >= area.right() {
                    continue;
                }
                let centre = egui::pos2(x, area.top() + (tops[n] + tops[n + 1]) / 2.0);
                let points = [(0.0, -FAULT), (FAULT, 0.0), (0.0, FAULT), (-FAULT, 0.0)]
                    .map(|(dx, dy)| centre + egui::vec2(dx, dy))
                    .to_vec();
                painter.add(egui::Shape::convex_polygon(
                    points,
                    palette.loss,
                    Stroke::new(1.0, palette.surface),
                ));
            }
        }
        // A loss: a grey band over the rows, edged in red, or a red line
        // where it is a pixel wide. A suspect line: a light band, the data
        // readable through it. Each with a solid mark in the ruler.
        let mut flags = Vec::new();
        let column = |from: f32, to: f32, color: Color32| {
            painter.rect_filled(
                Rect::from_min_max(egui::pos2(from, area.top()), egui::pos2(to, bottom)),
                0.0,
                color,
            );
        };
        for (suspect, color) in [(false, palette.loss), (true, palette.suspect)] {
            let marks = self
                .marks()
                .filter(|mark| matches!(self.trace.elements[mark.element], Element::Suspect { .. }) == suspect);
            for band in view.bands(marks) {
                if suspect {
                    column(band.0, band.1, color.gamma_multiply(BAND));
                } else {
                    let (fill, edges) = edged(band);
                    if let Some((from, to)) = fill {
                        column(from, to, palette.lost);
                    }
                    for x in edges {
                        column(x, x + 1.0, color);
                    }
                }
                flags.push(((band.0 + band.1) / 2.0, color));
            }
        }
        // The range selected, shaded; the instance picked, framed: each at
        // least a pixel wide.
        let columns = |(from, to): (i64, i64)| {
            let from = view.column(from).max(area.left() - 2.0);
            (from, view.column(to).ceil().max(from + 1.0).min(area.right() + 2.0))
        };
        let selected = visuals.selection.bg_fill;
        if let Some(selection) = self.selection {
            let (from, to) = columns(selection);
            painter.rect_filled(
                Rect::from_min_max(egui::pos2(from, area.top()), egui::pos2(to, bottom)),
                0.0,
                selected.gamma_multiply(0.3),
            );
        }
        if let Some(picked) = self.picked {
            let (from, to) = columns(picked);
            painter.rect_stroke(
                Rect::from_min_max(egui::pos2(from - 1.0, area.top()), egui::pos2(to + 1.0, bottom)),
                0.0,
                Stroke::new(2.0, selected),
                egui::StrokeKind::Inside,
            );
        }
        // The ruler's labels, over the bands and the selection.
        // A label that would run past the right edge is left out, not cut.
        let small = FontId::proportional(11.0);
        for (at, label) in ticks {
            let galley = painter.layout_no_wrap(label, small.clone(), visuals.weak_text_color());
            let x = view.x(at) + 3.0;
            if x + galley.size().x <= area.right() {
                painter.galley(egui::pos2(x, rect.top() + 2.0), galley, visuals.weak_text_color());
            }
        }
        painter.line_segment(
            [
                egui::pos2(area.left(), rect.top() + RULER),
                egui::pos2(area.right(), rect.top() + RULER),
            ],
            Stroke::new(1.0, grid),
        );
        // Pointing down at the rule, over the ruler's labels.
        let y = rect.top() + RULER;
        for (x, color) in flags {
            let points = vec![
                egui::pos2(x - FLAG, y - FLAG),
                egui::pos2(x + FLAG, y - FLAG),
                egui::pos2(x, y),
            ];
            painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
        }
        self.painted = began.elapsed().as_secs_f64() * 1e3;
        // A label cut or shortened, in full; a heading folded or unfolded
        // by a click.
        if !response.dragged()
            && let Some(pointer) = response.hover_pos()
            && pointer.x < area.left()
            && pointer.y >= area.top()
            && let Some(n) = line_at(pointer.y)
        {
            let name = &names[n];
            if let Some((key, folded)) = &name.heading {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                if response.clicked() {
                    if *folded {
                        self.folded.remove(key);
                    } else {
                        self.folded.insert(key.clone());
                    }
                    ui.ctx().request_repaint();
                }
            }
            if elided.get(n).copied().unwrap_or_default() || name.full != name.text {
                response.clone().on_hover_text_at_pointer(&name.full);
            }
        }
        if !response.dragged()
            && self.glide.is_none()
            && let Some(pointer) = response.hover_pos()
            && let Some((hovered, arrow)) = self.hovered(&view, area, pointer, &lines, &open, &drawn_rows)
        {
            // The wake, from the line of what woke the task to the task's
            // line, both shown; at the wake's column.
            let to = line_at(pointer.y).map(|n| lines[n]);
            let joined = arrow.and_then(|arrow| Some((arrow, rows::wake_rows(&lines, arrow.from, to?)?)));
            if let Some((arrow, (from, to))) = joined {
                let middle = |n: usize| area.top() + (tops[n] + tops[n + 1]) / 2.0;
                let x = view.column(arrow.cycles) + 0.5;
                if x >= area.left() && x < area.right() {
                    let (from, to) = (middle(from), middle(to));
                    painter.arrow(
                        egui::pos2(x, from),
                        egui::vec2(0.0, to - from),
                        Stroke::new(1.5, palette.wake),
                    );
                }
            }
            response.on_hover_ui_at_pointer(|ui| hovered.show(ui));
        }
    }
}

/// How far each heading indents the names under it, in pixels.
const GUIDE: f32 = 16.0;

/// Half the width and height of a fault's diamond, in pixels.
pub(super) const FAULT: f32 = 6.0;

/// Half the width of an application event's flag, and half its height, in
/// pixels.
pub(super) const INSTANT: f32 = 4.0;

/// The width of a heading's mark and the gap after it, in pixels.
const MARK: f32 = 13.0;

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

/// Half the width, and the height, of a loss's mark in the ruler, in pixels.
const FLAG: f32 = 4.0;

/// The radius of a curve's sample, zoomed in, in pixels.
const DOT: f32 = 2.5;

/// The height of the bar of a task's time ready, in pixels.
const READY: f32 = 3.0;

/// The rectangles of a frame's rows, in one mesh.
struct Bars<'a> {
    mesh: &'a mut egui::Mesh,
    view: &'a View,
    area: Rect,
}

/// The pixel columns `from..to` of an open span.
fn open_columns(span: Span, view: &View) -> (f32, f32) {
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
        for (from, to) in painted {
            self.mesh.add_colored_rect(
                Rect::from_min_max(
                    egui::pos2(from.max(self.area.left()), high),
                    egui::pos2(to.min(self.area.right()), low),
                ),
                color,
            );
        }
        bands
    }
}
