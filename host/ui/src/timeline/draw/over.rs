//! What goes over the lines: the curves' bounds and the handlers' peaks,
//! the holders' names, the application events' flags and the faults, the
//! losses' bands, the selection, the ruler, the bookmarks, the pointer's
//! time and the scroll bar; then the names and the data the pointer
//! hovers, described, and the wake to the task hovered.

use super::super::rows;
use super::super::view::{edged, ticks};
use super::super::{RULER, Timeline};
use super::lines::Drawn;
use super::{FAULT, INSTANT, Layout, SCROLLBAR, plate};
use crate::palette::{BAND, Palette};
use eframe::egui::{self, Align2, Color32, FontId, Rect, Stroke};
use kymo::model::Element;

/// Half the width, and the height, of a loss's mark in the ruler, in pixels.
const FLAG: f32 = 4.0;

/// The thickness of the rule of application events too close for a flag
/// each, in pixels.
const RULE: f32 = 2.0;

/// The length of the head of a wake's arrow, in pixels.
const HEAD: f32 = 8.0;

impl Timeline {
    /// Draws what goes over the lines `drawn` left, the pointer at `pointer`.
    pub(super) fn over(
        &self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        frame: &Layout,
        drawn: &Drawn,
        palette: &Palette,
        pointer: Option<egui::Pos2>,
    ) {
        let (rect, area, view) = (frame.rect, frame.area, &frame.view);
        let visuals = ui.visuals();
        let weak = visuals.weak_text_color();
        // On a plate of the surface, so that they read over the data: a
        // handler's peak at the right of its line; a curve's bounds at its
        // left edge, the highest at its head, the lowest at its foot.
        let bound = FontId::proportional(10.0);
        let plated = |text: String, anchor: egui::Pos2, align: Align2| {
            let galley = painter.layout_no_wrap(text, bound.clone(), weak);
            let at = align.anchor_size(anchor, galley.size()).min;
            plate(painter, at, galley, palette.surface.gamma_multiply(0.85), 1.0);
        };
        for (top, peak) in &drawn.scales {
            let anchor = egui::pos2(area.right() - SCROLLBAR - 3.0, top + 1.0);
            plated(peak.clone(), anchor, Align2::RIGHT_TOP);
        }
        for (top, height, highest, lowest) in &drawn.edges {
            plated(
                highest.clone(),
                egui::pos2(area.left() + 3.0, top + 1.0),
                Align2::LEFT_TOP,
            );
            plated(
                lowest.clone(),
                egui::pos2(area.left() + 3.0, top + height - 1.0),
                Align2::LEFT_BOTTOM,
            );
        }
        if let Some(meaning) = &self.meaning {
            // Small enough that the descenders stay inside the bar's 14 pixels.
            let small = FontId::proportional(11.0);
            for owner in &drawn.owners {
                let name = &meaning.names[0][owner.task];
                let (from, to, y) = (owner.from.max(area.left()), owner.to.min(area.right()), owner.y);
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
        let data = ui.painter_at(Rect::from_min_max(area.min, rect.max));
        self.instants(&data, frame, palette);
        let flags = self.marks_over(painter, frame, palette);
        // The range selected, shaded; the instance picked, framed: each at
        // least a pixel wide.
        let columns = |(from, to): (i64, i64)| {
            let from = view.column(from).max(area.left() - 2.0);
            (from, view.column(to).ceil().max(from + 1.0).min(area.right() + 2.0))
        };
        let selected = visuals.selection.bg_fill;
        let rows = |from: f32, to: f32| Rect::from_min_max(egui::pos2(from, area.top()), egui::pos2(to, frame.bottom));
        if let Some(selection) = self.selection {
            let (from, to) = columns(selection);
            painter.rect_filled(rows(from, to), 0.0, selected.gamma_multiply(0.3));
        }
        if let Some(picked) = self.picked {
            let (from, to) = columns(picked);
            painter.rect_stroke(
                rows(from - 1.0, to + 1.0),
                0.0,
                Stroke::new(2.0, selected),
                egui::StrokeKind::Inside,
            );
        }
        self.ruler(painter, frame, palette, visuals, pointer);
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
        if let Some(thumb) = frame.thumb {
            let y = frame.track.top() - 0.5;
            painter.line_segment(
                [egui::pos2(rect.left(), y), egui::pos2(area.right(), y)],
                Stroke::new(1.0, weak),
            );
            painter.rect_filled(frame.track, 0.0, visuals.faint_bg_color);
            painter.rect_filled(thumb.shrink2(egui::vec2(1.0, 0.0)), 2.0, weak);
        }
    }

    /// The application events and the faults, on the data's `painter`. An
    /// application event: a flag pointing down at the head of the row of
    /// the context that emitted it; events closer than a flag's width,
    /// zoomed out, a thin rule across their columns ticked at its ends, a
    /// density, not a band that reads as data. A fault: a red diamond,
    /// outlined, on the row it came in.
    fn instants(&self, painter: &egui::Painter, frame: &Layout, palette: &Palette) {
        let Some(meaning) = &self.meaning else {
            return;
        };
        let (area, view) = (frame.area, &frame.view);
        let shown = &frame.lines[..frame.shown];
        for (context, levels, _) in &meaning.instants {
            let Some(n) = rows::context_row(shown, &frame.laid.lines, *context) else {
                continue;
            };
            let top = area.top() + frame.tops[n] + 1.0;
            for (from, to) in levels.columns(view) {
                if to <= area.left() || from >= area.right() {
                    continue;
                }
                if to - from > 2.0 * INSTANT {
                    let bar = |from: f32, to: f32, height: f32| {
                        Rect::from_min_max(egui::pos2(from, top), egui::pos2(to, top + height))
                    };
                    painter.rect_filled(bar(from, to, RULE), 0.0, palette.instant);
                    for x in [from, to - 1.0] {
                        painter.rect_filled(bar(x, x + 1.0, 2.0 * INSTANT), 0.0, palette.instant);
                    }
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
                    palette.instant,
                    Stroke::new(1.0, palette.surface),
                ));
            }
        }
        for faulted in &meaning.kernel.faults {
            // Out of view first: its line need not be looked for.
            let x = view.column(faulted.edge.cycles) + 0.5;
            if x < area.left() || x >= area.right() {
                continue;
            }
            let Some(n) = rows::context_row(shown, &frame.laid.lines, faulted.context) else {
                continue;
            };
            let centre = egui::pos2(x, frame.middle(n));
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

    /// The losses and the suspect lines over the rows: a loss a grey band
    /// edged in red, or a red line where it is a pixel wide; a suspect line
    /// a light band, the data readable through it. Their marks in the
    /// ruler, to draw over it: each one's column and colour.
    fn marks_over(&self, painter: &egui::Painter, frame: &Layout, palette: &Palette) -> Vec<(f32, Color32)> {
        let column = |from: f32, to: f32, color: Color32| {
            painter.rect_filled(
                Rect::from_min_max(egui::pos2(from, frame.area.top()), egui::pos2(to, frame.bottom)),
                0.0,
                color,
            );
        };
        let mut flags = Vec::new();
        for (suspect, color) in [(false, palette.loss), (true, palette.suspect)] {
            let marks = self
                .marks()
                .filter(|mark| matches!(self.trace.elements[mark.element], Element::Suspect { .. }) == suspect);
            for band in frame.view.bands(marks) {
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
        flags
    }

    /// The ruler, over the bands and the selection: its labels, a label
    /// that would run past the right edge left out, not cut; its rule; the
    /// bookmarks, a line down the rows and the name on a flag; the pointer's
    /// time, a faint line down the rows and the time on a plate.
    fn ruler(
        &self,
        painter: &egui::Painter,
        frame: &Layout,
        palette: &Palette,
        visuals: &egui::Visuals,
        pointer: Option<egui::Pos2>,
    ) {
        let (rect, area, view) = (frame.rect, frame.area, &frame.view);
        let weak = visuals.weak_text_color();
        let small = FontId::proportional(11.0);
        for (at, label) in ticks(view.start, view.span, view.width, self.frequency()) {
            let galley = painter.layout_no_wrap(label, small.clone(), weak);
            let x = view.x(at) + 3.0;
            if x + galley.size().x <= area.right() {
                painter.galley(egui::pos2(x, rect.top() + 2.0), galley, weak);
            }
        }
        let rule = rect.top() + RULER;
        painter.line_segment(
            [egui::pos2(area.left(), rule), egui::pos2(area.right(), rule)],
            Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color),
        );
        let down = |x: f32, color: Color32| {
            painter.line_segment(
                [egui::pos2(x, rule), egui::pos2(x, frame.bottom)],
                Stroke::new(1.0, color),
            );
        };
        for bookmark in &self.bookmarks {
            let x = view.column(bookmark.cycles) + 0.5;
            if x < area.left() || x >= area.right() {
                continue;
            }
            down(x, palette.instant.gamma_multiply(0.6));
            let galley = painter.layout_no_wrap(bookmark.name.clone(), small.clone(), palette.surface);
            // The plate's left edge on the line, the name inside it.
            let at = egui::pos2(x + 2.0, rule - 3.0 - galley.size().y);
            plate(painter, at, galley, palette.instant, 2.0);
        }
        if let Some(pointer) = pointer
            && pointer.x >= area.left()
            && pointer.x < area.right()
        {
            let x = pointer.x.round() + 0.5;
            down(x, weak.gamma_multiply(0.5));
            let time = self.time((view.cycles(pointer.x) - self.origin()) as f64);
            let galley = painter.layout_no_wrap(time, small, visuals.strong_text_color());
            let left = (x + 3.0).min(area.right() - galley.size().x - 2.0);
            plate(
                painter,
                egui::pos2(left, rect.top() + 2.0),
                galley,
                palette.surface,
                2.0,
            );
        }
    }

    /// Over the column of names: a name cut or shortened, in full, with what
    /// a handler's "?" means; a heading folded or unfolded by a click.
    pub(super) fn names_hover(&mut self, ui: &egui::Ui, response: &egui::Response, frame: &Layout, elided: &[bool]) {
        let Some(pointer) = response.hover_pos() else {
            return;
        };
        if response.dragged() || pointer.x >= frame.area.left() || pointer.y < frame.area.top() {
            return;
        }
        let Some(n) = frame.line_at(pointer.y) else {
            return;
        };
        let name = frame.name(n);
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

    /// What the pointer hovers over the data, described; the wake, from the
    /// line of what woke the task to the task's line, both shown, at the
    /// wake's column. Clicked, what is hovered stays in a window of its
    /// own; what it held comes back if the click turns out a double click.
    pub(super) fn hover(
        &mut self,
        response: egui::Response,
        painter: &egui::Painter,
        frame: &Layout,
        open: &kymo::meaning::Spans,
        drawn: &Drawn,
        palette: &Palette,
    ) {
        if response.dragged() || self.glide.is_some() {
            return;
        }
        let Some(pointer) = response.hover_pos() else {
            return;
        };
        let lines = (frame.lines.as_slice(), frame.laid.lines.as_slice());
        let Some((hovered, arrow)) = self.hovered(&frame.view, frame.area, pointer, lines, open, &drawn.rows) else {
            return;
        };
        let to = frame.line_at(pointer.y).map(|n| frame.lines[n]);
        let joined = arrow.and_then(|arrow| Some((arrow, rows::wake_rows(&frame.lines, arrow.from, to?)?)));
        if let Some((arrow, (from, to))) = joined {
            let x = frame.view.column(arrow.cycles) + 0.5;
            if x >= frame.area.left() && x < frame.area.right() {
                wake(painter, x, (frame.middle(from), frame.middle(to)), palette.wake);
            }
        }
        let clicked = response.clicked() && !response.double_clicked();
        response.on_hover_ui_at_pointer(|ui| hovered.show(ui));
        if clicked {
            self.unpinned = Some(self.pinned.replace(hovered));
        }
    }
}

/// A wake's arrow at column `x`, from `from` down or up to `to`, its head
/// of a fixed size however long it is.
fn wake(painter: &egui::Painter, x: f32, (from, to): (f32, f32), color: Color32) {
    painter.line_segment([egui::pos2(x, from), egui::pos2(x, to)], Stroke::new(1.5, color));
    let back = if to > from { -HEAD } else { HEAD };
    painter.add(egui::Shape::convex_polygon(
        vec![
            egui::pos2(x, to),
            egui::pos2(x - HEAD / 2.0, to + back),
            egui::pos2(x + HEAD / 2.0, to + back),
        ],
        color,
        Stroke::NONE,
    ));
}
