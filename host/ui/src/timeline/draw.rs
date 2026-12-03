//! A frame of the timeline, step by step: the pointer moves the view
//! (pointer.rs), the lines are laid out and the scroll bar read, then the
//! backgrounds, each line and its name (lines.rs), and what goes over them
//! (over.rs) are drawn; last, what the pointer hovers is described.

mod lines;
mod over;
mod pointer;

use super::rows::{self, Laid, Line, Name};
use super::view::{View, ticks};
use super::{RULER, Timeline};
use crate::palette::Palette;
use eframe::egui::{self, Rect, Sense, Stroke};
use std::sync::Arc;
use std::time::Instant;

/// Half the width and height of a fault's diamond, in pixels.
pub(super) const FAULT: f32 = 6.0;

/// Half the width of an application event's flag, and half its height, in
/// pixels.
pub(super) const INSTANT: f32 = 4.0;

/// The width of the scroll bar of the lines, in pixels.
const SCROLLBAR: f32 = 8.0;

/// A frame's layout: the view, the lines laid out and those shown, where
/// each one's top is, and the scroll bar.
pub(super) struct Layout {
    /// The whole timeline, and its data: right of the names, under the
    /// ruler.
    rect: Rect,
    area: Rect,
    view: View,
    /// The lines laid out, and by its place among them, each line shown.
    laid: Arc<Laid>,
    shown_lines: Vec<usize>,
    lines: Vec<Line>,
    /// The top of each line shown below the area's, then the bottom of the
    /// last.
    tops: Vec<f32>,
    /// How many lines start within the area, and the foot of the last line
    /// within it.
    shown: usize,
    bottom: f32,
    /// The scroll bar's track, and its thumb when some lines do not fit.
    track: Rect,
    thumb: Option<Rect>,
}

impl Layout {
    /// The name of line `n` shown.
    fn name(&self, n: usize) -> &Name {
        &self.laid.names[self.shown_lines[n]]
    }

    /// The line shown at height `y`, absolute.
    fn line_at(&self, y: f32) -> Option<usize> {
        rows::at(&self.tops, y - self.area.top())
    }

    /// The top of line `n` and its height, absolute.
    fn row(&self, n: usize) -> (f32, f32) {
        (self.area.top() + self.tops[n], self.tops[n + 1] - self.tops[n])
    }

    /// The middle of line `n`, absolute.
    fn middle(&self, n: usize) -> f32 {
        self.area.top() + (self.tops[n] + self.tops[n + 1]) / 2.0
    }
}

impl Timeline {
    pub(super) fn timeline(&mut self, ui: &mut egui::Ui) {
        let began = Instant::now();
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        self.names_edge(ui, rect);
        let area = Rect::from_min_max(egui::pos2(rect.left() + self.labels, rect.top() + RULER), rect.max);
        self.interact(ui, &response, area);
        let frame = self.lay_out(ui, rect, area);
        let open = self
            .meaning
            .as_ref()
            .map(|meaning| meaning.kernel.open())
            .unwrap_or_default();
        let pointer = response.hover_pos();
        let pointed = pointer
            .filter(|pointer| pointer.y >= area.top())
            .and_then(|pointer| frame.line_at(pointer.y))
            .map(|n| frame.lines[n]);
        let at = pointer
            .filter(|pointer| pointer.x >= area.left())
            .map(|pointer| frame.view.cycles(pointer.x));
        self.keys(ui, pointed, at, &open);

        let painter = ui.painter_at(rect);
        let palette = Palette::of(ui.visuals());
        self.backgrounds(&painter, &frame, ui.visuals(), &palette);
        let drawn = self.draw_lines(ui, &painter, &frame, &open, &palette);
        self.over(ui, &painter, &frame, &drawn, &palette, pointer);
        self.painted = began.elapsed().as_secs_f64() * 1e3;
        self.names_hover(ui, &response, &frame, &drawn.elided);
        self.hover(response, &painter, &frame, &open, &drawn, &palette);
    }

    /// The lines laid out and those that fit `area`, those pinned first,
    /// then those scrolled to; the scroll bar read, its thumb dragged or its
    /// track clicked.
    fn lay_out(&mut self, ui: &egui::Ui, rect: Rect, area: Rect) -> Layout {
        let laid = self.laid();
        let (shown_lines, scroll, furthest) = rows::visible(&laid.lines, area.height(), self.scroll);
        self.scroll = scroll;
        let lines: Vec<Line> = shown_lines.iter().map(|&n| laid.lines[n]).collect();
        let pinned = rows::pinned(&lines);
        let tops = rows::tops(&lines, area.height());
        let shown = lines.len().min(tops.partition_point(|&top| top < area.height()).max(1));
        self.page = shown.saturating_sub(pinned + 1).max(1);
        let bottom = (area.top() + tops[lines.len()]).min(area.bottom());
        let scrolled = laid.lines.len() - rows::pinned(&laid.lines);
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
        if let Some(thumb) = thumb {
            self.scrollbar(ui, track, thumb, scrolled, furthest);
        }
        Layout {
            rect,
            area,
            view: self.view(area),
            laid,
            shown_lines,
            lines,
            tops,
            shown,
            bottom,
            track,
            thumb,
        }
    }

    /// The backgrounds: the column of names and the headers on the surface,
    /// every other data row striped by its place among all the lines, so
    /// that the stripes scroll with them; then the grid, under the data.
    fn backgrounds(&self, painter: &egui::Painter, frame: &Layout, visuals: &egui::Visuals, palette: &Palette) {
        let (rect, area) = (frame.rect, frame.area);
        let grid = Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color);
        painter.rect_filled(
            Rect::from_min_max(rect.min, egui::pos2(area.left(), rect.bottom())),
            0.0,
            palette.surface,
        );
        for (n, &line) in frame.lines.iter().enumerate().take(frame.shown) {
            let (top, height) = frame.row(n);
            let header = matches!(line, Line::Section(_));
            if header || frame.shown_lines[n] % 2 == 1 {
                painter.rect_filled(
                    Rect::from_min_max(egui::pos2(area.left(), top), egui::pos2(area.right(), top + height)),
                    0.0,
                    if header {
                        palette.surface
                    } else {
                        visuals.faint_bg_color
                    },
                );
            }
            if header {
                let y = top + height - 0.5;
                painter.line_segment([egui::pos2(rect.left(), y), egui::pos2(area.right(), y)], grid);
            }
        }
        let view = &frame.view;
        for (at, _) in ticks(view.start, view.span, view.width, self.frequency()) {
            let x = view.x(at);
            painter.line_segment(
                [egui::pos2(x, rect.top() + RULER - 6.0), egui::pos2(x, frame.bottom)],
                grid,
            );
        }
        let x = area.left() - 0.5;
        painter.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], grid);
    }
}

/// `galley` on a plate of `fill`, at `at`, `margin` pixels around it.
fn plate(painter: &egui::Painter, at: egui::Pos2, galley: Arc<egui::Galley>, fill: egui::Color32, margin: f32) {
    let rect = Rect::from_min_size(at, galley.size());
    painter.rect_filled(rect.expand(margin), 2.0, fill);
    painter.galley(rect.min, galley, egui::Color32::PLACEHOLDER);
}

#[cfg(test)]
mod tests;
