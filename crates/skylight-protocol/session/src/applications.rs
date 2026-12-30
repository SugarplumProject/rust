//! The applications that clients register, and which of them is the front one.

use std::time::Duration;

use sugarplum_skylight_protocol_base::fields::Seconds;
use sugarplum_skylight_protocol_base::wire;

pub use crate::_generated::applications::{replies::*, requests::*, *};

impl UnresponsiveFlags {
    /// The bits that are not understood.
    pub const UNDECODED: Self = Self::from_bits_retain(1 << 0 | 1 << 1 | 1 << 2);
}

wire!(bitflags Field: UnresponsiveFlags);

impl EventAppUnresponsiveStatusReply {
    /// How an app is doing that has not taken its events for this long, or for no time if it does.
    #[must_use]
    pub fn new(unresponsive_for: Duration, flags: UnresponsiveFlags) -> Self {
        Self {
            unresponsive_for: Seconds::from_secs_f32(unresponsive_for.as_secs_f32()),
            flags,
        }
    }
}

#[cfg(test)]
mod tests;
