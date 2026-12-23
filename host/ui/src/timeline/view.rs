//! The view: the cycles it shows, and their pixels.

use super::rows::Mark;
use super::times::grouped;
use super::{NARROWEST, TICK};
use kymo::model::nearest;

/// The view's mapping between cycles and pixels.
pub(crate) struct View {
    /// The cycles the view counts from.
    pub origin: i64,
    /// The left edge and the width, in cycles from `origin`.
    pub start: f64,
    pub span: f64,
    /// The left edge and the width, in pixels.
    pub left: f32,
    pub width: f64,
}

/// `value` in the precision egui draws with.
pub(crate) fn single(value: f64) -> f32 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "no conversion but `as` goes from f64 to f32; it rounds to the nearest"
    )]
    let single = value as f32;
    single
}

/// The position `value` falls in, counted from 0, the first for one before it.
pub(crate) fn position(value: f64) -> usize {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "no conversion but `as` goes from f64 to usize; it saturates"
    )]
    let position = value as usize;
    position
}

impl View {
    /// The right edge, in pixels.
    pub(crate) fn right(&self) -> f32 {
        self.left + single(self.width)
    }

    /// The last cycle in view, absolute.
    pub(crate) fn end(&self) -> i64 {
        self.origin + nearest((self.start + self.span).ceil())
    }

    /// The pixel of `cycles` from the origin.
    pub(crate) fn x(&self, cycles: f64) -> f32 {
        self.left + single((cycles - self.start) / self.span * self.width)
    }

    /// The pixel column of `cycles`, absolute.
    pub(crate) fn column(&self, cycles: i64) -> f32 {
        self.x((cycles - self.origin) as f64).floor()
    }

    /// The cycles, absolute, at pixel `x`.
    pub(crate) fn cycles(&self, x: f32) -> i64 {
        self.origin + nearest(self.start + f64::from(x - self.left) / self.width * self.span)
    }

    /// The marks in view, at least a pixel wide, merged where they touch.
    pub(super) fn bands(&self, marks: impl Iterator<Item = Mark>) -> Vec<(f32, f32)> {
        let (low, high) = (self.cycles(self.left), self.end());
        let mut bands: Vec<(f32, f32)> = Vec::new();
        for mark in marks.filter(|mark| mark.to >= low && mark.from <= high) {
            let from = self.x((mark.from - self.origin) as f64).floor().max(self.left - 1.0);
            let to = self.x((mark.to - self.origin) as f64).ceil().max(from + 1.0);
            match bands.last_mut() {
                Some(band) if from <= band.1 => band.1 = band.1.max(to),
                _ => bands.push((from, to)),
            }
        }
        bands
    }
}

/// A loss's band from column `from` to `to`, drawn: the columns its grey
/// fills, if any, and its red edges, a column each, its first and its last.
/// A band a pixel wide is only a red edge.
pub(super) fn edged((from, to): (f32, f32)) -> (Option<(f32, f32)>, Vec<f32>) {
    if to - from <= 1.0 {
        return (None, vec![from]);
    }
    let fill = (to - from > 2.0).then_some((from + 1.0, to - 1.0));
    (fill, vec![from, to - 1.0])
}

/// The widest view of a capture from `first` to `last` cycles.
pub(super) fn widest(first: f64, last: f64) -> f64 {
    ((last - first) * 1.05).max(NARROWEST)
}

/// The view of the whole capture from `first` to `last` cycles: its left
/// edge and its width, a margin after the last event.
pub(super) fn whole(first: f64, last: f64) -> (f64, f64) {
    (first, widest(first, last))
}

/// `start` within the bounds a view of `span` cycles may start at: no
/// earlier than the first event, no later than half a view before the last.
pub(super) fn clamped(start: f64, span: f64, first: f64, last: f64) -> f64 {
    start.clamp(first, (last - span / 2.0).max(first))
}

/// The view of `span` cycles centred on `at`, within the bounds of
/// `clamped`: its left edge and its width, the same.
pub(super) fn centred(at: f64, span: f64, first: f64, last: f64) -> (f64, f64) {
    (clamped(at - span / 2.0, span, first, last), span)
}

/// The ruler's ticks in a view from `start` over `span` cycles, `width`
/// pixels wide: each one's cycles and label, in seconds with the decimals
/// the step needs when the frequency is known, else in cycles; the digits
/// grouped by three, so that a fine step reads as the time it is.
pub(super) fn ticks(start: f64, span: f64, width: f64, frequency: Option<f64>) -> Vec<(f64, String)> {
    let hz = frequency.unwrap_or(1.0);
    let wanted = TICK * span / width / hz;
    let magnitude = 10f64.powf(wanted.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|n| n * magnitude)
        .find(|step| *step >= wanted)
        .unwrap_or(10.0 * magnitude);
    let suffix = match frequency {
        None => " cycles",
        Some(_) => " s",
    };
    // A step of 1e-6 may read as 0.99999…e-6: the tolerance keeps its decimals at 6.
    let decimals = position((-step.log10() - 1e-6).ceil());
    let mut ticks = Vec::new();
    let mut tick = (start / hz / step).ceil();
    loop {
        let at = tick * step * hz;
        if at > start + span {
            break;
        }
        ticks.push((at, format!("{}{suffix}", grouped(tick * step, decimals))));
        tick += 1.0;
    }
    ticks
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole view shows every event and no time before the first.
    #[test]
    fn the_whole_view_starts_at_the_first_event_and_shows_the_last() {
        for (first, last) in [(0.0, 1e6), (-500.0, 2e9), (0.0, 10.0), (3.0, 3.0)] {
            let (start, span) = whole(first, last);
            assert_eq!(start, first, "{first} {last}");
            assert!(start + span >= last, "{first} {last}: ends at {}", start + span);
        }
    }

    /// Panning or zooming never shows time before the first event.
    #[test]
    fn a_view_never_starts_before_the_first_event() {
        for start in [-1e9, -1.0, 0.0] {
            assert_eq!(clamped(start, 1000.0, 0.0, 1e6), 0.0);
        }
        assert_eq!(clamped(5e5, 1000.0, 0.0, 1e6), 5e5);
    }

    /// Going to an event keeps the zoom and centres the view on it, or
    /// shows it at an end of the capture.
    #[test]
    fn going_to_an_event_centres_it_at_the_same_zoom() {
        assert_eq!(centred(5e5, 1000.0, 0.0, 1e6), (5e5 - 500.0, 1000.0));
        for at in [0.0, 100.0, 1e6] {
            let (start, span) = centred(at, 1000.0, 0.0, 1e6);
            assert_eq!(span, 1000.0);
            assert!(start <= at && at <= start + span, "{at}: {start} {span}");
        }
    }

    /// A loss's band is grey between two red edges, each a column inside
    /// it; a band a pixel wide is a red edge alone, two pixels wide two
    /// edges and no grey.
    #[test]
    fn a_loss_is_grey_edged_in_red_or_a_red_line() {
        assert_eq!(edged((10.0, 11.0)), (None, vec![10.0]));
        assert_eq!(edged((10.0, 12.0)), (None, vec![10.0, 11.0]));
        assert_eq!(edged((10.0, 13.0)), (Some((11.0, 12.0)), vec![10.0, 12.0]));
        assert_eq!(edged((10.0, 50.0)), (Some((11.0, 49.0)), vec![10.0, 49.0]));
        // Every column of the band is painted, once.
        for to in 11..60 {
            let (fill, edges) = edged((10.0, to as f32));
            let mut columns: Vec<f32> = edges.clone();
            if let Some((from, to)) = fill {
                columns.extend((from as i32..to as i32).map(|x| x as f32));
            }
            columns.sort_by(f32::total_cmp);
            let expected: Vec<f32> = (10..to).map(|x| x as f32).collect();
            assert_eq!(columns, expected, "to {to}");
        }
    }

    /// A tick reads as the time it is, in seconds, its decimals those of the
    /// step and grouped by three, however fine the step.
    #[test]
    fn a_tick_reads_in_seconds_to_its_step() {
        let hz = 1e9;
        // 1 000 pixels over 1.3 ms: a step of 200 µs.
        let labels = |start: f64, span: f64| -> Vec<String> {
            ticks(start * hz, span * hz, 1000.0, Some(hz))
                .into_iter()
                .map(|(_, label)| label)
                .collect()
        };
        assert!(labels(14.9676, 1.3e-3).contains(&"14.967 8 s".to_owned()));
        // 1 000 pixels over 1.3 µs: a step of 200 ns.
        assert!(labels(2.0, 1.3e-6).contains(&"2.000 000 4 s".to_owned()));
        // A step of exactly a microsecond, six decimals.
        assert!(labels(0.0, 6.5e-6).contains(&"0.000 001 s".to_owned()));
    }

    /// A tick at the origin reads 0, not -0, from a view starting just
    /// before it, in seconds and in cycles.
    #[test]
    fn no_tick_reads_minus_zero() {
        for frequency in [Some(250e6), None] {
            let ticks = ticks(-3.0, 1e6, 1000.0, frequency);
            assert!(!ticks.is_empty());
            for (_, label) in ticks {
                assert!(!label.starts_with("-0"), "{label}");
            }
        }
    }
}
