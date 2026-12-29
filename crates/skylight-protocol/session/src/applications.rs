//! The applications that clients register, and which of them is the front one.

mod replies;
mod requests;

use sugarplum_skylight_protocol_base::wire;

pub use replies::*;
pub use requests::*;

include!(concat!(env!("OUT_DIR"), "/generated/UnresponsiveFlags.rs"));

impl UnresponsiveFlags {
    /// The bits that are not understood.
    pub const UNDECODED: Self = Self::from_bits_retain(1 << 0 | 1 << 1 | 1 << 2);
}

wire!(bitflags Field: UnresponsiveFlags);

#[cfg(test)]
mod tests;
