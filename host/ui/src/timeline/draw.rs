//! A frame of the timeline: the view moved by the pointer, then every line drawn.

use super::load::{self, Drawn};
use super::rows;
use super::rows::Line;
use super::view::{View, edged, ticks};
use super::{LABELS_RANGE, ROW, RULER, Timeline};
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
        // The edge of the column of names, dragged, widens or narrows it.
        let edge = Rect::from_center_size(
            egui::pos2(rect.left() + self.labels, rect.center().y),
            egui::vec2(EDGE, rect.height()),
        );
        let resize = ui.interact(edge, ui.scope_id().with("names edge"), Sense::drag());
        if resize.hovered() || resize.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        // At the pointer, so that the edge does not drift from it past a bound.
        if resize.dragged()
            && let Some(pointer) = resize.interact_pointer_pos()
        {
            self.labels = (pointer.x - rect.left()).clamp(*LABELS_RANGE.start(), *LABELS_RANGE.end());
        }
        let area = Rect::from_min_max(egui::pos2(rect.left() + self.labels, rect.top() + RULER), rect.max);
        let width = f64::from(area.width().max(1.0));
        let dt = f64::from(ui.input(|input| input.unstable_dt));
        if self.glide(dt, width, response.is_pointer_button_down_on()) {
            ui.ctx().request_repaint();
        }
        // Double clicked over the data or the ruler, not the column of names
        // whose headings fold at a click: the whole capture, and what the
        // first click kept let go.
        if response.double_clicked()
            && response
                .interact_pointer_pos()
                .is_some_and(|pointer| pointer.x >= area.left())
        {
            self.whole();
            if let Some(before) = self.unpinned.take() {
                self.pinned = before;
            }
        }
        // Dragged with shift held, a range is selected; an edge of the
        // selection, grabbed, is dragged, the other edge its anchor; else
        // the view scrolls. Both from where the button went down: a drag
        // starts some pixels further.
        let at = |timeline: &Self, x: f32| timeline.view(area).cycles(x);
        let grabbed = |timeline: &Self, x: f32| {
            let (from, to) = timeline.selection?;
            let view = timeline.view(area);
            let edges = (view.x((from - view.origin) as f64), view.x((to - view.origin) as f64));
            grab(edges, x).map(|from_grabbed| if from_grabbed { to } else { from })
        };
        if let Some(pointer) = response.hover_pos()
            && pointer.x >= area.left()
            && grabbed(self, pointer.x).is_some()
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if response.drag_started()
            && let Some(pressed) = ui.input(|input| input.pointer.press_origin())
            && pressed.x >= area.left()
        {
            if ui.input(|input| input.modifiers.shift) {
                self.anchor = Some(at(self, pressed.x));
            } else if let Some(other) = grabbed(self, pressed.x) {
                self.anchor = Some(other);
            }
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
        // Esc that leaves a text field or a menu leaves the selection.
        if !ui.ctx().egui_wants_keyboard_input() && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.selection = None;
            self.picked = None;
        }
        // The wheel over the column of names scrolls the lines, a line per
        // step; over the data, it zooms.
        let names_pointed = response.hover_pos().is_some_and(|pointer| pointer.x < area.left());
        if response.hovered() {
            let (scroll, zoom) = ui.input(|input| (input.smooth_scroll_delta, input.zoom_delta()));
            if names_pointed {
                // The wheel as it comes, not smoothed over frames, in lines:
                // a notch, a pixel of a trackpad or a page each its share,
                // the rest kept for the next event.
                let page = self.page.max(1) as f32;
                let lines: f32 = ui.input(|input| {
                    input
                        .events
                        .iter()
                        .map(|event| match event {
                            egui::Event::MouseWheel { unit, delta, .. } => -delta.y * wheel_lines(*unit, page),
                            _ => 0.0,
                        })
                        .sum()
                });
                self.wheel += lines;
                let whole = self.wheel.trunc();
                self.wheel -= whole;
                if whole != 0.0 {
                    self.scroll_lines(whole as isize);
                }
            } else {
                self.moving |= scroll != egui::Vec2::ZERO || zoom != 1.0;
                if (scroll.y != 0.0 || zoom != 1.0)
                    && let Some(pointer) = response.hover_pos()
                {
                    let at = (f64::from(pointer.x - area.left()) / width).clamp(0.0, 1.0);
                    self.zoom(at, (-f64::from(scroll.y) * ZOOM).exp() / f64::from(zoom));
                }
                self.start -= f64::from(scroll.x) * self.span / width;
            }
        }
        self.clamp();
        // Let go during a scroll, the view glides on, from the view as this
        // frame leaves it.
        if let_go {
            self.release(f64::from(ui.input(|input| input.pointer.velocity().x)));
            ui.ctx().request_repaint();
        }
        self.moving |= self.glide.is_some();
        // The lines that fit, those pinned first, then those scrolled to.
        let (all, names) = self.layout();
        let (shown_lines, scroll, furthest) = rows::visible(&all, area.height(), self.scroll);
        self.scroll = scroll;
        let lines: Vec<rows::Line> = shown_lines.iter().map(|&n| all[n]).collect();
        let names: Vec<rows::Name> = names
            .into_iter()
            .enumerate()
            .filter(|(n, _)| shown_lines.binary_search(n).is_ok())
            .map(|(_, name)| name)
            .collect();
        let pinned = rows::pinned(&lines);
        let tops = rows::tops(&lines, area.height());
        let line_at = |y: f32| rows::at(&tops, y - area.top());
        // The scroll bar, at the right of the lines that scroll, when some
        // do not fit: clicked or dragged, it scrolls to the line at the
        // pointer.
        let scrolled = all.len() - rows::pinned(&all);
        let track = Rect::from_min_max(
            egui::pos2(area.right() - SCROLLBAR, area.top() + tops[pinned]),
            area.max,
        );
        let thumb = (furthest > 0).then(|| {
            let line = track.height() / scrolled as f32;
            let top = track.top() + line * scroll as f32;
            Rect::from_min_max(
                egui::pos2(track.left(), top),
                egui::pos2(track.right(), top + line * (scrolled - furthest) as f32),
            )
        });
        // The thumb dragged keeps where it was grabbed under the pointer; the
        // track clicked outside it scrolls a page towards the pointer.
        if let Some(thumb) = thumb {
            let bar = ui.interact(track, ui.scope_id().with("scroll bar"), Sense::click_and_drag());
            if bar.drag_started()
                && let Some(pressed) = ui.input(|input| input.pointer.press_origin())
            {
                self.grip = Some(match thumb.y_range().contains(pressed.y) {
                    true => pressed.y - thumb.top(),
                    false => thumb.height() / 2.0,
                });
            }
            if let (true, Some(grip), Some(pointer)) = (bar.dragged(), self.grip, bar.interact_pointer_pos()) {
                let at = (pointer.y - track.top() - grip) / track.height() * scrolled as f32;
                self.scroll = (at.round().max(0.0) as usize).min(furthest);
                ui.ctx().request_repaint();
            } else if bar.clicked()
                && let Some(pointer) = bar.interact_pointer_pos()
                && !thumb.y_range().contains(pointer.y)
            {
                let page = self.page.max(1) as isize;
                self.scroll_lines(if pointer.y < thumb.top() { -page } else { page });
                ui.ctx().request_repaint();
            }
            if bar.drag_stopped() {
                self.grip = None;
            }
        }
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
        // M bookmarks the instant under the pointer, or the view's middle.
        let bookmark = !ui.ctx().egui_wants_keyboard_input()
            && ui.input(|input| input.modifiers.is_none() && input.key_pressed(egui::Key::M));
        if bookmark {
            let cycles = match response.hover_pos().filter(|pointer| pointer.x >= area.left()) {
                Some(pointer) => at(self, pointer.x),
                None => self.origin() + (self.start + self.span / 2.0).round() as i64,
            };
            self.bookmark(cycles);
        }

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
        self.page = shown.saturating_sub(pinned + 1).max(1);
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
            // Striped by its place among all the lines, so that the stripes
            // scroll with them.
            if header || shown_lines[n] % 2 == 1 {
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
        // The waits for a mutex, hatched.
        let mut hatched: Vec<Rect> = Vec::new();
        // The handlers' bars scaled: the top of each line and its scale.
        let mut scales: Vec<(f32, String)> = Vec::new();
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
            // Cut in the middle to fit the column, the end kept: a name's
            // last scopes tell it apart.
            let room = area.left() - 8.0 - x;
            let (galley, cut) = middle_cut(&labels, &name.text, font, color, room);
            elided.push(cut);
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
                    // A handler's bar scaled to its highest bin in view, that
                    // share written at the row's right: a handler's load is
                    // often a few percent.
                    let peak = match line {
                        Line::Handler(_) => load::peak(&bins),
                        _ => None,
                    };
                    let full = match line {
                        Line::Handler(_) => load::scaled(peak),
                        _ => 1.0,
                    };
                    load::paint(bars.mesh, &bins, area, (high, low), load::GAP, &colors, unknown, full);
                    if let Some(peak) = peak.filter(|_| full < 1.0) {
                        scales.push((top, format!("peak {}", percent(peak))));
                    }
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
                    for hold in holders.clone().filter(|hold| {
                        hold.waiting
                            && !meaning
                                .waits
                                .get(mutex)
                                .is_some_and(|waits| waits.iter().any(|wait| wait.0 == hold.task))
                    }) {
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
        // A wait too narrow for its stripes is a translucent bar, all of them
        // in one mesh: a pixel's wait each would be a shape each.
        let mut thin = egui::Mesh::default();
        for rect in hatched {
            if rect.width() < 2.0 * HATCH {
                thin.add_colored_rect(rect, palette.wait.gamma_multiply(THIN));
            } else {
                hatch(&painter, rect, palette.wait);
            }
        }
        painter.add(egui::Shape::mesh(thin));
        for mark in marks {
            painter.circle_filled(mark, DOT, palette.event);
        }
        // A curve's bounds at the left edge of its line, the highest at its
        // head, the lowest at its foot.
        // On a plate of the surface, so that they read over the curve; and
        // the scale of a handler's load, at the right of its line.
        let bound = FontId::proportional(10.0);
        for (top, scale) in scales {
            let galley = painter.layout_no_wrap(scale, bound.clone(), visuals.weak_text_color());
            let rect =
                Align2::RIGHT_TOP.anchor_size(egui::pos2(area.right() - SCROLLBAR - 3.0, top + 1.0), galley.size());
            painter.rect_filled(rect.expand(1.0), 2.0, palette.surface.gamma_multiply(0.85));
            painter.galley(rect.min, galley, visuals.weak_text_color());
        }
        for (top, height, highest, lowest) in edges {
            for (text, y, align) in [
                (highest, top + 1.0, Align2::LEFT_TOP),
                (lowest, top + height - 1.0, Align2::LEFT_BOTTOM),
            ] {
                let galley = painter.layout_no_wrap(text, bound.clone(), visuals.weak_text_color());
                let rect = align.anchor_size(egui::pos2(area.left() + 3.0, y), galley.size());
                painter.rect_filled(rect.expand(1.0), 2.0, palette.surface.gamma_multiply(0.85));
                painter.galley(rect.min, galley, visuals.weak_text_color());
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
        // of the context that emitted it. Events closer than a flag's width,
        // zoomed out, are a thin rule across their columns instead, ticked
        // at its ends: a density, not a band that reads as data.
        let data = ui.painter_at(Rect::from_min_max(egui::pos2(area.left(), area.top()), rect.max));
        if let Some(meaning) = &self.meaning {
            for (context, levels, _) in &meaning.instants {
                let Some(n) = rows::context_row(&lines[..shown], &all, *context) else {
                    continue;
                };
                let top = area.top() + tops[n] + 1.0;
                for (from, to) in levels.columns(&view) {
                    if to <= area.left() || from >= area.right() {
                        continue;
                    }
                    if to - from > 2.0 * INSTANT {
                        data.rect_filled(
                            Rect::from_min_max(egui::pos2(from, top), egui::pos2(to, top + RULE)),
                            0.0,
                            palette.instant,
                        );
                        for x in [from, to - 1.0] {
                            data.rect_filled(
                                Rect::from_min_max(egui::pos2(x, top), egui::pos2(x + 1.0, top + 2.0 * INSTANT)),
                                0.0,
                                palette.instant,
                            );
                        }
                        continue;
                    }
                    let points = vec![
                        egui::pos2(from - INSTANT, top),
                        egui::pos2(to + INSTANT, top),
                        egui::pos2(to, top + 2.0 * INSTANT),
                        egui::pos2(from, top + 2.0 * INSTANT),
                    ];
                    data.add(egui::Shape::convex_polygon(
                        points,
                        palette.instant,
                        Stroke::new(1.0, palette.surface),
                    ));
                }
            }
        }
        // A fault: a red diamond, outlined, on the row it came in.
        if let Some(meaning) = &self.meaning {
            for faulted in &meaning.kernel.faults {
                let Some(n) = rows::context_row(&lines[..shown], &all, faulted.context) else {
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
                data.add(egui::Shape::convex_polygon(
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
        // The bookmarks: a line down the rows, a flag and the name in the
        // ruler.
        for bookmark in &self.bookmarks {
            let x = view.column(bookmark.cycles) + 0.5;
            if x < area.left() || x >= area.right() {
                continue;
            }
            painter.line_segment(
                [egui::pos2(x, rect.top() + RULER), egui::pos2(x, bottom)],
                Stroke::new(1.0, palette.instant.gamma_multiply(0.6)),
            );
            let galley = painter.layout_no_wrap(bookmark.name.clone(), small.clone(), palette.surface);
            let plate = Rect::from_min_size(egui::pos2(x, rect.top() + RULER - 2.0 - galley.size().y), galley.size())
                .expand2(egui::vec2(3.0, 1.0))
                .translate(egui::vec2(3.0, 0.0));
            painter.rect_filled(plate, 2.0, palette.instant);
            painter.galley(plate.min + egui::vec2(3.0, 1.0), galley, palette.surface);
        }
        // The pointer's time: a faint line down the rows, its time on a
        // plate in the ruler.
        if let Some(pointer) = response.hover_pos()
            && pointer.x >= area.left()
            && pointer.x < area.right()
        {
            let x = pointer.x.round() + 0.5;
            painter.line_segment(
                [egui::pos2(x, rect.top() + RULER), egui::pos2(x, bottom)],
                Stroke::new(1.0, visuals.weak_text_color().gamma_multiply(0.5)),
            );
            let time = self.time((view.cycles(pointer.x) - self.origin()) as f64);
            let galley = painter.layout_no_wrap(time, small.clone(), visuals.strong_text_color());
            let left = (x + 3.0).min(area.right() - galley.size().x - 2.0);
            let plate = Rect::from_min_size(egui::pos2(left, rect.top() + 2.0), galley.size());
            painter.rect_filled(plate.expand(2.0), 2.0, palette.surface);
            painter.galley(plate.min, galley, visuals.strong_text_color());
        }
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
        // Under the lines pinned while the others scroll, a rule; at the
        // right, the scroll bar's thumb over its track.
        if let Some(thumb) = thumb {
            let y = track.top() - 0.5;
            painter.line_segment(
                [egui::pos2(rect.left(), y), egui::pos2(area.right(), y)],
                Stroke::new(1.0, visuals.weak_text_color()),
            );
            painter.rect_filled(track, 0.0, faint);
            painter.rect_filled(thumb.shrink2(egui::vec2(1.0, 0.0)), 2.0, visuals.weak_text_color());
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
            // A handler only the vector table names, marked "?" (README, Variables on SWO).
            let guessed = name.full.ends_with("?)");
            if elided.get(n).copied().unwrap_or_default() || name.full != name.text || guessed {
                let text = match guessed {
                    true => format!(
                        "{}\nThe handler's name, marked ?, comes from the vector table alone: Kymo's hooks are not in it.",
                        name.full
                    ),
                    false => name.full.clone(),
                };
                response.clone().on_hover_text_at_pointer(text);
            }
        }
        if !response.dragged()
            && self.glide.is_none()
            && let Some(pointer) = response.hover_pos()
            && let Some((hovered, arrow)) = self.hovered(&view, area, pointer, (&lines, &all), &open, &drawn_rows)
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
                    // A head of a fixed size, however long the arrow.
                    let stroke = Stroke::new(1.5, palette.wake);
                    painter.line_segment([egui::pos2(x, from), egui::pos2(x, to)], stroke);
                    let back = if to > from { -HEAD } else { HEAD };
                    painter.add(egui::Shape::convex_polygon(
                        vec![
                            egui::pos2(x, to),
                            egui::pos2(x - HEAD / 2.0, to + back),
                            egui::pos2(x + HEAD / 2.0, to + back),
                        ],
                        palette.wake,
                        Stroke::NONE,
                    ));
                }
            }
            // Clicked, what is under the pointer stays in a window of its own;
            // what it held comes back if the click turns out a double click.
            let clicked = response.clicked() && !response.double_clicked();
            response.on_hover_ui_at_pointer(|ui| hovered.show(ui));
            if clicked {
                self.unpinned = Some(self.pinned.replace(hovered));
            }
        }
    }
}

/// How far each heading indents the names under it, in pixels.
const GUIDE: f32 = 16.0;

/// A share in percent, to a decimal under ten, to two under one.
fn percent(share: f64) -> String {
    match share {
        _ if share < 0.01 => format!("{:.2} %", share * 100.0),
        _ if share < 0.1 => format!("{:.1} %", share * 100.0),
        _ => format!("{:.0} %", share * 100.0),
    }
}

/// How near an edge of the selection, in pixels, the pointer grabs it.
const GRIP: f32 = 4.0;

/// Which edge of a selection drawn from `from` to `to` pixel `x` grabs:
/// true for its start, false for its end, none for neither; the nearer one
/// when both are in reach.
pub(super) fn grab((from, to): (f32, f32), x: f32) -> Option<bool> {
    let (near_from, near_to) = ((x - from).abs(), (x - to).abs());
    match (near_from <= GRIP, near_to <= GRIP) {
        (false, false) => None,
        (true, false) => Some(true),
        (false, true) => Some(false),
        (true, true) => Some(near_from <= near_to),
    }
}

/// The lines a step of the wheel over the names scrolls, by its unit: a
/// notch `LINES`, a point a line's share, a page the lines of `page`.
fn wheel_lines(unit: egui::MouseWheelUnit, page: f32) -> f32 {
    match unit {
        egui::MouseWheelUnit::Line => LINES as f32,
        egui::MouseWheelUnit::Point => 1.0 / ROW,
        egui::MouseWheelUnit::Page => page,
    }
}

/// The length of the head of a wake's arrow, in pixels.
const HEAD: f32 = 8.0;

/// The thickness of the rule of application events too close for a flag
/// each, in pixels.
const RULE: f32 = 2.0;

/// The width of the grip on the edge of the column of names, in pixels.
const EDGE: f32 = 6.0;

/// `text` laid out in `room` pixels at most: whole when it fits, else its
/// start and its end around an ellipsis, a third of the room for the start;
/// and whether it was cut.
fn middle_cut(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    color: Color32,
    room: f32,
) -> (std::sync::Arc<egui::Galley>, bool) {
    let whole = painter.layout_no_wrap(text.to_owned(), font.clone(), color);
    if whole.size().x <= room {
        return (whole, false);
    }
    let chars: Vec<char> = text.chars().collect();
    let width = |text: String| painter.layout_no_wrap(text, font.clone(), color).size().x;
    let (head, tail) = middle_cut_counts(chars.len(), |head, tail| {
        let text: String = chars[..head]
            .iter()
            .chain(['…'].iter())
            .chain(&chars[chars.len() - tail..])
            .collect();
        width(text) <= room
    });
    let text: String = chars[..head]
        .iter()
        .chain(['…'].iter())
        .chain(&chars[chars.len() - tail..])
        .collect();
    (painter.layout_no_wrap(text, font, color), true)
}

/// How many characters of a text `count` long to keep at its start and at
/// its end, the most that `fits`, a third of them at the start.
fn middle_cut_counts(count: usize, fits: impl Fn(usize, usize) -> bool) -> (usize, usize) {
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

/// The width of the scroll bar of the lines, in pixels.
const SCROLLBAR: f32 = 8.0;

/// How many lines a step of the wheel scrolls.
const LINES: isize = 3;

/// How much a step of the wheel zooms, by pixel it scrolls: about a quarter
/// for a notch of 40 pixels.
const ZOOM: f64 = 0.0055;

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

/// The gap between the stripes of a hatched span, in pixels.
const HATCH: f32 = 5.0;

/// The opacity of a wait too narrow to hatch.
const THIN: f32 = 0.5;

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

#[cfg(test)]
mod tests {
    use super::*;

    /// A name too long keeps the most characters that fit, a third at its
    /// start and the rest at its end; one that fits nothing keeps none.
    #[test]
    fn a_name_cut_in_the_middle_keeps_its_end() {
        // Each character a unit wide, the ellipsis too, in 10 units.
        let fits = |head: usize, tail: usize| head + 1 + tail <= 10;
        assert_eq!(middle_cut_counts(30, fits), (3, 6));
        assert_eq!(middle_cut_counts(30, |_, _| false), (0, 0));
        assert_eq!(middle_cut_counts(11, fits), (3, 6));
    }

    /// An edge of the selection is grabbed within `GRIP` pixels, the nearer
    /// one when the selection is narrow.
    #[test]
    fn the_nearer_edge_of_the_selection_is_grabbed() {
        assert_eq!(grab((100.0, 200.0), 103.0), Some(true));
        assert_eq!(grab((100.0, 200.0), 197.0), Some(false));
        assert_eq!(grab((100.0, 200.0), 150.0), None);
        assert_eq!(grab((100.0, 103.0), 102.0), Some(false));
        assert_eq!(grab((100.0, 103.0), 101.0), Some(true));
    }

    /// A notch of the wheel scrolls `LINES` lines, a trackpad's pixels their
    /// share of a line, a page the page.
    #[test]
    fn the_wheel_scrolls_by_its_unit() {
        assert_eq!(wheel_lines(egui::MouseWheelUnit::Line, 9.0), LINES as f32);
        assert_eq!(wheel_lines(egui::MouseWheelUnit::Point, 9.0) * ROW, 1.0);
        assert_eq!(wheel_lines(egui::MouseWheelUnit::Page, 9.0), 9.0);
    }
}
