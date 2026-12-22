//! Kymo host library: reads an image's event catalogue from its ELF, drains
//! the trace ring of a running target through a debug probe, keeps captures,
//! and decodes them. The `kymo` command line is built on it.

// Tests cast small values of their own; the build without them checks the rest.
#![cfg_attr(test, allow(clippy::cast_possible_truncation))]

pub mod capture;
pub mod check;
mod code;
pub mod decode;
pub mod durations;
pub mod events;
mod exceptions;
mod fault;
mod format;
mod freertos;
mod interrupts;
mod intervals;
pub mod itm;
mod lines;
pub mod load;
pub mod mcp;
pub mod meaning;
pub mod model;
mod opsy;
pub mod power;
pub mod record;
#[cfg(any(test, feature = "served"))]
pub mod served;
pub mod snapshot;
pub mod stats;
pub mod swo;
mod symbols;
pub mod target;
mod text;
mod time;
pub mod values;
mod wire;
mod words;
mod zephyr;
