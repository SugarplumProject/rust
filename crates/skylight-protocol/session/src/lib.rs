//! The routines every client calls after it has a connection, and the session-wide ones every client calls.
//!
//! Layouts come from the Big Sur recording (`goal27-mig-paired` and `-2`, hex of every message WindowServer
//! received and built; decode them with `harness/macos-probe/mig-samples.py`) and the disassembly of the
//! server stubs in SkyLight 20G1443. Every type says which fields are understood. How that is
//! known is in the book, or here for a request that has a type of our own. Most notification numbers, masks and options
//! are carried as typed words and not decoded: what they mean is not known.

#![forbid(unsafe_code)]

mod applications;
mod dock;
mod environment;
mod event_taps;
mod notifications;

/// What the build generates from the definitions of the messages.
#[doc(hidden)]
mod _generated {
    include!(concat!(env!("OUT_DIR"), "/_generated.rs"));
}

pub use applications::*;
pub use dock::*;
pub use environment::*;
pub use event_taps::*;
pub use notifications::*;

#[cfg(test)]
mod tests;
