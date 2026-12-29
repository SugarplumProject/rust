//! Where a window is on the desktop, and what it is placed by and with.

mod replies;
mod requests;

pub use replies::*;
pub use requests::*;

include!(concat!(env!("OUT_DIR"), "/generated/SnapEdges.rs"));

#[cfg(test)]
mod tests;
