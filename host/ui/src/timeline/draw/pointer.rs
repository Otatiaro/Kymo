//! The pointer on the timeline: the edge of the column of names dragged,
//! the view dragged, zoomed and glided, a range selected or its edges
//! moved, the lines scrolled by the wheel or the scroll bar.

use super::super::{LABELS_RANGE, ROW, Timeline, position};
use eframe::egui::{self, Rect, Sense};

/// The width of the grip on the edge of the column of names, in pixels.
const EDGE: f32 = 6.0;

/// How near an edge of the selection, in pixels, the pointer grabs it.
const GRIP: f32 = 4.0;

/// How many lines a notch of the wheel scrolls.
const LINES: f32 = 3.0;

/// How much a step of the wheel zooms, by pixel it scrolls: about a quarter
/// for a notch of 40 pixels.
const ZOOM: f64 = 0.0055;

impl Timeline {
    /// The edge of the column of names, dragged, widens or narrows it, at
    /// the pointer, so that it does not drift from it past a bound.
    pub(super) fn names_edge(&mut self, ui: &egui::Ui, rect: Rect) {
        let edge = Rect::from_center_size(
            egui::pos2(rect.left() + self.labels, rect.center().y),
            egui::vec2(EDGE, rect.height()),
        );
        let resize = ui.interact(edge, ui.scope_id().with("names edge"), Sense::drag());
        if resize.hovered() || resize.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if resize.dragged()
            && let Some(pointer) = resize.interact_pointer_pos()
        {
            self.labels = (pointer.x - rect.left()).clamp(*LABELS_RANGE.start(), *LABELS_RANGE.end());
        }
    }

    /// The view moved by `response`, over the data of `area`: glided, the
    /// whole capture at a double click, dragged, a range selected, zoomed or
    /// scrolled by the wheel; the lines scrolled by the wheel over the names.
    pub(super) fn interact(&mut self, ui: &egui::Ui, response: &egui::Response, area: Rect) {
        let width = f64::from(area.width().max(1.0));
        let dt = f64::from(ui.input(|input| input.unstable_dt));
        if self.glide(dt, width, response.is_pointer_button_down_on()) {
            ui.ctx().request_repaint();
        }
        // A click forgets what the click before replaced in the window: a
        // double click gives back only what its own first click replaced.
        if response.clicked() && !response.double_clicked() {
            self.unpinned = None;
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
        self.select(ui, response, area);
        self.moving = response.dragged() && response.drag_delta() != egui::Vec2::ZERO;
        if response.dragged() {
            match (self.anchor, response.interact_pointer_pos()) {
                (Some(anchor), Some(pointer)) => {
                    let to = self.view(area).cycles(pointer.x);
                    self.selection = (to != anchor).then(|| (anchor.min(to), anchor.max(to)));
                }
                _ => self.start -= f64::from(response.drag_delta().x) * self.span / width,
            }
        }
        let let_go = response.drag_stopped() && self.anchor.take().is_none();
        // Esc clears the selection, unless it leaves a text field or a menu:
        // one that had the keyboard as the last frame ended.
        if self.escapes() && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.selection = None;
            self.picked = None;
        }
        if response.hovered() {
            self.wheel(ui, response, area);
        }
        self.clamp();
        // Let go during a scroll, the view glides on, from the view as this
        // frame leaves it.
        if let_go {
            self.release(f64::from(ui.input(|input| input.pointer.velocity().x)));
            ui.ctx().request_repaint();
        }
        self.moving |= self.glide.is_some();
    }

    /// Whether Esc is the timeline's: its keys read, and no text field nor
    /// menu had the keyboard as the last frame ended.
    pub(in crate::timeline) fn escapes(&self) -> bool {
        self.keyboard && !self.typing
    }

    /// A drag starting with shift held selects a range; one starting on an
    /// edge of the selection moves that edge, the other its anchor. Both
    /// from where the button went down: a drag starts some pixels further.
    fn select(&mut self, ui: &egui::Ui, response: &egui::Response, area: Rect) {
        let grabbed = |timeline: &Self, x: f32| {
            let (from, to) = timeline.selection?;
            let view = timeline.view(area);
            let edges = (view.x((from - view.origin) as f64), view.x((to - view.origin) as f64));
            grab(edges, x).map(|start| if start { to } else { from })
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
                self.anchor = Some(self.view(area).cycles(pressed.x));
            } else if let Some(other) = grabbed(self, pressed.x) {
                self.anchor = Some(other);
            }
        }
    }

    /// The wheel: over the names, the lines scrolled, as it comes and not
    /// smoothed, a notch, a trackpad's pixels or a page each their share,
    /// the rest of a line kept for the next; over the data, the view zoomed
    /// at the pointer, or scrolled sideways.
    fn wheel(&mut self, ui: &egui::Ui, response: &egui::Response, area: Rect) {
        let Some(pointer) = response.hover_pos() else {
            return;
        };
        if pointer.x < area.left() {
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
                self.scroll = position(self.scroll as f64 + f64::from(whole));
            }
            return;
        }
        let width = f64::from(area.width().max(1.0));
        let (scroll, zoom) = ui.input(|input| (input.smooth_scroll_delta, input.zoom_delta()));
        self.moving |= scroll != egui::Vec2::ZERO || zoom != 1.0;
        if scroll.y != 0.0 || zoom != 1.0 {
            let at = (f64::from(pointer.x - area.left()) / width).clamp(0.0, 1.0);
            self.zoom(at, (-f64::from(scroll.y) * ZOOM).exp() / f64::from(zoom));
        }
        self.start -= f64::from(scroll.x) * self.span / width;
    }

    /// The scroll bar of the `scrolled` lines over `track`, its `thumb` at
    /// most `furthest` lines down: the thumb dragged keeps where it was
    /// grabbed under the pointer; the track clicked outside it scrolls a
    /// page towards the pointer.
    pub(super) fn scrollbar(&mut self, ui: &egui::Ui, track: Rect, thumb: Rect, scrolled: usize, furthest: usize) {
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
            self.scroll = position(f64::from(at.round())).min(furthest);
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
}

/// Which edge of a selection drawn from `from` to `to` pixel `x` grabs:
/// true for its start, false for its end, none for neither; the nearer one
/// when both are in reach.
pub(in crate::timeline) fn grab((from, to): (f32, f32), x: f32) -> Option<bool> {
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
pub(super) fn wheel_lines(unit: egui::MouseWheelUnit, page: f32) -> f32 {
    match unit {
        egui::MouseWheelUnit::Line => LINES,
        egui::MouseWheelUnit::Point => 1.0 / ROW,
        egui::MouseWheelUnit::Page => page,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(wheel_lines(egui::MouseWheelUnit::Line, 9.0), LINES);
        assert_eq!(wheel_lines(egui::MouseWheelUnit::Point, 9.0) * ROW, 1.0);
        assert_eq!(wheel_lines(egui::MouseWheelUnit::Page, 9.0), 9.0);
    }
}
