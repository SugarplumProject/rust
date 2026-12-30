//! The applications that clients register, and which of them is the front one.

mod replies;
mod requests;

use sugarplum_skylight_protocol_base::wire;

pub use crate::_generated::applications::*;
pub use replies::*;
pub use requests::*;

impl UnresponsiveFlags {
    /// The bits that are not understood.
    pub const UNDECODED: Self = Self::from_bits_retain(1 << 0 | 1 << 1 | 1 << 2);
}

wire!(bitflags Field: UnresponsiveFlags);

#[cfg(test)]
mod tests;
