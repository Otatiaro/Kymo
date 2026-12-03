//! A snapshot: what a trace ring holds at one moment, as a capture. Read
//! through the probe from a target stopped, crashed or frozen
//! (kymo::freeze()), or from a copy of the ring dumped from one, it is what
//! `kymo record` would have recorded of the last lap: `decode --meaning`,
//! `stats`, `check` and `mcp` read it as any capture.
//!
//! The events are those `decode` finds in a copy: each one whose first slot
//! holds its index's lap, its slots all below the write index. Read from a
//! target that still runs, the ring may move while the probe reads it: the
//! write index is read before and after, and an event the ring went past
//! meanwhile, or whose writer had not published it, is lost. The indexes of
//! the last lap that no event holds are lost.

use crate::capture::{self, Record, Writer};
use crate::decode::{self, Decoded};
use crate::events::{Catalogue, Ring};
use crate::target::{Result, Target};
use std::path::Path;

const SLOT_BYTES: u64 = 16;

/// The items of a snapshot, in index order: an event and its slots, or the
/// indexes `from..to` no event holds. And where they end.
pub struct Snapshot<'a> {
    pub first: u32,
    pub items: Vec<Item<'a>>,
    pub next: u32,
}

pub enum Item<'a> {
    Event(Decoded<'a>, Vec<u8>),
    Lost { from: u32, to: u32 },
}

/// The snapshot of `bytes`, a copy of `ring`, the ring's write index read
/// again at `after` once the copy was taken (the copy's own for a dump).
pub fn of_copy<'a>(catalogue: &'a Catalogue, ring: &Ring, bytes: &[u8], after: u32) -> Result<Snapshot<'a>> {
    let (write_index, events) = decode::decode(catalogue, ring, bytes)?;
    let slots = &bytes[ring.slots_offset as usize..(ring.slots_offset + u64::from(ring.slots) * SLOT_BYTES) as usize];
    let first = write_index.wrapping_sub(write_index.min(ring.slots));
    let mut items = Vec::new();
    let mut next = first;
    let lost = |items: &mut Vec<Item<'a>>, from: u32, to: u32| {
        if from != to {
            items.push(Item::Lost { from, to });
        }
    };
    for event in events {
        let count = decode::slots_for(event.event.size) as u32;
        // The ring's rule: intact if the write index read after the copy
        // has not gone past the event's first slot by a full ring.
        if after.wrapping_sub(event.index) > ring.slots || (event.index.wrapping_sub(next) as i32) < 0 {
            continue;
        }
        lost(&mut items, next, event.index);
        let held = decode::gather(slots, ring, event.index, count);
        next = event.index.wrapping_add(count);
        items.push(Item::Event(event, held));
    }
    lost(&mut items, next, write_index);
    Ok(Snapshot {
        first,
        items,
        next: write_index,
    })
}

/// The ring `ring` read through the probe: its bytes, and its write index
/// read again after them.
pub fn read(target: &mut dyn Target, ring: &Ring) -> Result<(Vec<u8>, u32)> {
    let address = u32::try_from(ring.address)?;
    let mut words = vec![0u32; (ring.size / 4) as usize];
    target.read_words(address, &mut words)?;
    let mut after = [0u32];
    target.read_words(address + ring.write_index_offset as u32, &mut after)?;
    let bytes = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    Ok((bytes, after[0]))
}

/// Writes `snapshot` of `ring` to the capture `out`, with the ELF `elf`.
pub fn write(snapshot: &Snapshot, ring: &Ring, out: &Path, elf: capture::Elf, clock: Option<u64>) -> Result<()> {
    let header = capture::Header {
        first: snapshot.first,
        clock,
        channel: Some(ring.name.clone()),
        elf,
    };
    let mut capture = Writer::create(out, &header)?;
    for item in &snapshot.items {
        capture.write(&match item {
            Item::Event(event, slots) => Record::Event {
                index: event.index,
                slots,
            },
            Item::Lost { from, to } => Record::Lost { from: *from, to: *to },
        })?;
    }
    capture.write(&Record::End { next: snapshot.next })?;
    capture.finish()
}

#[cfg(test)]
mod tests;
