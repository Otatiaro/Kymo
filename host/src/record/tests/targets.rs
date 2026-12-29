//! The targets the recorder's tests simulate, beside the ring's writer.

use super::{BASE, Simulated, WRITE_INDEX_OFFSET};
use crate::capture::{Capture, Elf, Record};
use crate::events::Catalogue;
use crate::record::{Limit, SWO_BAUD};
use crate::symbols::Symbols;
use crate::target::{Result, Target};
use crate::values::Reading;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// A ring whose memory a script changes when the host reads the write index
/// for the `at`-th time since recording started, before its next read.
pub(super) struct Scripted {
    pub(super) memory: Vec<u32>,
    pub(super) counter_reads: u32,
    pub(super) at: u32,
    pub(super) change: Vec<(usize, u32)>,
}

impl Target for Scripted {
    fn read_words(&mut self, address: u32, words: &mut [u32]) -> Result<()> {
        let at = ((address - BASE) / 4) as usize;
        if at != (WRITE_INDEX_OFFSET / 4) as usize && self.counter_reads == self.at {
            for (word, value) in std::mem::take(&mut self.change) {
                self.memory[word] = value;
            }
        }
        if at == (WRITE_INDEX_OFFSET / 4) as usize {
            self.counter_reads += 1;
        }
        words.copy_from_slice(&self.memory[at..at + words.len()]);
        Ok(())
    }
}

/// Registers read one word at a time; reading any other address fails.
pub(super) struct Registers(pub(super) BTreeMap<u32, u32>);

impl Target for Registers {
    fn read_words(&mut self, address: u32, words: &mut [u32]) -> Result<()> {
        for (n, word) in words.iter_mut().enumerate() {
            let at = address + 4 * n as u32;
            *word = *self.0.get(&at).ok_or_else(|| format!("read at {at:#x}"))?;
        }
        Ok(())
    }
}

/// Registers that keep what is written to them, in order.
pub(super) struct Writable(pub(super) Registers, pub(super) Vec<(u32, u32)>);

impl Target for Writable {
    fn read_words(&mut self, address: u32, words: &mut [u32]) -> Result<()> {
        self.0.read_words(address, words)
    }

    fn write_word(&mut self, address: u32, value: u32) -> Result<()> {
        self.1.push((address, value));
        self.0.0.insert(address, value);
        Ok(())
    }
}

/// A target slow to prepare: its clock, simulated, goes on by PREPARING at
/// each access until the capture file exists, by READING at each one after.
/// It writes a one-slot event before each read of its ring, and a byte of SWO
/// before each read of it.
pub(super) struct Slow {
    ring: Simulated,
    /// The SWO baud rate and the DWT.
    registers: Registers,
    capture: PathBuf,
    clock: Rc<Cell<Duration>>,
    /// When the last access before the capture file existed ended.
    prepared: Duration,
    /// The SWO bytes read.
    pub(super) swo: Vec<u8>,
}

const DURATION: Duration = Duration::from_secs(1);
/// One access of the preparation alone outlasts the duration.
const PREPARING: Duration = Duration::from_secs(2);
const READING: Duration = Duration::from_millis(100);

impl Slow {
    pub(super) fn new(name: &str) -> Self {
        let capture = std::env::temp_dir().join(format!("kymo-duration-{name}-{}.kcap", std::process::id()));
        // One left by a run cut short would pass for the end of the preparation.
        let _ = std::fs::remove_file(&capture);
        let mut ring = Simulated::new(1);
        ring.stop();
        Self {
            ring,
            registers: Registers(BTreeMap::from([
                (0x2001_0000, 2_000_000),
                (0xe000_1fbc, 0x4770_1a02),
                (0xe000_1000, 0),
            ])),
            capture,
            clock: Default::default(),
            prepared: Duration::ZERO,
            swo: Vec::new(),
        }
    }

    /// The image: the ring's, that sends on SWO.
    pub(super) fn catalogue() -> Catalogue {
        Catalogue {
            symbols: Symbols::of_numbers(&[(0x2001_0000, 4, SWO_BAUD, Reading::Unsigned(4))]),
            ..super::catalogue()
        }
    }

    fn access(&mut self) {
        if self.capture.exists() {
            self.clock.update(|now| now + READING);
        } else {
            self.clock.update(|now| now + PREPARING);
            self.prepared = self.clock.get();
        }
    }

    /// Runs `record` on the target, for DURATION on its clock. Asserts that
    /// it lasted that long once prepared, the capture file created before the
    /// clock was first read; returns the capture.
    pub(super) fn record(
        &mut self,
        record: impl FnOnce(&mut Self, Limit<&mut dyn FnMut() -> Instant>, (PathBuf, Elf)),
    ) -> Vec<u8> {
        let (base, clock, capture) = (Instant::now(), self.clock.clone(), self.capture.clone());
        let mut created = None;
        let mut now = || {
            created.get_or_insert_with(|| capture.exists());
            base + clock.get()
        };
        let limit = Limit {
            stop: Default::default(),
            duration: Some(DURATION),
            now: &mut now as &mut dyn FnMut() -> Instant,
        };
        record(self, limit, (self.capture.clone(), Elf::Reference(String::new())));
        let bytes = std::fs::read(&self.capture).unwrap();
        let _ = std::fs::remove_file(&self.capture);
        assert!(self.prepared > DURATION, "prepared in {:?}", self.prepared);
        let recorded = self.clock.get() - self.prepared;
        assert!(recorded >= DURATION, "recorded for {recorded:?} of {DURATION:?}");
        assert_eq!(
            created,
            Some(true),
            "the clock read before the capture file was created"
        );
        bytes
    }
}

impl Target for Slow {
    fn read_words(&mut self, address: u32, words: &mut [u32]) -> Result<()> {
        self.access();
        if self.registers.0.contains_key(&address) {
            return self.registers.read_words(address, words);
        }
        // Whole before the read: no slot is left unpublished, which the
        // recorder would wait for on the real clock.
        self.ring.next_type = Some(0);
        self.ring.emit();
        self.ring.stop();
        self.ring.read_words(address, words)
    }

    fn start_swo(&mut self, _: u32) -> Result<()> {
        self.access();
        Ok(())
    }

    fn read_swo(&mut self) -> Result<Vec<u8>> {
        self.access();
        let byte = self.swo.len() as u8;
        self.swo.push(byte);
        Ok(vec![byte])
    }
}

/// The SWO reads a capture holds.
pub(super) fn swo_reads<'a>(capture: &Capture<'a>) -> Vec<&'a [u8]> {
    capture
        .records
        .iter()
        .filter_map(|record| match record {
            Record::Swo { bytes, .. } => Some(*bytes),
            _ => None,
        })
        .collect()
}
