use super::*;
use std::collections::HashMap as Map;
use std::sync::Arc;

#[derive(Default)]
struct Saved(Map<String, String>);

impl eframe::Storage for Saved {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }

    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.to_owned(), value);
    }

    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }

    fn flush(&mut self) {}
}

/// What a timeline saves, another restores: how the rows are drawn, the
/// lines without activity, the tab, the width of the names and the
/// bookmarks of the same capture; none for a capture of another content.
#[test]
fn what_is_saved_is_restored() {
    let mut timeline = jump::tests::timeline(&[Some(1000), Some(2000)]);
    timeline.identify(b"one");
    timeline.mode = Mode::Load;
    timeline.binning.statistic = Statistic::Max;
    timeline.binning.pixels = 32;
    timeline.quiet = true;
    timeline.tab = Tab::Statistics;
    timeline.labels = 300.0;
    timeline.bookmark(1500);
    let mut saved = Saved::default();
    timeline.save(&mut saved);
    let mut next = jump::tests::timeline(&[Some(1000), Some(2000)]);
    next.identify(b"one");
    next.restore(|key| eframe::Storage::get_string(&saved, key));
    assert_eq!(next.mode, Mode::Load);
    assert_eq!(next.binning, timeline.binning);
    assert!(next.quiet);
    assert_eq!(next.tab, Tab::Statistics);
    assert_eq!(next.labels, 300.0);
    assert_eq!(next.bookmarks, timeline.bookmarks);
    let mut other = jump::tests::timeline(&[Some(1000), Some(2000)]);
    other.identify(b"two");
    other.restore(|key| eframe::Storage::get_string(&saved, key));
    assert!(other.bookmarks.is_empty());
}

/// The lines laid out are kept until what they depend on changes: the same
/// ones frame after frame, others once the lines without activity show or
/// a namespace is unticked.
#[test]
fn the_lines_are_laid_out_again_only_when_needed() {
    let mut timeline = jump::tests::timeline(&[Some(1000), Some(2000)]);
    let first = timeline.laid();
    assert!(Arc::ptr_eq(&first, &timeline.laid()));
    timeline.quiet = true;
    let quiet = timeline.laid();
    assert!(!Arc::ptr_eq(&first, &quiet));
    let node = timeline.filter.node("app").expect("the namespace of app::tick");
    timeline.filter.toggle(node);
    let filtered = timeline.laid();
    assert!(!Arc::ptr_eq(&quiet, &filtered));
    assert!(filtered.lines.len() < first.lines.len(), "{:?}", filtered.lines);
}

/// The timeline opens on an event, marked, at the middle of the view as
/// wide as asked; or on a range, selected and framed; a note bookmarks it.
/// A time needs the frequency, an index an event of the capture.
#[test]
fn the_timeline_opens_where_asked() {
    let mut timeline = jump::tests::timeline(&[Some(0), Some(1_000_000), Some(2_000_000), Some(3_000_000)]);
    let at = |index| Place::At {
        at: Instant::Index(index),
        zoom: None,
    };
    timeline
        .go(&Goto {
            place: at(2),
            note: Some("look".to_owned()),
        })
        .unwrap();
    assert_eq!(timeline.picked, Some((2_000_000, 2_000_000)));
    assert_eq!(timeline.span, AT.1);
    assert_eq!(timeline.start + timeline.span / 2.0, 2_000_000.0);
    assert_eq!(timeline.bookmarks[0].name, "look");
    assert_eq!(timeline.bookmarks[0].cycles, 2_000_000);
    let range = Place::Range {
        from: Instant::Index(1),
        to: Instant::Index(3),
    };
    timeline
        .go(&Goto {
            place: range,
            note: None,
        })
        .unwrap();
    assert_eq!(timeline.selection, Some((1_000_000, 3_000_000)));
    assert_eq!((timeline.start, timeline.span), (1_000_000.0, 2_000_000.0));
    let error = |timeline: &mut Timeline, place| timeline.go(&Goto { place, note: None }).unwrap_err().to_string();
    assert!(error(&mut timeline, at(9)).contains("no event #9"));
    let seconds = Place::At {
        at: Instant::Seconds(0.5),
        zoom: None,
    };
    assert!(error(&mut timeline, seconds).contains("frequency"));
    let backwards = Place::Range {
        from: Instant::Index(3),
        to: Instant::Index(1),
    };
    assert!(error(&mut timeline, backwards).contains("after"));
    // With a frequency, a time and a zoom.
    Arc::get_mut(&mut timeline.trace).unwrap().frequency = Some(1e6);
    let zoomed = Place::At {
        at: Instant::Seconds(1.5),
        zoom: Some(0.2),
    };
    timeline
        .go(&Goto {
            place: zoomed,
            note: None,
        })
        .unwrap();
    assert_eq!(timeline.span, 200_000.0);
    assert_eq!(timeline.picked, Some((1_500_000, 1_500_000)));
}

/// Esc is the timeline's while its keys are read and no text field nor
/// menu had the keyboard as the last frame ended.
#[test]
fn esc_is_the_timeline_s_unless_a_field_had_the_keyboard() {
    let mut timeline = jump::tests::timeline(&[Some(1000)]);
    assert!(timeline.escapes());
    timeline.typing = true;
    assert!(!timeline.escapes());
    timeline.typing = false;
    timeline.keyboard = false;
    assert!(!timeline.escapes());
}

/// A value saved out of its bounds comes back within them, one that does
/// not read is left; a capture without bookmarks leaves no key.
#[test]
fn what_does_not_read_is_left_and_no_bookmark_leaves_no_key() {
    let mut timeline = jump::tests::timeline(&[Some(1000)]);
    let saved = Saved(Map::from([
        (NAMES.to_owned(), "5000".to_owned()),
        (PIXELS.to_owned(), "lots".to_owned()),
        (MODE.to_owned(), "Sideways".to_owned()),
    ]));
    timeline.restore(|key| eframe::Storage::get_string(&saved, key));
    assert_eq!(timeline.labels, *LABELS_RANGE.end());
    assert_eq!(timeline.binning, Binning::default());
    assert_eq!(timeline.mode, Mode::Auto);
    let mut saved = Saved::default();
    timeline.save(&mut saved);
    assert!(!saved.0.keys().any(|key| key.starts_with("bookmarks of")));
}
