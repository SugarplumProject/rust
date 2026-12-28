//! The questions AppKit asks about the menu bar's status items. An app registers an item with a transaction
//! (`transaction::Operation::RegisterStatusItem`).
//!
//! Layouts are from the disassembly of the server stubs in SkyLight 20G1443 and agree with the Big Sur recording
//! `goal27-mig-status-items`, in which SystemUIServer and ControlCenter restart: the sample counts are from there.

#![forbid(unsafe_code)]

mod generated {
    include!(concat!(env!("OUT_DIR"), "/generated.rs"));
}
mod replies;
mod requests;

pub use generated::*;
pub use replies::*;
pub use requests::*;

#[cfg(test)]
mod tests;
