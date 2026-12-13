use super::*;
use crate::capture::Comparator;
use crate::decode::Decoded;
use crate::events::Event;
use crate::interrupts::Interrupts;
use crate::symbols::Symbols;
use crate::values::Number;

/// An ITM stream built packet by packet.
#[derive(Default)]
struct Stream(Vec<u8>);

impl Stream {
    /// A data value written through `comparator`, of `size` bytes.
    fn value(mut self, comparator: u8, value: u32, size: u8) -> Self {
        let code = match size {
            1 => 1,
            2 => 2,
            _ => 3,
        };
        let discriminator = 0x10 | comparator << 1 | 1;
        self.0.push(discriminator << 3 | 0b100 | code);
        self.0.extend(&value.to_le_bytes()[..usize::from(size)]);
        self
    }

    /// An anchor through comparator 0: a 4-byte data value.
    fn anchor(self, timestamp: u32) -> Self {
        self.value(0, timestamp, 4)
    }

    /// A local timestamp `cycles` after the one before.
    fn stamp(mut self, cycles: u32) -> Self {
        let mut delta = cycles - 1;
        self.0.push(0xc0);
        loop {
            let low = (delta & 0x7f) as u8;
            delta >>= 7;
            if delta == 0 {
                self.0.push(low);
                return self;
            }
            self.0.push(0x80 | low);
        }
    }

    /// A local timestamp `cycles` after the one before, delayed: its control 1.
    fn delayed(mut self, cycles: u32) -> Self {
        self = self.stamp(cycles);
        let at = self.0.iter().rposition(|&byte| byte == 0xc0).expect("a timestamp");
        self.0[at] = 0xd0;
        self
    }

    /// An exception packet: hardware source 1, the exception's number and the
    /// function's two bits.
    fn exception(mut self, number: u16, function: u8) -> Self {
        self.0
            .extend([0x0e, number as u8, (function << 4) | (number >> 8) as u8]);
        self
    }

    /// An event counter packet: the counters `wrapped`.
    fn counter(mut self, wrapped: u8) -> Self {
        self.0.extend([0x05, wrapped]);
        self
    }

    /// The DWT's periodic tick: an event counter packet with `CYC`.
    fn tick(self) -> Self {
        self.counter(itm::CYC)
    }

    /// Ticks `spacings` cycles apart, the first one cycle in.
    fn ticks(self, spacings: &[u32]) -> Self {
        spacings
            .iter()
            .fold(self.tick().stamp(1), |stream, &spacing| stream.tick().stamp(spacing))
    }

    fn overflow(mut self) -> Self {
        self.0.push(0x70);
        self
    }

    /// A zero that starts no synchronisation packet.
    fn malformed(mut self) -> Self {
        self.0.push(0x00);
        self
    }
}

const LEVEL: Watch = Watch {
    comparator: 1,
    address: 0x2000_0100,
    size: 2,
};

fn expected(anchors: &[(i64, u32)]) -> Vec<Expected> {
    anchors
        .iter()
        .enumerate()
        .map(|(element, &(cycles, timestamp))| Expected {
            element,
            cycles,
            timestamp,
        })
        .collect()
}

#[test]
fn a_sample_is_dated_from_the_anchor_before_it() {
    let stream = Stream::default()
        .anchor(0x100)
        .stamp(10)
        .value(1, 42, 2)
        .stamp(300)
        .anchor(0x200)
        .stamp(700);
    let dated = date(&stream.0, 0, &[LEVEL], &expected(&[(1_000, 0x100), (2_000, 0x200)]));
    assert_eq!(
        dated,
        Dated {
            samples: vec![(0, 42, 1_300)],
            span: Some((1_000, 2_000)),
            anchors: 2,
            ..Dated::default()
        }
    );
}

#[test]
fn the_itm_clock_counts_each_delta_plus_one() {
    // Ten timestamps of 100 cycles between the anchors: the sum of the deltas
    // alone falls 10 cycles short, beyond the tolerance.
    let mut stream = Stream::default().anchor(0x100);
    for _ in 0..10 {
        stream = stream.stamp(100);
    }
    let stream = stream.value(1, 1, 2).stamp(50).anchor(0x200).stamp(50);
    let dated = date(&stream.0, 0, &[LEVEL], &expected(&[(1_000, 0x100), (2_000, 0x200)]));
    assert_eq!(dated.gaps, []);
    assert_eq!(dated.samples, [(0, 1, 1_950)]);
}

#[test]
fn incoherent_anchors_are_a_gap() {
    let stream = Stream::default()
        .anchor(0x100)
        .stamp(10)
        .value(1, 42, 2)
        .stamp(300)
        .anchor(0x200)
        .stamp(700 + TOLERANCE as u32 + 1);
    let dated = date(&stream.0, 0, &[LEVEL], &expected(&[(1_000, 0x100), (2_000, 0x200)]));
    assert_eq!(dated.gaps, [(1_000, 2_000)]);
    assert_eq!(dated.samples, []);
    assert_eq!(dated.dropped, [(0, 1_000)]);

    let within = Stream::default()
        .anchor(0x100)
        .stamp(10)
        .anchor(0x200)
        .stamp(1_000 + TOLERANCE as u32);
    let dated = date(&within.0, 0, &[LEVEL], &expected(&[(1_000, 0x100), (2_000, 0x200)]));
    assert_eq!(dated.gaps, []);
}

#[test]
fn an_overflow_between_anchors_is_a_gap() {
    let stream = Stream::default()
        .anchor(0x100)
        .stamp(10)
        .value(1, 42, 2)
        .overflow()
        .stamp(300)
        .anchor(0x200)
        .stamp(700);
    let dated = date(&stream.0, 0, &[LEVEL], &expected(&[(1_000, 0x100), (2_000, 0x200)]));
    assert_eq!(dated.overflows, 1);
    assert_eq!(dated.gaps, [(1_000, 2_000)]);
    assert_eq!(dated.dropped, [(0, 1_000)]);
}

#[test]
fn a_malformed_packet_between_anchors_is_a_gap_but_no_overflow() {
    let stream = Stream::default()
        .anchor(0x100)
        .stamp(10)
        .value(1, 42, 2)
        .malformed()
        .stamp(300)
        .anchor(0x200)
        .stamp(700);
    let dated = date(&stream.0, 0, &[LEVEL], &expected(&[(1_000, 0x100), (2_000, 0x200)]));
    assert_eq!(dated.overflows, 0);
    assert_eq!(dated.gaps, [(1_000, 2_000)]);
    assert_eq!(dated.dropped, [(0, 1_000)]);
}

#[test]
fn an_anchor_timestamp_seen_again_matches_the_later_write() {
    // The ring's 32-bit timestamp comes back to a value it carried before: the
    // third anchor matches its own write, not the first one.
    let stream = Stream::default()
        .anchor(0x100)
        .stamp(10)
        .anchor(0x200)
        .stamp(1_000)
        .value(1, 42, 2)
        .stamp(300)
        .anchor(0x100)
        .stamp(700);
    let dated = date(
        &stream.0,
        0,
        &[LEVEL],
        &expected(&[(1_000, 0x100), (2_000, 0x200), (3_000, 0x100)]),
    );
    assert_eq!(dated.gaps, []);
    assert_eq!(dated.samples, [(0, 42, 2_300)]);
}

/// Three anchors, at 1000, 1500 and 2000 cycles, the middle one misdated by
/// 200 cycles through `middle`, a sample on each side of it.
fn around_a_misdated_anchor(middle: impl FnOnce(Stream) -> Stream) -> Dated {
    let stream = Stream::default().anchor(0x100).stamp(10).value(1, 42, 2).stamp(300);
    let stream = middle(stream.anchor(0x180))
        .value(1, 43, 2)
        .stamp(100)
        .anchor(0x200)
        .stamp(200);
    date(
        &stream.0,
        0,
        &[LEVEL],
        &expected(&[(1_000, 0x100), (1_500, 0x180), (2_000, 0x200)]),
    )
}

#[test]
fn an_anchor_with_a_delayed_or_shared_timestamp_dates_nothing() {
    for (what, middle) in [
        (
            "delayed",
            (|stream: Stream| stream.delayed(400)) as fn(Stream) -> Stream,
        ),
        ("shared with an exception", |stream| {
            stream.exception(45, 0b01).stamp(400)
        }),
        ("shared with a sample", |stream| stream.value(1, 7, 2).stamp(400)),
    ] {
        let dated = around_a_misdated_anchor(middle);
        assert_eq!(dated.gaps, [], "{what}");
        assert_eq!((dated.anchors, dated.set_aside), (2, 1), "{what}");
        assert_eq!(dated.span, Some((1_000, 2_000)), "{what}");
        assert_eq!(dated.samples.first(), Some(&(0, 42, 1_300)), "{what}");
        assert_eq!(dated.samples.last(), Some(&(0, 43, 1_800)), "{what}");
    }

    // The same anchor, synchronous and alone, is a reference: 200 cycles off.
    let dated = around_a_misdated_anchor(|stream| stream.stamp(400));
    assert_eq!((dated.anchors, dated.set_aside), (3, 0));
    assert_eq!(dated.gaps, [(1_000, 1_500), (1_500, 2_000)]);
}

#[test]
fn a_missing_anchor_is_a_gap() {
    // The event at 1500 starts at slot 0, but its anchor never came: the
    // stream lost it, or the comparator watched something else meanwhile.
    let stream = Stream::default()
        .anchor(0x100)
        .stamp(10)
        .value(1, 42, 2)
        .stamp(300)
        .anchor(0x200)
        .stamp(700);
    let dated = date(
        &stream.0,
        0,
        &[LEVEL],
        &expected(&[(1_000, 0x100), (1_500, 0x180), (2_000, 0x200)]),
    );
    assert_eq!(dated.anchors, 2);
    assert_eq!(dated.gaps, [(1_000, 2_000)]);
    assert_eq!(dated.samples, []);
}

#[test]
fn a_write_to_the_anchor_that_is_no_event_start_is_not_an_anchor() {
    // An event wrapping around the ring writes its tail over slot 0: the
    // anchor's comparator sends a word that no event of the trace carries.
    let stream = Stream::default()
        .anchor(0xdead)
        .stamp(5)
        .anchor(0x100)
        .stamp(10)
        .value(1, 42, 2)
        .stamp(300)
        .anchor(0xbeef)
        .stamp(100)
        .anchor(0x200)
        .stamp(600);
    let dated = date(&stream.0, 0, &[LEVEL], &expected(&[(1_000, 0x100), (2_000, 0x200)]));
    assert_eq!(dated.gaps, []);
    assert_eq!(dated.samples, [(0, 42, 1_300)]);
}

#[test]
fn samples_outside_the_anchors_are_undated() {
    let stream = Stream::default()
        .value(1, 1, 2)
        .stamp(10)
        .anchor(0x100)
        .stamp(10)
        .anchor(0x200)
        .stamp(1_000)
        .value(1, 2, 2)
        .stamp(10)
        .value(1, 3, 2);
    let dated = date(&stream.0, 0, &[LEVEL], &expected(&[(1_000, 0x100), (2_000, 0x200)]));
    assert_eq!(dated.undated, 3);
    assert_eq!(dated.samples, []);

    let none = date(&stream.0, 0, &[LEVEL], &[]);
    assert_eq!((none.undated, none.anchors, none.span), (3, 0, None));
}

const ENTERED: u8 = 0b01;
const EXITED: u8 = 0b10;
const RETURNED: u8 = 0b11;

fn exception(number: u16, function: Function, cycles: i64) -> Exception {
    Exception {
        number,
        function,
        cycles,
        delayed: None,
        shared: false,
    }
}

#[test]
fn exceptions_are_dated_between_anchors() {
    // TIM2 (exception 61) enters, exits and returns to the thread; the exit
    // and the return share their timestamp, as the core sends them.
    let stream = Stream::default()
        .exception(15, ENTERED)
        .stamp(5)
        .anchor(0x100)
        .stamp(10)
        .exception(61, ENTERED)
        .stamp(100)
        .exception(61, EXITED)
        .exception(0, RETURNED)
        .stamp(200)
        .anchor(0x200)
        .stamp(700)
        .exception(271, ENTERED)
        .stamp(5);
    let dated = date(&stream.0, 0, &[LEVEL], &expected(&[(1_000, 0x100), (2_000, 0x200)]));
    assert_eq!(dated.gaps, []);
    assert_eq!(
        dated.exceptions,
        [
            exception(61, Function::Entered, 1_100),
            exception(61, Function::Exited, 1_300),
            exception(0, Function::Returned, 1_300),
        ]
    );
    assert_eq!((dated.exceptions_dropped, dated.exceptions_undated), (0, 2));
}

#[test]
fn an_exception_dated_by_a_delayed_timestamp_says_so() {
    // The exit's timestamp is delayed, shared by the return; the entry's is
    // not.
    let stream = Stream::default()
        .anchor(0x100)
        .stamp(10)
        .exception(61, ENTERED)
        .stamp(100)
        .exception(61, EXITED)
        .exception(0, RETURNED)
        .delayed(200)
        .anchor(0x200)
        .stamp(700);
    let dated = date(&stream.0, 0, &[LEVEL], &expected(&[(1_000, 0x100), (2_000, 0x200)]));
    // The exit and the return came between the entry's timestamp and theirs.
    let delayed: Vec<Option<i64>> = dated.exceptions.iter().map(|exception| exception.delayed).collect();
    assert_eq!(delayed, [None, Some(1_100), Some(1_100)]);
}

#[test]
fn an_exception_under_a_shared_timestamp_is_shared_but_an_exit_and_its_return() {
    // TIM2 exits and returns under one timestamp, as the core sends them:
    // exact. Then 62 exits and 14 is entered, a tail chain, under another:
    // both came after the timestamp before, at 1_300.
    let stream = Stream::default()
        .anchor(0x100)
        .stamp(10)
        .exception(61, ENTERED)
        .stamp(100)
        .exception(61, EXITED)
        .exception(0, RETURNED)
        .stamp(200)
        .exception(62, EXITED)
        .exception(14, ENTERED)
        .stamp(50)
        .anchor(0x200)
        .stamp(650);
    let dated = date(&stream.0, 0, &[LEVEL], &expected(&[(1_000, 0x100), (2_000, 0x200)]));
    let dating: Vec<(u16, Option<i64>, bool)> = dated
        .exceptions
        .iter()
        .map(|packet| (packet.number, packet.delayed, packet.shared))
        .collect();
    assert_eq!(
        dating,
        [
            (61, None, false),
            (61, None, false),
            (0, None, false),
            (62, Some(1_300), true),
            (14, Some(1_300), true),
        ]
    );
}

#[test]
fn exceptions_either_side_of_an_overflow_are_dated_from_their_anchors() {
    // The entry's timestamp comes before the overflow, dated from the anchor
    // before; the exit's after it, dated back from the anchor after.
    let stream = Stream::default()
        .anchor(0x100)
        .stamp(10)
        .exception(61, ENTERED)
        .stamp(100)
        .overflow()
        .exception(61, EXITED)
        .stamp(200)
        .anchor(0x200)
        .stamp(700);
    let dated = date(&stream.0, 0, &[LEVEL], &expected(&[(1_000, 0x100), (2_000, 0x200)]));
    assert_eq!(dated.gaps, [(1_100, 1_300)]);
    let cycles: Vec<i64> = dated.exceptions.iter().map(|e| e.cycles).collect();
    assert_eq!(cycles, [1_100, 1_300]);
    assert_eq!(dated.exceptions_dropped, 0);
}

#[test]
fn a_clock_that_disagrees_without_loss_dates_nothing_around_one() {
    // The first stretch has no loss but counts half its cycles: the second,
    // with an overflow, is a gap whole.
    let stream = Stream::default()
        .anchor(0x100)
        .stamp(10)
        .anchor(0x200)
        .stamp(499)
        .exception(61, ENTERED)
        .stamp(100)
        .overflow()
        .exception(61, EXITED)
        .stamp(200)
        .anchor(0x300)
        .stamp(700);
    let dated = date(
        &stream.0,
        0,
        &[LEVEL],
        &expected(&[(1_000, 0x100), (2_000, 0x200), (3_000, 0x300)]),
    );
    assert_eq!(dated.gaps, [(1_000, 2_000), (2_000, 3_000)]);
    assert_eq!(dated.exceptions, []);
    assert_eq!(dated.exceptions_dropped, 2);
}

#[test]
fn the_sides_of_a_loss_fit_between_their_anchors() {
    // 1 300 steps either side of the overflow for 1 000 cycles: a gap whole.
    let stream = Stream::default()
        .anchor(0x100)
        .stamp(10)
        .exception(61, ENTERED)
        .stamp(699)
        .overflow()
        .exception(61, EXITED)
        .stamp(200)
        .anchor(0x200)
        .stamp(599);
    let dated = date(&stream.0, 0, &[LEVEL], &expected(&[(1_000, 0x100), (2_000, 0x200)]));
    assert_eq!(dated.gaps, [(1_000, 2_000)]);
    assert_eq!(dated.exceptions_dropped, 2);
}

#[test]
fn a_packet_whose_timestamp_follows_an_overflow_is_dropped() {
    // The timestamp after the overflow counts from one it may have hidden.
    let stream = Stream::default()
        .anchor(0x100)
        .stamp(10)
        .exception(61, ENTERED)
        .overflow()
        .stamp(100)
        .anchor(0x200)
        .stamp(700);
    let dated = date(&stream.0, 0, &[LEVEL], &expected(&[(1_000, 0x100), (2_000, 0x200)]));
    assert_eq!(dated.gaps, [(1_000, 2_000)]);
    assert_eq!(dated.exceptions, []);
    assert_eq!(dated.exceptions_dropped, 1);
}

#[test]
fn the_summary_counts_the_exceptions() {
    let watched = Watched {
        anchors: 2,
        exceptions: vec![exception(61, Function::Entered, 1_100)],
        exceptions_dropped: 3,
        exceptions_undated: 1,
        ..Watched::default()
    };
    assert_eq!(
        summary(&watched),
        "0 samples of 0 watched variables, 2 anchors; 1 exception packets, \
         3 dropped in the gaps, 1 undated outside the anchors"
    );
    assert!(!summary(&Watched::default()).contains("exception"));
}

/// The function of an ARMv8-M comparator sending a data value of 2^`log2`
/// bytes on each write.
fn v8(log2: u32) -> u32 {
    WRITE_VALUE | DATA_VALUE_PACKET << 4 | log2 << 10
}

fn dwt(devarch: u32, comparators: &[(u32, u32, u32)]) -> Dwt {
    Dwt {
        devarch,
        ctrl: (comparators.len() as u32) << 28,
        baud: 2_000_000,
        comparators: comparators
            .iter()
            .map(|&(comp, mask, function)| Comparator { comp, mask, function })
            .collect(),
    }
}

#[test]
fn watches_read_both_architectures() {
    let armv8m = dwt(
        0x4770_1a02,
        &[
            (0x2000_0014, 0, v8(2)),
            (0x2000_0100, 0, v8(1)),
            (0x2000_0200, 0, v8(0)),
            (0x2000_0300, 0, WRITE_VALUE | 0b01 << 4 | 2 << 10),
            (0x2000_0400, 0, v8(2)),
        ],
    );
    let watch = |comparator, address, size| Watch {
        comparator,
        address,
        size,
    };
    assert_eq!(
        watches(&armv8m),
        [
            watch(0, 0x2000_0014, 4),
            watch(1, 0x2000_0100, 2),
            watch(2, 0x2000_0200, 1)
        ]
    );

    let armv7m = dwt(
        0,
        &[
            (0x2000_0014, 2, WRITE_VALUE),
            (0x2000_0100, 1, WRITE_VALUE),
            (0x2000_0200, 3, WRITE_VALUE),
            (0x2000_0300, 0, 0b0111),
        ],
    );
    assert_eq!(watches(&armv7m), [watch(0, 0x2000_0014, 4), watch(1, 0x2000_0100, 2)]);

    let silent = Dwt {
        ctrl: armv8m.ctrl | NO_TRACE_PACKETS,
        ..armv8m
    };
    assert_eq!(watches(&silent), []);
}

const RING: u64 = 0x2000_1000;
const SLOTS_OFFSET: u64 = 0x10;

fn ring() -> Ring {
    Ring {
        name: "kymo::ring".to_owned(),
        address: RING,
        slots: 4,
        size: 0x50,
        write_index_offset: 0,
        lapped_offset: 4,
        slots_offset: SLOTS_OFFSET,
    }
}

fn catalogue() -> Catalogue {
    let tick = Event {
        id: 0,
        name: "app::tick".to_owned(),
        size: 0,
        fields: Vec::new(),
        text: None,
    };
    Catalogue {
        events: [(0, tick)].into_iter().collect(),
        rings: Vec::new(),
        symbols: Symbols::of_numbers(&[(0x2000_0100, 2, "app::level", Reading::Signed(2))]),
        interrupts: Interrupts::default(),
        lines: Default::default(),
        code: Default::default(),
        warnings: Vec::new(),
    }
}

fn events<'a>(catalogue: &'a Catalogue, events: &[(u32, u32, i64)]) -> Vec<Element<'a>> {
    events
        .iter()
        .map(|&(index, timestamp, cycles)| Element::Event {
            event: Decoded {
                index,
                timestamp,
                event: &catalogue.events[&0],
                payload: Vec::new(),
            },
            cycles,
            seconds: None,
        })
        .collect()
}

#[test]
fn watched_variables_are_named_and_read_from_the_elf() {
    let catalogue = catalogue();
    let anchor = (RING + SLOTS_OFFSET + 4) as u32;
    let dwt = dwt(
        0x4770_1a02,
        &[(0x2000_0100, 0, v8(1)), (anchor, 0, v8(2)), (0x2000_0200, 0, v8(0))],
    );
    let stream = Stream::default()
        .value(1, 0x100, 4)
        .stamp(10)
        .value(0, 0xfffe, 2)
        .stamp(300)
        .value(2, 7, 1)
        .stamp(100)
        .value(1, 0x200, 4)
        .stamp(600);
    // Index 1 does not start at slot 0: no anchor expected.
    let elements = events(&catalogue, &[(0, 0x100, 1_000), (1, 0x150, 1_350), (4, 0x200, 2_000)]);
    let watched = watched(&catalogue, &ring(), &dwt, &stream.0, &elements);
    let level = Curve {
        subject: "app::level".to_owned(),
        field: None,
    };
    let unknown = Curve {
        subject: "0x20000200".to_owned(),
        field: None,
    };
    assert_eq!(watched.refused, None);
    assert_eq!(watched.curves, [level.clone(), unknown.clone()]);
    let at = |element, cycles| Edge {
        element,
        cycles,
        lost: false,
    };
    assert_eq!(
        watched.samples,
        [
            Sampled {
                curve: level,
                value: Number::Integer(-2),
                at: at(0, 1_300),
            },
            Sampled {
                curve: unknown,
                value: Number::Integer(7),
                at: at(1, 1_400),
            },
        ]
    );
    assert_eq!((watched.anchors, watched.span), (2, Some((1_000, 2_000))));
}

#[test]
fn a_watched_member_is_named_by_its_object_and_read_as_its_type() {
    let mut catalogue = catalogue();
    catalogue.symbols = Symbols::of_members(
        &[(0x2000_0300, 8, "app::axis")],
        &[
            (0x2000_0302, 0x2000_0300, "current", Reading::Signed(2)),
            (0x2000_0304, 0x2000_0300, "steps", Reading::Unsigned(4)),
        ],
    );
    let watch = |address, size| Watch {
        comparator: 0,
        address,
        size,
    };
    let curve = |subject: &str| Curve {
        subject: subject.to_owned(),
        field: None,
    };
    let readings = readings(
        &catalogue,
        &[watch(0x2000_0302, 2), watch(0x2000_0304, 4), watch(0x2000_0306, 2)],
    );
    assert_eq!(
        readings,
        [
            (curve("app::axis.current"), Reading::Signed(2)),
            (curve("app::axis.steps"), Reading::Unsigned(4)),
            // Inside the object, at no numeric member: by the offset, unsigned.
            (curve("app::axis+0x6"), Reading::Unsigned(2)),
        ]
    );
    assert_eq!(readings[0].1.read(&[0xfe, 0xff]), Some(Number::Integer(-2)));
}

#[test]
fn without_the_anchor_nothing_is_dated() {
    let catalogue = catalogue();
    let anchor = (RING + SLOTS_OFFSET + 4) as u32;
    for comparators in [
        &[(0x2000_0100, 0, v8(1))][..],
        &[(anchor, 0, v8(1))],
        &[(anchor + 4, 0, v8(2))],
    ] {
        let watched = watched(&catalogue, &ring(), &dwt(0x4770_1a02, comparators), &[], &[]);
        let refused = watched.refused.expect("refused");
        assert!(refused.contains("0x20001014"), "{refused}");
        assert_eq!(watched.curves, []);
    }
}

#[test]
fn the_summary_tells_what_was_lost() {
    let catalogue = catalogue();
    let anchor = (RING + SLOTS_OFFSET + 4) as u32;
    let dwt = dwt(0x4770_1a02, &[(0x2000_0100, 0, v8(1)), (anchor, 0, v8(2))]);
    let stream = Stream::default()
        .value(0, 1, 2)
        .stamp(10)
        .value(1, 0x100, 4)
        .stamp(10)
        .value(0, 2, 2)
        .stamp(10)
        .value(0, 3, 2)
        .overflow()
        .stamp(290)
        .value(1, 0x200, 4)
        .stamp(700);
    let elements = events(&catalogue, &[(0, 0x100, 1_000), (4, 0x200, 2_000)]);
    let watched = watched(&catalogue, &ring(), &dwt, &stream.0, &elements);
    assert_eq!(
        summary(&watched),
        "1 samples of 1 watched variables, 2 anchors, 1 gaps dropping 1 samples (1 overflows), 1 undated outside the anchors"
    );
    let refused = super::watched(&catalogue, &ring(), &self::dwt(0x4770_1a02, &[]), &[], &[]);
    assert!(summary(&refused).starts_with("warning: the DWT's samples are not dated: "));

    // An overflow outside the anchors makes no gap, and is still told.
    let outside = Stream::default()
        .value(0, 1, 2)
        .overflow()
        .stamp(10)
        .value(1, 0x100, 4)
        .stamp(10)
        .value(1, 0x200, 4)
        .stamp(999);
    let outside = super::watched(&catalogue, &ring(), &dwt, &outside.0, &elements);
    assert_eq!(
        summary(&outside),
        "0 samples of 1 watched variables, 2 anchors, 1 overflows, 1 undated outside the anchors"
    );
}

#[test]
fn ticks_date_the_samples_between_them() {
    let stream = Stream::default()
        .tick()
        .stamp(1)
        .value(1, 42, 2)
        .stamp(100)
        .tick()
        .stamp(924)
        .value(1, 7, 2)
        .stamp(500)
        .tick()
        .stamp(524);
    assert_eq!(
        tick(&stream.0, &[], &[LEVEL], None, None),
        Ticked {
            period: Some(1_024),
            ticks: 3,
            segments: vec![Segment {
                origin: 0,
                cycles: 2_048,
                samples: vec![(0, 42, 100), (0, 7, 1_524)],
                exceptions: Vec::new(),
            }],
            ..Ticked::default()
        }
    );
}

#[test]
fn ticks_date_the_exception_packets() {
    let stream = Stream::default()
        .tick()
        .stamp(1)
        .exception(16, 1)
        .stamp(40)
        .tick()
        .stamp(984);
    let ticked = tick(&stream.0, &[], &[], None, None);
    assert_eq!(
        ticked.segments[0].exceptions,
        [Exception {
            number: 16,
            function: Function::Entered,
            cycles: 40,
            delayed: None,
            shared: false,
        }]
    );
    // The exit dated by a delayed timestamp: it came after the entry's, at 10.
    let stream = Stream::default()
        .tick()
        .stamp(1)
        .exception(16, 1)
        .stamp(10)
        .exception(16, 2)
        .delayed(30)
        .tick()
        .stamp(984);
    let ticked = tick(&stream.0, &[], &[], None, None);
    let delayed: Vec<Option<i64>> = ticked.segments[0]
        .exceptions
        .iter()
        .map(|packet| packet.delayed)
        .collect();
    assert_eq!(delayed, [None, Some(10)]);
}

#[test]
fn the_period_is_read_from_the_ticks() {
    for (spacing, period) in [
        (3_072, Some(3_072)),
        (320, Some(320)),
        (16_384, Some(16_384)),
        (1_000, None),
    ] {
        let ticked = tick(&Stream::default().ticks(&[spacing; 3]).0, &[], &[], None, None);
        assert_eq!(ticked.period, period, "ticks {spacing} cycles apart");
        assert_eq!(ticked.refused.is_some(), period.is_none());
    }
    let ticked = tick(&Stream::default().ticks(&[]).0, &[], &[], None, None);
    assert!(
        ticked
            .refused
            .unwrap()
            .starts_with("the stream holds fewer than two ticks")
    );
}

#[test]
fn the_period_is_the_spacing_most_seen() {
    // A spacing of 2048 between neighbours is a tick lost, not the period.
    let ticked = tick(
        &Stream::default().ticks(&[2_048, 1_024, 1_024, 1_024, 2_048]).0,
        &[],
        &[],
        None,
        None,
    );
    assert_eq!(ticked.period, Some(1_024));
    assert_eq!(ticked.gaps, 2);
}

#[test]
fn a_stretch_off_its_period_is_a_gap() {
    let tolerance = TOLERANCE as u32;
    for (spacing, gaps) in [
        (1_024 + tolerance, 0),
        (1_024 - tolerance, 0),
        (1_024 + tolerance + 1, 1),
        (1_024 - tolerance - 1, 1),
    ] {
        let stream = Stream::default().ticks(&[1_024, 1_024, spacing, 1_024, 1_024]);
        let ticked = tick(&stream.0, &[], &[], None, None);
        assert_eq!(ticked.gaps, gaps, "a stretch of {spacing} cycles");
        assert_eq!(ticked.segments.len(), 1 + gaps);
    }
}

#[test]
fn a_tick_missing_is_a_gap() {
    let ticked = tick(&Stream::default().ticks(&[1_024, 2_048, 1_024]).0, &[], &[], None, None);
    assert_eq!(ticked.gaps, 1);
    assert_eq!(
        ticked.segments.iter().map(|segment| segment.cycles).collect::<Vec<_>>(),
        [1_024, 1_024]
    );
}

#[test]
fn a_segment_after_a_gap_has_its_own_origin() {
    let stream = Stream::default()
        .ticks(&[1_024, 1_024])
        .value(1, 1, 2)
        .stamp(300)
        .tick()
        .stamp(2_000)
        .value(1, 2, 2)
        .stamp(100)
        .tick()
        .stamp(924)
        .tick()
        .stamp(1_024);
    let ticked = tick(&stream.0, &[], &[LEVEL], None, None);
    assert_eq!(ticked.gaps, 1);
    assert_eq!(ticked.dropped.len(), 1);
    let samples: Vec<_> = ticked.segments.iter().map(|segment| segment.samples.clone()).collect();
    assert_eq!(samples, [vec![], vec![(0, 2, 100)]]);
}

#[test]
fn a_broken_stretch_is_a_gap() {
    for broken in [Stream::overflow, Stream::malformed] {
        let stream = broken(Stream::default().ticks(&[1_024, 1_024]))
            .exception(16, 1)
            .stamp(100)
            .tick()
            .stamp(924)
            .tick()
            .stamp(1_024);
        let ticked = tick(&stream.0, &[], &[], None, None);
        assert_eq!(ticked.gaps, 1);
        assert_eq!(ticked.exceptions_dropped, 1);
    }
}

#[test]
fn a_tick_delayed_or_shared_dates_nothing() {
    let delayed = Stream::default()
        .ticks(&[1_024])
        .tick()
        .delayed(1_024)
        .value(1, 3, 2)
        .stamp(100)
        .tick()
        .stamp(924)
        .tick()
        .stamp(1_024);
    let shared = Stream::default()
        .ticks(&[1_024])
        .value(1, 9, 2)
        .tick()
        .stamp(1_024)
        .value(1, 3, 2)
        .stamp(100)
        .tick()
        .stamp(924)
        .tick()
        .stamp(1_024);
    for stream in [delayed, shared] {
        let ticked = tick(&stream.0, &[], &[LEVEL], None, None);
        assert_eq!((ticked.ticks, ticked.set_aside, ticked.gaps), (4, 1, 0));
        // The stretch runs from the tick before to the one after.
        assert_eq!(ticked.segments.len(), 1);
        assert_eq!(ticked.segments[0].cycles, 4_096);
        assert_eq!(ticked.segments[0].samples.last(), Some(&(0, 3, 2_148)));
    }
}

#[test]
fn samples_outside_the_ticks_are_undated() {
    let stream = Stream::default()
        .value(1, 1, 2)
        .stamp(10)
        .exception(16, 1)
        .stamp(10)
        .ticks(&[1_024])
        .value(1, 2, 2)
        .stamp(10);
    let ticked = tick(&stream.0, &[], &[LEVEL], None, None);
    assert_eq!((ticked.undated, ticked.exceptions_undated), (2, 1));
    assert_eq!(ticked.segments[0].samples, []);
}

#[test]
fn dwt_ctrl_checks_the_period() {
    const SIXTEEN_K: u32 = 1 << 22 | 1 << 9 | 15 << 1;
    assert_eq!(tick_period(SIXTEEN_K), Some(16_384));
    assert_eq!(tick_period(1 << 22 | 4 << 1), Some(320));
    assert_eq!(tick_period(1 << 9 | 15 << 1), None);
    let stream = Stream::default().ticks(&[16_384; 2]);
    assert_eq!(tick(&stream.0, &[], &[], Some(SIXTEEN_K), None).period, Some(16_384));
    for (ctrl, refused) in [
        (
            1 << 22 | 1 << 9,
            "the ticks come every 16384 cycles, DWT_CTRL sets 1024",
        ),
        (
            1 << 9 | 15 << 1,
            "the ticks come every 16384 cycles, DWT_CTRL sets none",
        ),
    ] {
        let ticked = tick(&stream.0, &[], &[], Some(ctrl), None);
        assert_eq!(ticked.refused.as_deref(), Some(refused));
        assert_eq!(ticked.segments, []);
    }
}

#[test]
fn a_counter_packet_without_cyc_is_no_tick() {
    // CPICNT wrapping, between two ticks.
    let stream = Stream::default()
        .ticks(&[1_024])
        .counter(1)
        .stamp(500)
        .tick()
        .stamp(524);
    let ticked = tick(&stream.0, &[], &[], None, None);
    assert_eq!((ticked.ticks, ticked.gaps), (3, 0));
    assert_eq!(ticked.segments[0].cycles, 2_048);
}

/// Ticks `spacings` cycles apart, the first one cycle in, each brought by a
/// read of its own at the host time of its cycles, in nanoseconds, plus its
/// `jitter`.
fn read_ticks(spacings: &[u32], jitter: &[i64]) -> (Vec<u8>, Vec<Read>) {
    let mut stream = Stream::default();
    let mut reads = Vec::new();
    let mut cycles = 1;
    for (n, &spacing) in [1].iter().chain(spacings).enumerate() {
        cycles += i64::from(spacing) - 1;
        stream = stream.tick().stamp(spacing);
        let host_ns = (1_000_000 + cycles + jitter[n]) as u64;
        reads.push(Read {
            end: stream.0.len(),
            host_ns,
        });
        cycles += 1;
    }
    (stream.0, reads)
}

#[test]
fn the_periods_a_gap_lost_are_counted() {
    // 1 ns a cycle; two ticks lost; the reads off by a fifth of a period at most,
    // the second segment's by 150 ns more on average.
    let (bytes, reads) = read_ticks(&[1_024, 1_024, 3_072, 1_024, 1_024], &[100, -200, 100, 150, 150, 150]);
    let ticked = tick(&bytes, &reads, &[], None, None);
    assert!(ticked.counted);
    assert!((ticked.frequency.unwrap() - 1e9).abs() < 1.0);
    assert_eq!(ticked.uncertainty.map(f64::round), Some(200.0));
    let origins: Vec<i64> = ticked.segments.iter().map(|segment| segment.origin).collect();
    assert_eq!(origins, [0, 5_120]);
}

/// DWT_CTRL with a tick every 1 024 cycles and `comparators` comparators.
fn ticking(comparators: &[(u32, u32, u32)]) -> Dwt {
    let mut dwt = dwt(0x4770_1a02, comparators);
    dwt.ctrl |= 1 << 22 | 1 << 9;
    dwt
}

/// The catalogue, with the ring whose slot 0 the anchor watches.
fn with_ring() -> Catalogue {
    Catalogue {
        rings: vec![ring()],
        ..catalogue()
    }
}

#[test]
fn ticks_date_a_capture_of_swo_alone() {
    let catalogue = with_ring();
    let anchor = (RING + SLOTS_OFFSET + 4) as u32;
    let dwt = ticking(&[(anchor, 0, v8(2)), (0x2000_0100, 0, v8(1))]);
    // A tick lost between the second and the third.
    let stream = Stream::default()
        .tick()
        .stamp(1)
        .value(1, 0xfffe, 2)
        .stamp(100)
        .value(0, 0x1234, 4)
        .stamp(10)
        .tick()
        .stamp(914)
        .tick()
        .stamp(2_048)
        .value(1, 7, 2)
        .stamp(10)
        .exception(16, 1)
        .stamp(20)
        .exception(16, 2)
        .delayed(5)
        .tick()
        .stamp(989)
        .tick()
        .stamp(1_024);
    let watched = alone(&catalogue, &dwt, &stream.0, &[], None);
    let level = Curve {
        subject: "app::level".to_owned(),
        field: None,
    };
    let at = |cycles| Edge {
        element: 0,
        cycles,
        lost: false,
    };
    assert_eq!(watched.refused, None);
    assert_eq!(watched.curves, std::slice::from_ref(&level));
    // Without host time, the segment after the gap starts a period after the
    // one before ends.
    assert_eq!(
        watched.samples,
        [
            Sampled {
                curve: level.clone(),
                value: Number::Integer(-2),
                at: at(100),
            },
            Sampled {
                curve: level,
                value: Number::Integer(7),
                at: at(2_058),
            },
        ]
    );
    // In the second segment: the exit, delayed, came after the entry.
    assert_eq!(
        watched.exceptions,
        [
            Exception {
                number: 16,
                function: Function::Entered,
                cycles: 2_078,
                delayed: None,
                shared: false,
            },
            Exception {
                number: 16,
                function: Function::Exited,
                cycles: 2_083,
                delayed: Some(2_078),
                shared: false,
            }
        ]
    );
    assert_eq!(watched.span, Some((0, 4_096)));
    assert_eq!(watched.gaps, [(1_024, 2_048)]);
    assert_eq!(
        watched.ticks,
        Some(Ticks {
            period: 1_024,
            kept: 5,
            segments: 2,
            uncertainty: None,
            frequency: None,
            counted: false,
        })
    );
    assert_eq!(
        summary(&watched),
        "2 samples of 1 watched variables, 5 ticks every 1024 cycles, 1 gaps dropping 0 samples (0 overflows), \
         placed a period apart: no host time; 2 exception packets"
    );
}

#[test]
fn a_capture_of_swo_alone_without_ticks_is_refused() {
    let watched = alone(
        &with_ring(),
        &dwt(0x4770_1a02, &[(0x2000_0100, 0, v8(1))]),
        &Stream::default().ticks(&[1_024; 2]).0,
        &[],
        None,
    );
    assert_eq!(
        watched.refused.as_deref(),
        Some("the ticks come every 1024 cycles, DWT_CTRL sets none")
    );
    assert_eq!((watched.curves, watched.ticks), (vec![], None));
}

#[test]
fn the_refusal_of_a_ring_without_anchor_tells_the_ticks() {
    let catalogue = with_ring();
    let dwt = ticking(&[(0x2000_0100, 0, v8(1))]);
    let ticks = Stream::default().ticks(&[1_024; 2]);
    let refused = watched(&catalogue, &ring(), &dwt, &ticks.0, &[])
        .refused
        .expect("refused");
    assert!(
        refused.ends_with(
            "; the stream holds 3 ticks of the DWT, which date only a capture of SWO alone (kymo record --swo-only)"
        ),
        "{refused}"
    );
    let refused = watched(&catalogue, &ring(), &dwt, &[], &[]).refused.expect("refused");
    assert!(!refused.contains("ticks"), "{refused}");
}

#[test]
fn the_summary_of_swo_alone_tells_what_placed_the_segments() {
    let catalogue = with_ring();
    let dwt = ticking(&[]);
    let clock = Some(1_000_000_000);
    let spacings = [1_024, 1_024, 3_072, 1_024, 1_024];
    let (bytes, reads) = read_ticks(&spacings, &[100, -200, 100, 150, 150, 150]);
    assert_eq!(
        summary(&alone(&catalogue, &dwt, &bytes, &reads, clock)),
        "0 samples of 0 watched variables, 6 ticks every 1024 cycles, 1 gaps dropping 0 samples (0 overflows), \
         the periods they lost counted, the cycle counter at 1000000000 Hz"
    );
    let (bytes, reads) = read_ticks(&spacings, &[0, 400_000, -400_000, 400_000, 0, 0]);
    let line = summary(&alone(&catalogue, &dwt, &bytes, &reads, clock));
    assert!(line.contains(", placed by host time within 0.4 ms, "), "{line}");
}

/// A capture of SWO alone, its stream brought by `reads`, with an event when
/// `event` says so.
fn swo_alone(name: &str, bytes: &[u8], reads: &[Read], event: bool) -> Vec<u8> {
    use crate::capture::{Elf, Header, Record, Writer};
    let path = std::env::temp_dir().join(format!("kymo-swo-{name}-{}.kcap", std::process::id()));
    let header = Header {
        first: 0,
        clock: None,
        channel: None,
        elf: Elf::Reference("/image.elf".to_owned()),
    };
    let mut writer = Writer::create(&path, &header).unwrap();
    writer.write(&Record::Dwt(ticking(&[(0x2000_0100, 0, v8(1))]))).unwrap();
    let mut start = 0;
    for read in reads {
        writer
            .write(&Record::Swo {
                host_ns: read.host_ns,
                bytes: &bytes[start..read.end],
            })
            .unwrap();
        start = read.end;
    }
    if event {
        writer
            .write(&Record::Event {
                index: 0,
                slots: &[0; 16],
            })
            .unwrap();
    }
    writer.write(&Record::End { next: 0 }).unwrap();
    writer.finish().unwrap();
    let capture = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    capture
}

#[test]
fn a_capture_of_swo_alone_reads_back_dated_by_its_ticks() {
    let catalogue = with_ring();
    let (bytes, reads) = read_ticks(&[1_024, 1_024, 3_072, 1_024, 1_024], &[100, -200, 100, 150, 150, 150]);
    let capture = swo_alone("ticks", &bytes, &reads, false);
    let trace = crate::model::Trace::read(&catalogue, &capture, None).unwrap();
    assert_eq!(trace.elements.len(), 0);
    let watched = trace.watched.expect("watched");
    assert_eq!(watched.refused, None);
    assert_eq!(watched.gaps, [(2_048, 5_120)]);
    assert!((trace.frequency.unwrap() - 1e9).abs() < 1.0);
    // The clock given sets the frequency.
    let trace = crate::model::Trace::read(&catalogue, &capture, Some(2_000_000_000)).unwrap();
    assert_eq!(trace.frequency, Some(2e9));

    let capture = swo_alone("event", &bytes, &reads, true);
    let refused = crate::model::Trace::read(&catalogue, &capture, None)
        .err()
        .expect("refused");
    assert_eq!(refused.to_string(), "the capture holds events but names no ring");
}

#[test]
fn the_samples_of_swo_alone_have_their_statistics() {
    let catalogue = with_ring();
    let stream = Stream::default()
        .tick()
        .stamp(1)
        .value(0, 5, 2)
        .stamp(100)
        .tick()
        .stamp(924)
        .tick()
        .stamp(1_024);
    let read = Read {
        end: stream.0.len(),
        host_ns: 0,
    };
    let capture = swo_alone("samples", &stream.0, &[read], false);
    let trace = crate::model::Trace::read(&catalogue, &capture, Some(1_000_000)).unwrap();
    let values = crate::values::sample(&catalogue, &trace);
    let range = crate::stats::Range { from: None, to: None };
    let sampled = crate::stats::sampled(&trace, &values, range);
    assert_eq!(sampled.len(), 1);
    assert_eq!(sampled[0].count, 1);
    let min = &sampled[0].spread.as_ref().expect("a spread").min;
    assert_eq!((min.cycles, min.seconds), (100, Some(1e-4)));
}

#[test]
fn the_exceptions_of_swo_alone_have_their_statistics() {
    let catalogue = with_ring();
    // A tick lost between the second and the third: a gap from 1 024 to 2 048.
    let stream = Stream::default()
        .tick()
        .stamp(1)
        .exception(16, 1)
        .stamp(100)
        .exception(16, 2)
        .stamp(50)
        .exception(16, 1)
        .stamp(300)
        .exception(16, 2)
        .stamp(50)
        .tick()
        .stamp(524)
        .tick()
        .stamp(2_048)
        .exception(16, 1)
        .stamp(100)
        .exception(16, 2)
        .stamp(50)
        .tick()
        .stamp(874)
        .tick()
        .stamp(1_024);
    let read = Read {
        end: stream.0.len(),
        host_ns: 0,
    };
    let capture = swo_alone("exceptions", &stream.0, &[read], false);
    let trace = crate::model::Trace::read(&catalogue, &capture, Some(1_000_000)).unwrap();
    let range = crate::stats::Range { from: None, to: None };
    let report = crate::stats::of_trace(&catalogue, &trace, range, 1).unwrap();
    // The trace spans the ticks, known but in the gap, its one loss.
    assert_eq!(
        (report.from, report.to, report.known, report.losses),
        (0, 4_096, 3_072, 1)
    );
    let group = |metric: &str| {
        report
            .groups
            .iter()
            .find(|group| group.kind == "handler" && group.metric.name == metric)
            .map(|group| (group.count, group.excluded_loss))
    };
    assert_eq!(group("gross"), Some((3, 0)));
    // No event to place an instance by its index: its seconds do.
    let gross = report
        .groups
        .iter()
        .find(|group| group.kind == "handler" && group.metric.name == "gross")
        .and_then(|group| group.distribution.as_ref())
        .expect("a distribution");
    assert_eq!((gross.min.index, gross.min.seconds.is_some()), (None, true));
    // The period across the gap may miss an entry dropped in it.
    assert_eq!(group("period"), Some((1, 1)));
}

#[test]
fn a_gap_past_a_quarter_of_a_period_is_placed_approximately() {
    // Off by 400 ns, between a quarter and a half of the period.
    let (bytes, reads) = read_ticks(&[1_024, 1_024, 3_072, 1_024, 1_024], &[0, 400, -400, 400, 400, 400]);
    let ticked = tick(&bytes, &reads, &[], None, Some(1_000_000_000));
    assert!(!ticked.counted);
    assert_eq!(ticked.frequency, Some(1e9));
    let origins: Vec<i64> = ticked.segments.iter().map(|segment| segment.origin).collect();
    assert_eq!(origins, [0, 5_520]);
}

#[test]
fn a_segment_starts_a_period_after_the_one_before_at_least() {
    // Without reads, and with reads placing it too early.
    let (bytes, _) = read_ticks(&[1_024, 2_048, 1_024], &[0; 4]);
    let ticked = tick(&bytes, &[], &[], None, None);
    assert_eq!((ticked.counted, ticked.uncertainty), (false, None));
    assert_eq!(ticked.segments[1].origin, 2_048);
    let (bytes, reads) = read_ticks(&[1_024, 2_048, 1_024], &[0, 0, -2_000, -2_000]);
    assert_eq!(tick(&bytes, &reads, &[], None, None).segments[1].origin, 2_048);
}
