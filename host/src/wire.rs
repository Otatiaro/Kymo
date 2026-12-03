//! The trace ring as the target writes it (target/include/kymo/ring.hpp):
//! the one place the host spells its format out.
//!
//! The ring is slots of 16 bytes, each a header word then 12 bytes. A
//! header holds the event's type id (16 bits), the head bit of an event's
//! first slot, and the lap of the slot's index (15 bits). An event's first
//! slot holds its timestamp and 8 bytes of payload; each following slot, 12
//! more.

use crate::events::Ring;

/// Bytes in a slot.
pub const SLOT_BYTES: u32 = 16;
/// Payload bytes in an event's first slot, after its timestamp.
pub const HEAD_PAYLOAD: u64 = 8;
/// Payload bytes in each following slot.
pub const TAIL_PAYLOAD: u64 = 12;
/// A header's type id.
pub const TYPE_MASK: u32 = 0xffff;
/// A header's bit marking an event's first slot.
pub const HEAD_BIT: u32 = 1 << 16;
/// A header's lap, above the head bit.
pub const LAP_SHIFT: u32 = 17;
pub const LAP_MASK: u32 = 0x7fff;

/// The type id a header holds.
pub fn type_id(header: u32) -> u16 {
    (header & TYPE_MASK) as u16
}

/// The lap a header holds.
pub fn lap_of(header: u32) -> u32 {
    header >> LAP_SHIFT
}

impl Ring {
    /// The slots of `bytes`, a copy of the whole ring.
    pub fn slots_of<'a>(&self, bytes: &'a [u8]) -> &'a [u8] {
        let from = self.slots_offset as usize;
        &bytes[from..from + (self.slots * SLOT_BYTES) as usize]
    }

    /// The first index of the last lap below `write_index`: 0 while the ring
    /// has not been filled once.
    pub fn last_lap(&self, write_index: u32) -> u32 {
        write_index.wrapping_sub(write_index.min(self.slots))
    }
}
