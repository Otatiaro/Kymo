//! The views left behind, to go back to and forward again (Alt + ← / →), as
//! a browser does with pages: a view joins the history once it stands
//! still, so that a zoom or a drag is one step, not a step per frame.

use super::Timeline;

/// How many views the history keeps each way.
const KEPT: usize = 64;

/// A view: its left edge and its width, in cycles from the origin.
pub(super) type Shown = (f64, f64);

#[derive(Default)]
pub(super) struct History {
    back: Vec<Shown>,
    ahead: Vec<Shown>,
    /// The view standing still last, which a new one pushes back.
    settled: Option<Shown>,
}

impl History {
    /// Takes in the view `now` at the end of a frame, `moving` while it moves:
    /// a view other than the last one settled, once still, pushes that one
    /// back and drops the views ahead.
    pub(super) fn settle(&mut self, now: Shown, moving: bool) {
        if moving {
            return;
        }
        match self.settled {
            Some(settled) if settled != now => {
                self.back.push(settled);
                if self.back.len() > KEPT {
                    self.back.remove(0);
                }
                self.ahead.clear();
                self.settled = Some(now);
            }
            None => self.settled = Some(now),
            Some(_) => {}
        }
    }

    /// The view before `now`, `now` kept ahead; none at the first.
    pub(super) fn back(&mut self, now: Shown) -> Option<Shown> {
        let view = self.back.pop()?;
        self.ahead.push(now);
        self.ahead.truncate(KEPT);
        self.settled = Some(view);
        Some(view)
    }

    /// The view after `now`, `now` kept back; none at the last.
    pub(super) fn forward(&mut self, now: Shown) -> Option<Shown> {
        let view = self.ahead.pop()?;
        self.back.push(now);
        self.settled = Some(view);
        Some(view)
    }
}

impl Timeline {
    pub(super) fn back(&mut self) {
        if let Some(view) = self.history.back((self.start, self.span)) {
            (self.start, self.span) = view;
            self.glide = None;
        }
    }

    pub(super) fn forward(&mut self) {
        if let Some(view) = self.history.forward((self.start, self.span)) {
            (self.start, self.span) = view;
            self.glide = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Views that stood still come back in the reverse order, then forward
    /// again; a view that moves is not one of them until it stops.
    #[test]
    fn back_and_forward_go_through_the_views_that_stood_still() {
        let mut history = History::default();
        history.settle((0.0, 100.0), false);
        history.settle((5.0, 100.0), true);
        history.settle((10.0, 100.0), true);
        history.settle((10.0, 100.0), false);
        history.settle((10.0, 50.0), false);
        assert_eq!(history.back((10.0, 50.0)), Some((10.0, 100.0)));
        assert_eq!(history.back((10.0, 100.0)), Some((0.0, 100.0)));
        assert_eq!(history.back((0.0, 100.0)), None);
        assert_eq!(history.forward((0.0, 100.0)), Some((10.0, 100.0)));
        // Going back is no move of its own.
        history.settle((10.0, 100.0), false);
        assert_eq!(history.forward((10.0, 100.0)), Some((10.0, 50.0)));
        assert_eq!(history.forward((10.0, 50.0)), None);
    }

    /// The history keeps the last `KEPT` views back, the oldest let go.
    #[test]
    fn the_history_keeps_the_last_views() {
        let mut history = History::default();
        for n in 0..=KEPT + 10 {
            history.settle((n as f64, 100.0), false);
        }
        let mut now = ((KEPT + 10) as f64, 100.0);
        let mut back = 0;
        while let Some(view) = history.back(now) {
            now = view;
            back += 1;
        }
        assert_eq!(back, KEPT);
        assert_eq!(now, (10.0, 100.0));
    }

    /// A new view drops those ahead.
    #[test]
    fn a_new_view_drops_the_views_ahead() {
        let mut history = History::default();
        history.settle((0.0, 100.0), false);
        history.settle((1.0, 100.0), false);
        assert_eq!(history.back((1.0, 100.0)), Some((0.0, 100.0)));
        history.settle((0.0, 100.0), false);
        history.settle((2.0, 100.0), false);
        assert_eq!(history.forward((2.0, 100.0)), None);
        assert_eq!(history.back((2.0, 100.0)), Some((0.0, 100.0)));
    }
}
