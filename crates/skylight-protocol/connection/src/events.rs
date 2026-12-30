//! The events a connection gets: which ones, how it fetches them, and what decides what they say.

mod replies;
mod requests;

use sugarplum_skylight_protocol_base::wire;

pub use replies::*;
pub use requests::*;

include!(concat!(
    env!("OUT_DIR"),
    "/generated/EventCaptureOptions.rs"
));

impl EventCaptureOptions {
    /// The bits that are not understood.
    pub const UNDECODED: Self = Self::from_bits_retain(1 << 0 | 1 << 1 | 1 << 16);
}

wire!(bitflags Field: EventCaptureOptions);

#[cfg(test)]
mod tests;
