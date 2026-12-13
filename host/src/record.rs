//! Recording: the events of a running target, drained from its trace ring
//! through the probe as they are written.
//!
//! Each pass reads the write index, settles what the previous pass read
//! against it, then reads the slots written since. The ring's rule
//! (target/include/kymo/ring.hpp) decides what a read holds: an event read
//! with its first slot at index `i` is intact if the write index read after it
//! has not gone past `i` by a full ring. Its following slots are published
//! before its first one, and read after it, so a first slot found published
//! vouches for the rest. An index the ring went past before it could be read
//! is lost; a first slot not yet published is read again by the next pass.
//! An event that reaches the end of the ring goes on at its first position.
//!
//! The target counts the writers the ring lapped (ADR-054). Each pass reads
//! that count with the write index, and matches the writers counted since the
//! last pass against the dangers raised: a danger stands for at most as many
//! writers as it covers slots. A writer left over was lapped where the host
//! raised no danger, so the events recorded may hold its bytes: it is
//! reported suspect, between the write indexes of the two passes.
//!
//! On some parts (the STM32H5 measured) the probe reads the system bus as
//! zeros while the core sleeps in WFI, the ring included. What no live ring
//! can give is dropped, and the pass counted: counters at zero once they have
//! counted, which settle nothing, or a slot's header at zero where a header
//! was read before. A read is kept up to the event before its first such
//! slot, the zeros may have started in its payload; counters at zero also
//! drop the event that holds the last slot of the read before them. The
//! slots dropped are read again by the next pass. Not seen: zeros the core
//! slept and woke on within a read's last slot, between two passes; zeros in
//! slots never written since reset; a ring read as zeros by `start`.

use crate::capture::{self, Record, Writer};
use crate::decode::{self, Decoded, Header};
use crate::events::{Catalogue, Ring};
use crate::model::{Element, Trace};
use crate::symbols::Symbols;
use crate::target::{self, Result, Target};
use crate::time::Timeline;
use std::io::BufRead;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::wire::{self, SLOT_BYTES};

/// How long an unpublished first slot, with an event published after it, may
/// hold the settling back: then its writer is taken for stopped. A writer
/// preempted that long, the ring standing still, loses its event.
pub const STALLED: Duration = Duration::from_millis(500);

/// The most a write index goes past the last pass's between two passes:
/// 2^28 slots, an hour at 100 000 events a second. Further, or behind, the
/// target was reset (reset_to).
const MOST_AHEAD: u32 = 1 << 28;

/// What a recording yields, in index order.
pub enum Item<'a> {
    /// An event, and its slots as read.
    Event(Decoded<'a>, Vec<u8>),
    /// The indexes `from..to`, overwritten before they could be read intact.
    Lost { from: u32, to: u32 },
    /// `writers` writers lapped while the write index went from `from` to
    /// `to`, that no danger accounts for. Placed among the items of the pass
    /// that read the count, not in index order.
    Suspect { from: u32, to: u32, writers: u32 },
}

pub struct Recorder<'a> {
    catalogue: &'a Catalogue,
    ring: &'a Ring,
    address: u32,
    /// The most slots an event of the image takes.
    max_event_slots: u32,
    /// The first index not yet settled.
    next: u32,
    /// The indexes `next..read_end` were read by the last pass.
    read_end: u32,
    /// The ring's slots as last read.
    copy: Vec<u8>,
    /// The loss held back, `from..to`.
    loss: Option<(u32, u32)>,
    /// The indexes the last pass read unpublished, of an older lap: a writer
    /// the ring laps after that may never have finished.
    unpublished: Vec<u32>,
    /// The indexes settled lost while read unpublished: their writers may be
    /// under way, and a danger is raised if the ring laps them.
    skipped: Vec<u32>,
    /// The end of the last loss a pass's window cut, whose slots no pass may
    /// have read: an index read unpublished up to `max_event_slots - 1` after
    /// it may be a following slot of an event whose first slot is in the loss.
    cut: Option<u32>,
    /// The writers that may still write to slots the ring has reserved again.
    dangers: Vec<Danger>,
    /// Writers read unpublished, then read published by a pass the ring
    /// lapped them before it ended: done, but maybe lapped before they
    /// published, and counted after. Each may account for one writer counted
    /// lapped until the write index reaches its value, a lap on.
    late: Vec<u32>,
    raised: u32,
    lifted: u32,
    expired: u32,
    /// The count of writers lapped, and the write index, the last pass read.
    lapped: u32,
    pass_index: u32,
    suspects: u32,
    /// The passes that read the target as zeros, its core asleep.
    zeros: u32,
    /// The most slots a pass reads, the newest: halved when the ring lapped
    /// a read before the next pass's counters settled it, grown by an eighth
    /// when it did not, up to the ring. A probe slower than the writer still
    /// reads a share of the events, where a read of the whole backlog would
    /// be lapped every time.
    window: u32,
    /// Whether the core slept since the last pass settled: a read lapped
    /// then says nothing of the probe's pace.
    slept: bool,
    /// The unpublished first slot holding the settling back, and since when
    /// (stalled); and how long it may, STALLED but in tests.
    stall: Option<(u32, Instant)>,
    stall_after: Duration,
    /// The write indexes before and after a reset of the target (reset_to),
    /// and whether a pass saw one, to be confirmed by the next.
    reset: Option<(u32, u32)>,
    reset_seen: bool,
}

/// The events `start..end`, read unpublished then lapped by the ring: their
/// writers were preempted for a full lap, or may have been, and may still
/// write their slots, now reserved again by newer events. `head` is the first
/// of them not yet seen published; each event seen published is done.
///
/// The host cannot tell a writer still preempted from one that finished and
/// whose first slot a newer event then overwrote: a danger expires once the
/// write index reaches `expires`, a lap after it was raised.
struct Danger {
    start: u32,
    head: u32,
    end: u32,
    expires: u32,
    /// Every writer seen done: their slots may hold others' first slots
    /// overwritten, but nothing is written to them any more.
    done: bool,
    /// The writers counted lapped it may still account for: one per slot
    /// it covers.
    credit: u32,
}

impl Danger {
    /// Whether the slots `from..end` cover a slot of the `count`-slot event at
    /// `index`: slot positions are compared, not indexes.
    fn covers(&self, from: u32, index: u32, count: u32, slots: u32) -> bool {
        let length = self.end.wrapping_sub(from);
        let mask = slots - 1;
        (0..count).any(|slot| length > mask || (index.wrapping_add(slot).wrapping_sub(from) & mask) < length)
    }
}

impl<'a> Recorder<'a> {
    /// Starts at the current write index: events already in the ring are left
    /// out, but their writers not yet done are watched, as they may write on
    /// into the slots of the events recorded.
    pub fn start(target: &mut dyn Target, catalogue: &'a Catalogue, ring: &'a Ring) -> Result<Self> {
        let mut recorder = Self {
            catalogue,
            ring,
            address: u32::try_from(ring.address)?,
            max_event_slots: decode::max_event_slots(catalogue),
            next: 0,
            read_end: 0,
            copy: vec![0; (ring.slots * SLOT_BYTES) as usize],
            loss: None,
            unpublished: Vec::new(),
            skipped: Vec::new(),
            cut: None,
            dangers: Vec::new(),
            late: Vec::new(),
            raised: 0,
            lifted: 0,
            expired: 0,
            lapped: 0,
            pass_index: 0,
            suspects: 0,
            zeros: 0,
            window: ring.slots,
            slept: false,
            stall: None,
            stall_after: STALLED,
            reset: None,
            reset_seen: false,
        };
        let (lapped, write_index) = recorder.counters(target)?;
        recorder.lapped = lapped;
        recorder.pass_index = write_index;
        recorder.read(target, 0, ring.slots)?;
        let after = recorder.counters(target)?.1;
        // The last lap, its writers given up on: a ring not yet filled once has
        // nothing before index 0.
        recorder.read_end = write_index;
        let mut index = ring.last_lap(write_index);
        recorder.unpublished = recorder.unpublished_from(index);
        while index != write_index {
            index = recorder.give_up(index, after)?;
        }
        recorder.next = write_index;
        Ok(recorder)
    }

    /// What a failed test reports of the recorder.
    #[cfg(test)]
    pub fn state(&self) -> String {
        let dangers: Vec<_> = self
            .dangers
            .iter()
            .map(|d| (d.start, d.head, d.end, d.expires, d.done))
            .collect();
        format!(
            "next {} read_end {} unpublished {:?} dangers {dangers:?}",
            self.next, self.read_end, self.unpublished
        )
    }

    /// The dangers raised, lifted, and expired unlifted, and the writers
    /// reported suspect, since recording started.
    #[cfg(test)]
    pub fn dangers(&self) -> (u32, u32, u32, u32) {
        (self.raised, self.lifted, self.expired, self.suspects)
    }

    /// The first index not yet settled: where recording started, before the
    /// first pass; where it stopped, after `finish`.
    pub fn next(&self) -> u32 {
        self.next
    }

    /// The passes that read the target as zeros since recording started.
    pub fn zeros(&self) -> u32 {
        self.zeros
    }

    /// The count of writers lapped and the write index, read in one go.
    fn counters(&self, target: &mut dyn Target) -> Result<(u32, u32)> {
        let mut words = [0u32; 2];
        target.read_words(self.address + self.ring.write_index_offset as u32, &mut words)?;
        Ok((words[1], words[0]))
    }

    /// Whether the target was reset: the write index read, not zero, is
    /// behind the last pass's or past it by more than MOST_AHEAD, or the
    /// count of writers lapped went back, none of which a ring or a core
    /// asleep gives; seen by two passes in a row. The indexes restart from 0,
    /// and recording ends where it stood: the loss held back is yielded, and
    /// `reset` says from where to where. Not seen: a reset after which the
    /// target wrote past the last pass's index before the next pass, no
    /// writer lapped before it.
    fn reset_to(&mut self, lapped: u32, write_index: u32, items: &mut Vec<Item<'a>>) -> bool {
        if self.reset.is_none() {
            // Behind the last pass, or so far ahead no ring gets there between
            // two passes; or fewer writers lapped than counted. Zero is a core
            // asleep as well (read_as_zeros).
            let moved = write_index.wrapping_sub(self.pass_index) > MOST_AHEAD;
            let uncounted = lapped != 0 && lapped < self.lapped;
            if write_index == 0 || !(moved || uncounted) {
                self.reset_seen = false;
                return false;
            }
            // A second pass confirms it: one read the probe got wrong does
            // not end the recording. The pass that saw it first is dropped,
            // and read again.
            if !std::mem::replace(&mut self.reset_seen, true) {
                return true;
            }
            self.reset = Some((self.pass_index, write_index));
            // What was written before the reset and not yet settled can no
            // longer be: no write index read after it says the ring had not
            // gone past it.
            if self.pass_index != self.next {
                self.lost(items, self.next, self.pass_index);
                self.next = self.pass_index;
            }
        }
        self.flush(items);
        true
    }

    /// The write indexes before and after the target was reset, once a pass
    /// saw it: recording ends there.
    pub fn reset(&self) -> Option<(u32, u32)> {
        self.reset
    }

    /// Whether counters read `lapped` and `write_index` are zeros where the
    /// ring had counted. If so, the pass is counted, and the event holding
    /// the last slot of the last pass's read is read again: the core may have
    /// fallen asleep within that slot's payload, after its header was read.
    fn read_as_zeros(&mut self, lapped: u32, write_index: u32) -> bool {
        let zeros = (write_index == 0 && self.pass_index != 0) || (lapped == 0 && self.lapped != 0);
        if zeros {
            self.zeros += 1;
            self.slept = true;
            self.read_end = self.retreat(self.read_end);
        }
        zeros
    }

    /// The first index of the event the copy holds at `end - 1`, read from
    /// `self.next` on: where a read that may end in zeros is trusted up to.
    fn retreat(&self, end: u32) -> u32 {
        let mut index = self.next;
        while (end.wrapping_sub(index) as i32) > 0 {
            let count = match self.header(index) {
                Header::Head => self.count(index).unwrap_or(1),
                _ => 1,
            };
            if (end.wrapping_sub(index.wrapping_add(count)) as i32) <= 0 {
                return index;
            }
            index = index.wrapping_add(count);
        }
        end
    }

    /// One pass: settles the last pass's read, then reads what was written
    /// since. Returns the write index it read, or nothing if it read the
    /// counters as zeros.
    pub fn pass(&mut self, target: &mut dyn Target, items: &mut Vec<Item<'a>>) -> Result<Option<u32>> {
        let (lapped, write_index) = self.counters(target)?;
        if self.reset_to(lapped, write_index, items) || self.read_as_zeros(lapped, write_index) {
            return Ok(None);
        }
        self.settle(write_index, false, items)?;
        self.account(lapped, write_index, items);
        self.lift(target, write_index)?;
        let slots = self.ring.slots;
        let window = self.window;
        if write_index.wrapping_sub(self.next) > window {
            // Indexes read unpublished and left behind: their writers may be
            // under way, watched like those settled lost. One the ring already
            // lapped, a read since dropped as zeros, is endangered at once.
            let to = write_index.wrapping_sub(window);
            let left = to.wrapping_sub(self.next);
            for index in std::mem::take(&mut self.unpublished) {
                if index.wrapping_sub(self.next) >= left {
                    self.unpublished.push(index);
                } else if write_index.wrapping_sub(index) <= slots {
                    self.skipped.push(index);
                } else {
                    self.raise(index, write_index);
                }
            }
            self.lost(items, self.next, to);
            self.next = to;
            self.cut = Some(to);
        }
        let count = write_index.wrapping_sub(self.next);
        let start = self.next & (slots - 1);
        let mut ranges = vec![(start, (start + count).min(slots))];
        if start + count > slots {
            ranges.push((0, start + count - slots));
        }
        let mut index = self.next;
        let mut end = write_index;
        for (from, to) in ranges {
            let words = self.fetch(target, from, to)?;
            match self.zeroed(index, &words) {
                Some(slot) => {
                    self.store(from, &words[..slot as usize * 4]);
                    self.zeros += 1;
                    self.slept = true;
                    end = self.retreat(index.wrapping_add(slot));
                    break;
                }
                None => self.store(from, &words),
            }
            index = index.wrapping_add(to - from);
        }
        self.read_end = end;
        Ok(Some(write_index))
    }

    /// Settles the last pass's read: call once recording ends. Returns the
    /// write index it read, or nothing if it read the counters as zeros: the
    /// last pass's read is then left unsettled.
    pub fn finish(&mut self, target: &mut dyn Target, items: &mut Vec<Item<'a>>) -> Result<Option<u32>> {
        let (lapped, write_index) = self.counters(target)?;
        if self.reset_to(lapped, write_index, items) || self.read_as_zeros(lapped, write_index) {
            self.flush(items);
            return Ok(None);
        }
        self.settle(write_index, true, items)?;
        self.account(lapped, write_index, items);
        self.flush(items);
        Ok(Some(write_index))
    }

    /// Reads the slots at positions `from..to` into the copy.
    fn read(&mut self, target: &mut dyn Target, from: u32, to: u32) -> Result<()> {
        let words = self.fetch(target, from, to)?;
        self.store(from, &words);
        Ok(())
    }

    /// The words of the slots at positions `from..to`.
    fn fetch(&self, target: &mut dyn Target, from: u32, to: u32) -> Result<Vec<u32>> {
        let mut words = vec![0u32; ((to - from) * SLOT_BYTES / 4) as usize];
        if from != to {
            let address = self.address + self.ring.slots_offset as u32 + from * SLOT_BYTES;
            target.read_words(address, &mut words)?;
        }
        Ok(words)
    }

    /// Puts `words`, the slots from position `from`, in the copy.
    fn store(&mut self, from: u32, words: &[u32]) {
        let bytes = &mut self.copy[(from * SLOT_BYTES) as usize..][..words.len() * 4];
        for (chunk, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *chunk = word.to_le_bytes();
        }
    }

    /// The first of `words`, the slots read for the indexes from `index` on,
    /// whose header no ring can have, the core asleep: zero where the copy
    /// holds a non-zero one. A header carries its index's lap, which starts
    /// at 1, and a first slot its head bit: a written header is zero only on
    /// a following slot of type id 0 once the lap field wraps to 0, and those
    /// indexes are not judged. Counted from `words`' first slot. A run of
    /// zeros that does not reach a header escapes it: a read's last slot is
    /// covered by `retreat` when the next counters read as zeros.
    fn zeroed(&self, index: u32, words: &[u32]) -> Option<u32> {
        (0u32..)
            .zip(words.chunks(4))
            .find(|&(slot, words)| {
                let index = index.wrapping_add(slot);
                words[0] == 0 && self.word(index) != 0 && decode::lap(index, self.ring) != 0
            })
            .map(|(slot, _)| slot)
    }

    /// The header the copy holds at `index`'s position.
    fn word(&self, index: u32) -> u32 {
        let at = ((index & (self.ring.slots - 1)) * SLOT_BYTES) as usize;
        u32::from_le_bytes(self.copy[at..at + 4].try_into().expect("four bytes"))
    }

    /// What the copy says of `index`.
    fn header(&self, index: u32) -> Header {
        decode::header(self.word(index), index, self.ring)
    }

    /// Settles the indexes the last pass read against `write_index`, read
    /// after them. An event is lost if the ring went past it, if its slots do
    /// not hold it whole, or if a writer may still write to them.
    fn settle(&mut self, write_index: u32, last: bool, items: &mut Vec<Item<'a>>) -> Result<()> {
        for index in std::mem::take(&mut self.skipped) {
            if write_index.wrapping_sub(index) > self.ring.slots {
                self.raise(index, write_index);
            } else {
                self.skipped.push(index);
            }
        }
        let mut index = self.next;
        let read = self.read_end != index;
        let mut overtaken = false;
        while (self.read_end.wrapping_sub(index) as i32) > 0 {
            if write_index.wrapping_sub(index) > self.ring.slots {
                overtaken = true;
                let to = self.give_up(index, write_index)?;
                self.lost(items, index, to);
                index = to;
                continue;
            }
            match self.header(index) {
                Header::Unwritten
                    if self
                        .dangers
                        .iter()
                        .any(|danger| danger.covers(danger.start, index, 1, self.ring.slots)) =>
                {
                    // Its first slot may have been overwritten by a writer the
                    // ring lapped; or its own writer is under way, and is
                    // watched until the ring laps it.
                    self.lost(items, index, index.wrapping_add(1));
                    self.skipped.push(index);
                    index = index.wrapping_add(1);
                }
                Header::Unwritten => {
                    let Some(head) = self.stalled(index, last) else {
                        break;
                    };
                    // A writer that does not finish, events published after
                    // it: lost up to the first of those, each slot read
                    // unpublished watched as a writer under way, so that what
                    // follows is not held back behind it.
                    let mut slot = index;
                    while slot != head {
                        if matches!(self.header(slot), Header::Unwritten) {
                            self.skipped.push(slot);
                        }
                        slot = slot.wrapping_add(1);
                    }
                    self.lost(items, index, head);
                    index = head;
                }
                Header::Tail => {
                    // A following slot of an event whose first slot was lost.
                    self.lost(items, index, index.wrapping_add(1));
                    index = index.wrapping_add(1);
                }
                Header::Head => {
                    let count = self.count(index)?;
                    let event = decode::event_at(self.catalogue, self.ring, &self.copy, index)?;
                    let to = index.wrapping_add(count);
                    match event {
                        Some(event) if !self.endangered(index, count) => {
                            let slots = decode::gather(&self.copy, self.ring, index, count);
                            self.flush(items);
                            items.push(Item::Event(event, slots));
                        }
                        _ => self.lost(items, index, to),
                    }
                    index = to;
                }
            }
        }
        self.unpublished = self.unpublished_from(index);
        self.next = index;
        self.read_end = index;
        if overtaken {
            if !self.slept {
                self.window = (self.window / 2).max(self.max_event_slots.min(self.ring.slots));
            }
        } else if read {
            self.window = (self.window + self.window / 8 + 1).min(self.ring.slots);
            self.slept = false;
        }
        Ok(())
    }

    /// The first slot of the event published after the unpublished slot at
    /// `index`, when `index` is given up on: at the last settling, or once it
    /// has held the settling back for `stall_after`. Its writer may be
    /// preempted, and finish; or stopped for good, a fault handler that froze
    /// the trace, whose event comes after it. None while it is waited for.
    fn stalled(&mut self, index: u32, last: bool) -> Option<u32> {
        let mut head = index.wrapping_add(1);
        loop {
            if (self.read_end.wrapping_sub(head) as i32) <= 0 {
                self.stall = None;
                return None;
            }
            if matches!(self.header(head), Header::Head) {
                break;
            }
            head = head.wrapping_add(1);
        }
        let since = match self.stall {
            Some((stalled, since)) if stalled == index => since,
            _ => Instant::now(),
        };
        self.stall = Some((index, since));
        (last || since.elapsed() >= self.stall_after).then_some(head)
    }

    /// The indexes `from..read_end` read unpublished, of an older lap, by this
    /// pass or an earlier one: not yet written, or written by a writer still
    /// under way. A later read may show a newer event there instead.
    fn unpublished_from(&self, from: u32) -> Vec<u32> {
        let mut unpublished: Vec<u32> = self
            .unpublished
            .iter()
            .copied()
            .filter(|&index| (index.wrapping_sub(from) as i32) >= 0)
            .collect();
        let mut index = from;
        while (self.read_end.wrapping_sub(index) as i32) > 0 {
            if matches!(self.header(index), Header::Unwritten) && self.older(index) && !unpublished.contains(&index) {
                unpublished.push(index);
            }
            index = index.wrapping_add(1);
        }
        unpublished
    }

    /// Gives up on `index`, read by the last pass and since lapped by the
    /// ring, and returns the next index to settle. A first slot of an event
    /// read unpublished means its writer had not finished: from there to the
    /// next event read published, writers may still write, and a danger is
    /// raised over those slots. One read unpublished before, then published,
    /// may have published once lapped: it is late.
    fn give_up(&mut self, index: u32, write_index: u32) -> Result<u32> {
        Ok(match self.header(index) {
            Header::Head => {
                if self.unpublished.contains(&index) {
                    self.late.push(write_index.wrapping_add(self.ring.slots));
                }
                index.wrapping_add(self.count(index)?)
            }
            // Read unpublished by the last pass, which the copy holds, or by an earlier one.
            Header::Unwritten if self.older(index) || self.unpublished.contains(&index) => {
                self.raise(index, write_index)
            }
            _ => index.wrapping_add(1),
        })
    }

    /// Raises a danger from `index`, read unpublished and since lapped, to the
    /// next event read published, at most `max_event_slots`; returns its end.
    /// Right after a loss, `index` may be a following slot of an event whose
    /// first slot is in the loss: the danger then starts where that first slot
    /// may be, its writer's slots the loss's events, which `lift` steps over
    /// once read published.
    fn raise(&mut self, index: u32, write_index: u32) -> u32 {
        let mut end = index.wrapping_add(1);
        let last = index.wrapping_add(self.max_event_slots);
        while end != self.read_end && end != last && !matches!(self.header(end), Header::Head) {
            end = end.wrapping_add(1);
        }
        let start = match self.cut {
            Some(cut) if index.wrapping_sub(cut) < self.max_event_slots - 1 => {
                index.wrapping_sub(self.max_event_slots - 1)
            }
            _ => index,
        };
        self.dangers.push(Danger {
            start,
            head: start,
            end,
            expires: write_index.wrapping_add(self.ring.slots),
            done: false,
            credit: end.wrapping_sub(index),
        });
        self.raised += 1;
        end
    }

    /// Whether the copy holds, at `index`'s position, a slot of an older lap:
    /// not yet reserved again when it was read.
    fn older(&self, index: u32) -> bool {
        let behind = decode::lap(index, self.ring).wrapping_sub(wire::lap_of(self.word(index))) & wire::LAP_MASK;
        behind != 0 && behind < 0x4000
    }

    /// The slots of the event whose first slot, published in the copy, is at `index`.
    fn count(&self, index: u32) -> Result<u32> {
        self.slots_of(index, self.word(index))
    }

    /// The slots of the event at `index` whose first slot's header is `word`.
    fn slots_of(&self, index: u32, word: u32) -> Result<u32> {
        let type_id = wire::type_id(word);
        let event = self
            .catalogue
            .events
            .get(&type_id)
            .ok_or_else(|| format!("event {index}: type id {type_id} is not in the image"))?;
        Ok(decode::slots_for(event.size) as u32)
    }

    /// Whether a writer may still write to a slot of the `count`-slot event at `index`.
    fn endangered(&self, index: u32, count: u32) -> bool {
        self.dangers
            .iter()
            .any(|danger| !danger.done && danger.covers(danger.head, index, count, self.ring.slots))
    }

    /// Reads the first slot of each danger's oldest writer: once published,
    /// that writer is done. A danger with all its writers done is lifted.
    /// Called before the slots are read, so a read never meets a writer that
    /// was seen done. A danger expires a lap after it was raised.
    fn lift(&mut self, target: &mut dyn Target, write_index: u32) -> Result<()> {
        let mut dangers = std::mem::take(&mut self.dangers);
        for danger in dangers.iter_mut().filter(|danger| !danger.done) {
            while (danger.end.wrapping_sub(danger.head) as i32) > 0 {
                let position = danger.head & (self.ring.slots - 1);
                let word = target.read_word(self.address + self.ring.slots_offset as u32 + position * SLOT_BYTES)?;
                if !matches!(decode::header(word, danger.head, self.ring), Header::Head) {
                    break;
                }
                danger.head = danger.head.wrapping_add(self.slots_of(danger.head, word)?);
            }
            if (danger.end.wrapping_sub(danger.head) as i32) <= 0 {
                danger.done = true;
                self.lifted += 1;
            }
        }
        dangers.retain(|danger| {
            let live = (write_index.wrapping_sub(danger.expires) as i32) < 0;
            self.expired += u32::from(!live && !danger.done);
            live
        });
        self.dangers = dangers;
        self.late
            .retain(|&expires| (write_index.wrapping_sub(expires) as i32) < 0);
        Ok(())
    }

    /// Matches the writers counted lapped since the last pass against the
    /// dangers, oldest first, raised up to this pass, then the late writers;
    /// reports those left over. A credit goes when it expires: a writer
    /// counted after that was held past it, out of the host's reach.
    fn account(&mut self, lapped: u32, write_index: u32, items: &mut Vec<Item<'a>>) {
        let mut writers = lapped.wrapping_sub(self.lapped);
        for danger in &mut self.dangers {
            let taken = writers.min(danger.credit);
            danger.credit -= taken;
            writers -= taken;
        }
        let taken = writers.min(self.late.len() as u32);
        self.late.drain(..taken as usize);
        writers -= taken;
        if writers > 0 {
            items.push(Item::Suspect {
                from: self.pass_index,
                to: write_index,
                writers,
            });
            self.suspects += writers;
        }
        self.lapped = lapped;
        self.pass_index = write_index;
    }

    /// Records `from..to` as lost. The loss is held back until an event
    /// follows or recording ends: the passes after may extend it.
    fn lost(&mut self, items: &mut Vec<Item<'a>>, from: u32, to: u32) {
        match self.loss {
            Some((start, end)) if end == from => self.loss = Some((start, to)),
            _ => {
                self.flush(items);
                self.loss = Some((from, to));
            }
        }
    }

    /// Hands out the loss held back.
    fn flush(&mut self, items: &mut Vec<Item<'a>>) {
        if let Some((from, to)) = self.loss.take() {
            items.push(Item::Lost { from, to });
        }
    }
}

/// What a pass hands to the writer: its host time, the write index it read,
/// if any, the items it settled and the SWO bytes received.
struct Pass<'a> {
    host_ns: u64,
    write_index: Option<u32>,
    items: Vec<Item<'a>>,
    /// The host time of the SWO read, and its bytes.
    swo: (u64, Vec<u8>),
}

/// The variable the target sets to its SWO baud rate once its DWT is set to
/// watch (target/include/kymo/dwt.hpp); zero before.
const SWO_BAUD: &str = "kymo::dwt::detail::session_state::swo_baud";
/// The same variable in an image built with a Kymo before the session: not
/// read, only warned of.
const EARLIER_SWO_BAUD: &str = "kymo::dwt::swo_baud";
/// DWT_CTRL as the program left it (target/include/kymo/dwt.hpp).
const DWT_CTRL_SET: &str = "kymo::dwt::detail::session_state::ctrl_set";
const DWT_CTRL: u32 = 0xe000_1000;
const DWT_CYCEVTENA: u32 = 1 << 22;
/// CYCEVTENA, CYCTAP, POSTINIT and POSTPRESET: the tick's fields.
const DWT_TICK_FIELDS: u32 = DWT_CYCEVTENA | 1 << 9 | 0xf << 5 | 0xf << 1;
/// The fields that send packets: SYNCTAP, PCSAMPLENA, EXCTRCENA to CYCEVTENA.
const DWT_TRACE_ENABLES: u32 = 3 << 10 | 1 << 12 | 0x7f << 16;
const DWT_COMP0: u32 = 0xe000_1020;
/// The stride from a comparator's registers to the next one's.
const DWT_STRIDE: u32 = 16;
const DWT_DEVARCH: u32 = 0xe000_1fbc;
/// DWT_DEVARCH.ARCHID of an ARMv8-M DWT, which has no DWT_MASKn.
const ARMV8M: u32 = 0x1a02;

/// The DWT's configuration, read without writing anything; its baud rate is
/// `baud`.
pub fn read_dwt(target: &mut dyn Target, baud: u32) -> Result<capture::Dwt> {
    let devarch = target.read_word(DWT_DEVARCH)?;
    let ctrl = target.read_word(DWT_CTRL)?;
    let mut comparators = Vec::new();
    for n in 0..ctrl >> 28 {
        let base = DWT_COMP0 + n * DWT_STRIDE;
        let mask = if devarch & 0xffff == ARMV8M {
            0
        } else {
            target.read_word(base + 4)?
        };
        comparators.push(capture::Comparator {
            comp: target.read_word(base)?,
            mask,
            function: target.read_word(base + 8)?,
        });
    }
    Ok(capture::Dwt {
        devarch,
        ctrl,
        baud,
        comparators,
    })
}

/// The DWT's configuration, with the probe receiving SWO, when the program
/// sends on it: none when its ELF has no `kymo::dwt::detail::session_state::swo_baud`. What
/// keeps SWO from being read is warned of: the recording goes on without it.
fn start_swo(target: &mut dyn Target, catalogue: &Catalogue) -> Option<capture::Dwt> {
    if let Some(warning) = earlier_kymo(&catalogue.symbols) {
        eprintln!("{warning}");
        return None;
    }
    catalogue.symbols.object(SWO_BAUD)?;
    begin_swo(target, catalogue)
        .inspect_err(|error| eprintln!("warning: SWO not read: {error}"))
        .ok()
}

/// The warning for an image that sends on SWO through a Kymo before the
/// session, whose variables this host no longer reads; none otherwise.
fn earlier_kymo(symbols: &Symbols) -> Option<&'static str> {
    (symbols.object(SWO_BAUD).is_none() && symbols.object(EARLIER_SWO_BAUD).is_some())
        .then_some("warning: SWO not read: the image was built with an earlier Kymo (kymo::dwt::swo_baud); rebuild it")
}

/// The DWT's configuration, with the probe receiving SWO at the baud rate
/// the program set.
fn begin_swo(target: &mut dyn Target, catalogue: &Catalogue) -> Result<capture::Dwt> {
    let address = catalogue
        .symbols
        .object(SWO_BAUD)
        .and_then(|address| u32::try_from(address).ok())
        .ok_or("the image has no kymo::dwt::detail::session_state::swo_baud: it does not send on SWO")?;
    let baud = target.read_word(address)?;
    if baud == 0 {
        return Err("the program has not called kymo::dwt::start yet".into());
    }
    if target.connect_rewrites_dwt() {
        restore_dwt_ctrl(target, catalogue)?;
    }
    let dwt = read_dwt(target, baud)?;
    target.start_swo(baud)?;
    Ok(dwt)
}

/// Puts back DWT_CTRL as the program left it, `kymo::dwt::detail::session_state::ctrl_set`, where
/// the probe's connection rewrote it: the only write of a recording. The
/// tick's counter fields first, with the tick off: POSTINIT takes only then.
fn restore_dwt_ctrl(target: &mut dyn Target, catalogue: &Catalogue) -> Result<()> {
    let address = catalogue
        .symbols
        .object(DWT_CTRL_SET)
        .and_then(|address| u32::try_from(address).ok())
        .ok_or(
            "the probe's connection turned the DWT's trace off, and the image has no kymo::dwt::detail::session_state::ctrl_set to restore it",
        )?;
    put_back_dwt_ctrl(target, address)
}

/// Writes DWT_CTRL as the word at `address` holds it, unless it is 0 (before
/// kymo::dwt::start()) or DWT_CTRL already holds it: the program's own three
/// writes, the tick off and its fields cleared, its fields, then the tick on.
/// What does not hold is warned of.
fn put_back_dwt_ctrl(target: &mut dyn Target, address: u32) -> Result<()> {
    let set = target.read_word(address)?;
    if set == 0 || target.read_word(DWT_CTRL)? == set {
        return Ok(());
    }
    for word in [set & !DWT_TICK_FIELDS, set & !DWT_CYCEVTENA, set] {
        target.write_word(DWT_CTRL, word)?;
    }
    let now = target.read_word(DWT_CTRL)?;
    if now & DWT_TRACE_ENABLES != set & DWT_TRACE_ENABLES {
        eprintln!("warning: DWT_CTRL reads {now:#010x} once put back as {set:#010x}: SWO may miss packets");
    }
    Ok(())
}

/// The host time, in nanoseconds since the Unix epoch.
fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos() as u64)
}

/// `kymo record --swo-only`: reads SWO alone, not the ring, until Enter is
/// pressed on the standard input or `duration` has passed, and keeps each
/// read with its host time in the capture file `out`: the DWT's tick dates
/// the stream (ADR-104). The cycle counter runs at `clock` hertz, when given.
pub fn run_swo(
    target: &mut dyn Target,
    catalogue: &Catalogue,
    duration: Option<Duration>,
    out: Option<(PathBuf, capture::Elf)>,
    clock: Option<u64>,
) -> Result<()> {
    let stop = stop_on_enter();
    raise_priority();
    let started = Instant::now();
    let dwt = begin_swo(target, catalogue)?;
    let mut capture = out
        .map(|(out, elf)| {
            let header = capture::Header {
                first: 0,
                clock,
                channel: None,
                elf,
            };
            let mut capture = Writer::create(&out, &header)?;
            capture.write(&Record::Dwt(dwt.clone()))?;
            Ok::<_, Box<dyn std::error::Error>>(capture)
        })
        .transpose()?;
    println!("record SWO at {} baud", dwt.baud);
    let (mut reads, mut received) = (0u64, 0u64);
    loop {
        let done = stop.load(Ordering::Relaxed) || duration.is_some_and(|duration| started.elapsed() >= duration);
        let bytes = target.read_swo()?;
        let host_ns = now_ns();
        if bytes.is_empty() {
            std::thread::sleep(Duration::from_millis(1));
        } else {
            reads += 1;
            received += bytes.len() as u64;
            if let Some(capture) = &mut capture {
                capture.write(&Record::Swo { host_ns, bytes: &bytes })?;
                capture.flush()?;
            }
        }
        if done {
            break;
        }
    }
    if let Some(mut capture) = capture {
        capture.write(&Record::End { next: 0 })?;
        capture.finish()?;
    }
    eprintln!("{received} SWO bytes in {reads} reads{}", target::speed_text(target));
    Ok(())
}

/// A flag set once Enter is pressed on the standard input.
fn stop_on_enter() -> Arc<AtomicBool> {
    let stop = Arc::new(AtomicBool::new(false));
    let set = stop.clone();
    std::thread::spawn(move || {
        let mut line = String::new();
        if std::io::stdin().lock().read_line(&mut line).is_ok_and(|read| read > 0) {
            set.store(true, Ordering::Relaxed);
        }
    });
    stop
}

/// `kymo record` of `ring`: prints the events as they come, until Enter is
/// pressed on the standard input or `duration` has passed, and keeps them in the
/// capture file `out`. Their seconds are at `clock` hertz, or else at the
/// frequency measured so far (time.rs).
///
/// The calling thread only drains the ring; a second thread dates, prints and
/// writes what it drained. The ring holds a few tens of milliseconds of
/// events: printing them, or a stall of the console or the disk, would
/// otherwise delay the next pass past a lap.
///
/// Returns whether recording ended on a reset of the target.
pub fn run(
    target: &mut dyn Target,
    catalogue: &Catalogue,
    ring: &Ring,
    duration: Option<Duration>,
    out: Option<(PathBuf, capture::Elf)>,
    clock: Option<u64>,
    quiet: bool,
) -> Result<bool> {
    let stop = stop_on_enter();
    raise_priority();
    let started = Instant::now();
    let dwt = start_swo(target, catalogue);
    let mut swo = dwt.is_some();
    let mut recorder = Recorder::start(target, catalogue, ring)?;
    let first = recorder.next();
    println!("record {first}");
    let capture = out
        .map(|(out, elf)| {
            let header = capture::Header {
                first,
                clock,
                channel: Some(ring.name.clone()),
                elf,
            };
            let mut capture = Writer::create(&out, &header)?;
            if let Some(dwt) = &dwt {
                capture.write(&Record::Dwt(dwt.clone()))?;
            }
            Ok::<_, Box<dyn std::error::Error>>(capture)
        })
        .transpose()?;
    let (passes, received) = std::sync::mpsc::channel::<Pass>();
    std::thread::scope(|scope| {
        let writer =
            scope.spawn(move || write(catalogue, received, capture, clock, quiet).map_err(|error| error.to_string()));
        let mut count = 0u64;
        let drained = loop {
            let done = stop.load(Ordering::Relaxed) || duration.is_some_and(|duration| started.elapsed() >= duration);
            let host_ns = now_ns();
            let zeros = recorder.zeros();
            let mut items = Vec::new();
            let write_index = match if done {
                recorder.finish(target, &mut items)
            } else {
                recorder.pass(target, &mut items)
            } {
                Ok(write_index) => write_index,
                Err(error) => break Err(error),
            };
            count += 1;
            if zeros == 0 && recorder.zeros() > 0 {
                eprintln!("warning: {}", ASLEEP);
            }
            let reset = recorder.reset();
            if let Some((before, after)) = reset {
                eprintln!(
                    "warning: the target was reset, its write index back from {before} to {after}: \
                     recording ends at index {}",
                    recorder.next()
                );
            }
            let bytes = (
                now_ns(),
                if swo {
                    target.read_swo().unwrap_or_else(|error| {
                        eprintln!("warning: SWO no longer read: {error}");
                        swo = false;
                        Vec::new()
                    })
                } else {
                    Vec::new()
                },
            );
            let pass = Pass {
                host_ns,
                write_index,
                items,
                swo: bytes,
            };
            // A writer gone has failed: its error is the one reported.
            if passes.send(pass).is_err() || done || reset.is_some() {
                break Ok(());
            }
        };
        drop(passes);
        let written = writer.join().expect("the capture writer panicked")?;
        drained?;
        println!("end {}", recorder.next());
        if let Some(mut capture) = written.capture {
            capture.write(&Record::End { next: recorder.next() })?;
            capture.finish()?;
        }
        eprintln!(
            "{} events, {} slots lost, {} passes{}{}{}{}",
            written.events,
            written.lost,
            count,
            asleep(recorder.zeros()),
            suspect(written.suspects),
            target::speed_text(target),
            measured(written.timeline.measured())
        );
        if written.still {
            eprintln!(
                "warning: every event reads the same timestamp: the cycle counter does not run \
                 (kymo::enable_cycle_counter())"
            );
        }
        Ok(recorder.reset().is_some())
    })
}

/// Keeps the drain's pace on Windows, for the calling thread, the drain: the
/// process out of power throttling (power.rs), which stalls the probe's reads
/// by tens of milliseconds even on an idle machine; the process above the
/// programs of normal priority, and the drain above the process's other
/// threads, so that a loaded machine delays the reads less. The drain waits on
/// the probe most of the time. What fails is warned of: the recording goes on,
/// and may lose events.
#[cfg(windows)]
fn raise_priority() {
    use windows_sys::Win32::System::Threading::{
        ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetCurrentThread, SetPriorityClass, SetThreadPriority,
        THREAD_PRIORITY_HIGHEST,
    };
    if let Err(error) = crate::power::unthrottle() {
        eprintln!("warning: could not leave power throttling: {error}");
    }
    // SAFETY: the pseudo handles of the current process and thread are always
    // valid.
    let (class, thread) = unsafe {
        (
            SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS),
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST),
        )
    };
    for (done, what) in [
        (class, "raise the process's priority"),
        (thread, "raise the probe thread's priority"),
    ] {
        if done == 0 {
            eprintln!("warning: could not {what}: {}", std::io::Error::last_os_error());
        }
    }
}

#[cfg(not(windows))]
fn raise_priority() {}

/// What the writer thread leaves: the capture, to be ended, the timeline, and
/// the counts of a recording's summary.
struct Written {
    capture: Option<Writer>,
    timeline: Timeline,
    events: u64,
    lost: u64,
    suspects: u64,
    /// Whether every event read the same timestamp.
    still: bool,
}

/// Dates, writes and prints the passes as they come, until the drain stops:
/// each record in the capture before its line on the standard output, which
/// is buffered and flushed once a pass, or left out when `quiet`. A console
/// slower than the target then delays the lines, not the capture.
fn write(
    catalogue: &Catalogue,
    passes: std::sync::mpsc::Receiver<Pass>,
    mut capture: Option<Writer>,
    clock: Option<u64>,
    quiet: bool,
) -> Result<Written> {
    use std::io::Write as _;
    let mut timeline = Timeline::new(clock);
    let (mut events, mut lost, mut suspects) = (0u64, 0u64, 0u64);
    let mut stamps = Stamps::default();
    let mut out = (!quiet).then(|| std::io::BufWriter::new(std::io::stdout().lock()));
    for pass in passes {
        if let Some(write_index) = pass.write_index {
            timeline.pass(pass.host_ns, write_index);
            if let Some(capture) = &mut capture {
                capture.write(&Record::Pass {
                    host_ns: pass.host_ns,
                    write_index,
                })?;
            }
        }
        for item in &pass.items {
            let cycles = match item {
                Item::Event(event, _) => {
                    events += 1;
                    stamps.see(event.timestamp);
                    Some(timeline.event(event.index, event.timestamp))
                }
                Item::Lost { from, to } => {
                    lost += u64::from(to.wrapping_sub(*from));
                    None
                }
                Item::Suspect { writers, .. } => {
                    suspects += u64::from(*writers);
                    None
                }
            };
            if let Some(capture) = &mut capture {
                capture.write(&item.record())?;
            }
            if let Some(out) = &mut out {
                match (item, cycles) {
                    (Item::Event(event, _), Some(cycles)) => {
                        let seconds = timeline.seconds(cycles, timeline.frequency());
                        writeln!(out, "{}", decode::line(&catalogue.symbols, event, cycles, seconds))?;
                    }
                    (Item::Lost { from, to }, _) => writeln!(out, "lost {from} {to}")?,
                    (Item::Suspect { from, to, writers }, _) => writeln!(out, "suspect {from} {to} {writers}")?,
                    _ => {}
                }
            }
        }
        if let Some(out) = &mut out {
            out.flush()?;
        }
        if let Some(capture) = &mut capture {
            let (host_ns, bytes) = &pass.swo;
            if !bytes.is_empty() {
                capture.write(&Record::Swo {
                    host_ns: *host_ns,
                    bytes,
                })?;
            }
            capture.flush()?;
        }
    }
    Ok(Written {
        capture,
        timeline,
        events,
        lost,
        suspects,
        still: events > 1 && stamps.still(),
    })
}

/// The timestamps of the events recorded: whether they ever moved.
#[derive(Default)]
struct Stamps {
    first: Option<u32>,
    moved: bool,
}

impl Stamps {
    fn see(&mut self, timestamp: u32) {
        self.moved |= *self.first.get_or_insert(timestamp) != timestamp;
    }

    /// Whether two events or more all read the same timestamp: a cycle
    /// counter that does not run.
    fn still(&self) -> bool {
        self.first.is_some() && !self.moved
    }
}

impl Item<'_> {
    /// The record of the capture that keeps this item.
    pub fn record(&self) -> Record<'_> {
        match self {
            Item::Event(event, slots) => Record::Event {
                index: event.index,
                slots,
            },
            Item::Lost { from, to } => Record::Lost { from: *from, to: *to },
            Item::Suspect { from, to, writers } => Record::Suspect {
                from: *from,
                to: *to,
                writers: *writers,
            },
        }
    }
}

/// What a target read as zeros means.
const ASLEEP: &str = "the target read as zeros: its core is likely asleep (WFI), which on some parts hides its memory from the probe; keep its idle awake while tracing";

/// The passes that read the target as zeros, for a recording's summary.
fn asleep(zeros: u32) -> String {
    match zeros {
        0 => String::new(),
        _ => format!(", {zeros} of them partly dropped: {ASLEEP}"),
    }
}

/// The writers reported suspect over a recording, for its summary.
fn suspect(writers: u64) -> String {
    match writers {
        0 => String::new(),
        1 => ", 1 write overrun: events near its suspect line may be wrong".to_string(),
        _ => format!(", {writers} writes overrun: events near the suspect lines may be wrong"),
    }
}

/// The frequency measured over a recording, for its summary.
fn measured(measured: Option<(f64, f64)>) -> String {
    match measured {
        Some((hz, span)) => format!(", cycle counter measured at {hz:.0} Hz over {span:.1} s"),
        None => String::new(),
    }
}

/// The line `kymo decode` prints for an element of a capture.
pub fn line(symbols: &Symbols, element: &Element) -> String {
    match element {
        Element::Event { event, cycles, seconds } => decode::line(symbols, event, *cycles, *seconds),
        Element::Lost { from, to } => format!("lost {from} {to}"),
        Element::Suspect { from, to, writers } => format!("suspect {from} {to} {writers}"),
    }
}

/// The lines `kymo decode` prints for the exceptions the SWO dates: the
/// cycles of its first anchor and its last, `swo <first> <last>`, each gap
/// between two anchors, `gap <from> <to>`, then each exception packet in
/// the order of the stream, `exception <cycles> <number>
/// entered|exited|returned`, followed by ` delayed <cycles>` or
/// ` shared <cycles>` when its timestamp is (`swo::Exception::shared`): the
/// cycles of the timestamp before, after which it came.
pub fn swo_lines(watched: &crate::swo::Watched) -> Vec<String> {
    if watched.exceptions.is_empty() {
        return Vec::new();
    }
    let covered = watched
        .span
        .map(|(first, last)| format!("swo {first} {last}"))
        .into_iter()
        .chain(watched.gaps.iter().map(|(from, to)| format!("gap {from} {to}")));
    let packets = watched.exceptions.iter().map(|packet| {
        let function = match packet.function {
            crate::itm::Function::Entered => "entered",
            crate::itm::Function::Exited => "exited",
            crate::itm::Function::Returned => "returned",
        };
        let kind = if packet.shared { "shared" } else { "delayed" };
        let delayed = packet
            .delayed
            .map_or_else(String::new, |before| format!(" {kind} {before}"));
        format!("exception {} {} {function}{delayed}", packet.cycles, packet.number)
    });
    covered.chain(packets).collect()
}

/// `kymo decode` of a capture: the lines `kymo record` printed while making
/// it, but for the seconds: they are at `clock` hertz, or the capture's, or
/// else at the frequency measured over the whole capture.
pub fn print_capture(catalogue: &Catalogue, bytes: &[u8], clock: Option<u64>) -> Result<()> {
    let trace = Trace::read(catalogue, bytes, clock)?;
    println!("record {}", trace.first);
    for element in &trace.elements {
        println!("{}", line(&catalogue.symbols, element));
    }
    if let Some(watched) = &trace.watched {
        for line in swo_lines(watched) {
            println!("{line}");
        }
    }
    if let Some(next) = trace.end {
        println!("end {next}");
    }
    if let Some(cut) = &trace.cut {
        eprintln!(
            "the capture is cut short at byte {}, after index {}: read up to its last whole record",
            cut.at, cut.next
        );
    }
    let (taken, lost) = trace.slots();
    eprintln!(
        "{} events in {taken} slots, {lost} lost{}{}",
        trace.events(),
        suspect(trace.suspects()),
        measured(trace.measured)
    );
    if let Some(watched) = &trace.watched {
        eprintln!("{}", crate::swo::summary(watched));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
