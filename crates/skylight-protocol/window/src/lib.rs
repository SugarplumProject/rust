//! The window routines of Big Sur's WindowServer: creating, shaping and describing windows.
//!
//! Layouts are from the Big Sur recordings (`goal27-mig-paired-2` and `-3`, decoded with
//! `harness/macos-probe/mig-samples.py`) and the disassembly of the server stubs in SkyLight 20G1443. A plain window request
//! is NDR, the window id and some words; its reply is a status and some words. Regions travel out of line in the format of
//! [`sugarplum_skylight_protocol_base::formats::region`]. Every type says which fields are understood. How that is known
//! is in the book, or here for a request that has a type of our own.

#![forbid(unsafe_code)]

mod appearance;
mod events;
mod lifetime;
mod lists;
mod ordering;
mod ownership;
mod placement;
mod properties;
mod shape;

/// What the build generates from the definitions of the messages.
#[doc(hidden)]
mod _generated {
    include!(concat!(env!("OUT_DIR"), "/_generated.rs"));
}

pub use _generated::*;
pub use appearance::*;
pub use events::*;
pub use lifetime::*;
pub use lists::*;
pub use ordering::*;
pub use ownership::*;
pub use placement::*;
pub use properties::*;
pub use shape::*;

#[cfg(test)]
mod tests;
