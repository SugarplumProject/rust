//! The applications that clients register, and which of them is the front one.

mod replies;
mod requests;

use bitflags::bitflags;
use sugarplum_skylight_protocol_base::wire;

pub use replies::*;
pub use requests::*;

bitflags! {
    #[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/UnresponsiveFlags.txt"))]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct UnresponsiveFlags: u32 {
        /// The bits that are not understood.
        const UNDECODED = 0x1 | 0x2 | 0x4;
    }
}

wire!(bitflags Field: UnresponsiveFlags);

#[cfg(test)]
mod tests;
