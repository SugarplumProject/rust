//! The routines every client calls after it has a connection, and the session-wide ones every client calls.
//!
//! Layouts come from the Big Sur recording (`goal27-mig-paired` and `-2`, hex of every message WindowServer
//! received and built; decode them with `harness/macos-probe/mig-samples.py`) and the disassembly of the
//! server stubs in SkyLight 20G1443. Every type says which fields are understood. How that is
//! known is in the book, or here for a message that is written by hand. Most notification numbers, masks and options
//! are carried as typed words and not decoded: what they mean is not known.

#![forbid(unsafe_code)]

mod applications;
mod dock;
mod environment;
mod event_taps;
mod notifications;

use sugarplum_skylight_protocol_base::wire;

pub use applications::*;
pub use dock::*;
pub use environment::*;
pub use event_taps::*;
pub use notifications::*;

/// A word the client sends or the server answers that is carried as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Word(pub u32);

wire!(newtype Field: Word);

#[cfg(test)]
mod tests;
