use super::*;
use crate::events::Event;

const SLOTS: u32 = 16;
const SLOTS_OFFSET: u32 = 16;
const HEAD_BIT: u32 = 1 << 16;
const LAP_SHIFT: u32 = 17;
/// One-slot events of type 1, two-slot events of type 2.
const TYPES: [(u16, u64); 2] = [(1, 4), (2, 16)];

fn catalogue() -> Catalogue {
    Catalogue {
        events: TYPES
            .iter()
            .map(|&(id, size)| {
                (
                    id,
                    Event {
                        id,
                        name: format!("type{id}"),
                        size,
                        fields: Vec::new(),
                        text: None,
                    },
                )
            })
            .collect(),
        rings: vec![Ring {
            name: "trace_ring".into(),
            address: 0x2000_0000,
            slots: SLOTS,
            size: u64::from(SLOTS_OFFSET + SLOTS * 16),
            write_index_offset: 0,
            lapped_offset: 4,
            slots_offset: u64::from(SLOTS_OFFSET),
        }],
        symbols: Default::default(),
        interrupts: Default::default(),
        lines: Default::default(),
        code: Default::default(),
        warnings: Vec::new(),
    }
}

/// A copy of the ring after events of `types` written from index 0, the
/// first slot of those at `unpublished` left unpublished.
fn copy(types: &[u16], unpublished: &[u32]) -> (Vec<u8>, Vec<u32>) {
    let mut words = vec![0u32; ((SLOTS_OFFSET + SLOTS * 16) / 4) as usize];
    let mut index = 0u32;
    let mut starts = Vec::new();
    for &type_id in types {
        let count = if type_id == 1 { 1 } else { 2 };
        let lap = |n: u32| (((index + n) / SLOTS) + 1) & 0x7fff;
        let slot = |n: u32| ((SLOTS_OFFSET + ((index + n) % SLOTS) * 16) / 4) as usize;
        words[slot(0) + 1] = !index;
        for tail in 1..count {
            words[slot(tail)] = u32::from(type_id) | lap(tail) << LAP_SHIFT;
        }
        if !unpublished.contains(&index) {
            words[slot(0)] = u32::from(type_id) | HEAD_BIT | lap(0) << LAP_SHIFT;
        }
        starts.push(index);
        index += count;
    }
    words[0] = index;
    (words.iter().flat_map(|word| word.to_le_bytes()).collect(), starts)
}

/// What a snapshot holds: `e<index>` for an event, `l<from>-<to>` for a loss.
fn items(snapshot: &Snapshot) -> Vec<String> {
    snapshot
        .items
        .iter()
        .map(|item| match item {
            Item::Event(event, _) => format!("e{}", event.index),
            Item::Lost { from, to } => format!("l{from}-{to}"),
            Item::Suspect { writers, .. } => format!("s{writers}"),
        })
        .collect()
}

#[test]
fn holds_the_last_lap_of_a_stopped_ring() {
    let catalogue = catalogue();
    let ring = &catalogue.rings[0];
    // Events at 0, 1, 3, 4, 6, 7, 9, 10, 12, 13, 15, 16 and 18: 20 slots
    // written, the ring holds 4..20.
    let (bytes, starts) = copy(&[1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 2], &[]);
    assert_eq!(starts, [0, 1, 3, 4, 6, 7, 9, 10, 12, 13, 15, 16, 18]);
    let snapshot = of_copy(
        &catalogue,
        ring,
        &bytes,
        After {
            write_index: 20,
            lapped: 0,
        },
    )
    .unwrap();
    assert_eq!((snapshot.first, snapshot.next), (4, 20));
    assert_eq!(
        items(&snapshot),
        ["e4", "e6", "e7", "e9", "e10", "e12", "e13", "e15", "e16", "e18"]
    );
    for item in &snapshot.items {
        if let Item::Event(event, slots) = item {
            assert_eq!(slots.len() as u64, decode::slots_for(event.event.size) * 16);
            assert_eq!(event.timestamp, !event.index);
        }
    }
}

#[test]
fn loses_what_the_ring_went_past_or_had_not_published() {
    let catalogue = catalogue();
    let ring = &catalogue.rings[0];
    // The event at 10 left unpublished, its second slot at 11 with it; and
    // the ring moved on by 3 while the probe read it: 4 and 6 are past.
    let (bytes, _) = copy(&[1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 2], &[10]);
    // Two writers counted lapped meanwhile: suspect.
    let snapshot = of_copy(
        &catalogue,
        ring,
        &bytes,
        After {
            write_index: 23,
            lapped: 2,
        },
    )
    .unwrap();
    assert_eq!(
        items(&snapshot),
        ["l4-7", "e7", "e9", "l10-12", "e12", "e13", "e15", "e16", "e18", "s2"]
    );
}

#[test]
fn a_ring_not_filled_once_starts_at_zero() {
    let catalogue = catalogue();
    let ring = &catalogue.rings[0];
    let (bytes, _) = copy(&[2, 1, 1], &[]);
    let snapshot = of_copy(
        &catalogue,
        ring,
        &bytes,
        After {
            write_index: 4,
            lapped: 0,
        },
    )
    .unwrap();
    assert_eq!((snapshot.first, snapshot.next), (0, 4));
    assert_eq!(items(&snapshot), ["e0", "e2", "e3"]);
}
