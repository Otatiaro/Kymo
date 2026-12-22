//! The trace ring as the target writes it (target/include/kymo/ring.hpp):
//! the one place the host spells its format out.
//!
//! The ring is two counters, the write index then the writers lapped, and its
//! slots, a power of two. A slot is 16 bytes, a header word then 12 bytes. A
//! header holds the event's type id (16 bits), the head bit of an event's
//! first slot, and the lap of the slot's index (15 bits). An event's first
//! slot holds its timestamp and 8 bytes of payload; each following slot, 12
//! more.

use crate::events::Ring;

/// Where the write index is in a ring, then the count of writers lapped, the
/// word right after it, and the slots.
pub(crate) const WRITE_INDEX_OFFSET: u32 = 0;
pub(crate) const LAPPED_OFFSET: u32 = 4;
pub(crate) const SLOTS_OFFSET: u32 = 8;
/// Bytes in a slot.
pub(crate) const SLOT_BYTES: u32 = 16;
/// Payload bytes in an event's first slot, after its timestamp.
pub(crate) const HEAD_PAYLOAD: u32 = 8;
/// Payload bytes in each following slot.
pub(crate) const TAIL_PAYLOAD: u32 = 12;
/// A header's type id.
pub(crate) const TYPE_MASK: u32 = 0xffff;
/// A header's bit marking an event's first slot.
pub(crate) const HEAD_BIT: u32 = 1 << 16;
/// A header's lap, above the head bit.
pub(crate) const LAP_SHIFT: u32 = 17;
pub(crate) const LAP_MASK: u32 = 0x7fff;

/// The type id a header holds.
pub(crate) fn type_id(header: u32) -> u16 {
    (header & TYPE_MASK) as u16
}

/// The lap a header holds.
pub(crate) fn lap_of(header: u32) -> u32 {
    header >> LAP_SHIFT
}

/// The index `slots` slots after `index`: indexes wrap at 2^32.
pub(crate) fn index_after(index: u32, slots: u64) -> u32 {
    index.wrapping_add((slots & 0xffff_ffff) as u32)
}

impl Ring {
    /// The bytes of the whole ring.
    pub(crate) fn size(&self) -> u64 {
        u64::from(SLOTS_OFFSET) + u64::from(self.slots()) * u64::from(SLOT_BYTES)
    }

    /// The address of the slot at `position`.
    pub(crate) fn slot_address(&self, position: u32) -> u32 {
        self.address() + SLOTS_OFFSET + position * SLOT_BYTES
    }

    /// The address the anchor watches: the timestamp of slot 0, after its header.
    pub(crate) fn anchor_address(&self) -> u32 {
        self.slot_address(0) + 4
    }

    /// The slots of `bytes`, a copy of the whole ring.
    pub(crate) fn slots_of<'a>(&self, bytes: &'a [u8]) -> &'a [u8] {
        &bytes[SLOTS_OFFSET as usize..][..(self.slots() * SLOT_BYTES) as usize]
    }

    /// The first index of the last lap below `write_index`: 0 while the ring
    /// has not been filled once.
    pub(crate) fn last_lap(&self, write_index: u32) -> u32 {
        write_index.wrapping_sub(write_index.min(self.slots()))
    }
}
