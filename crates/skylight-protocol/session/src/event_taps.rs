//! Event taps: how a client asks to see the events of the whole session (`CGEventTapCreate`).

mod replies;
mod requests;

use sugarplum_skylight_protocol_base::{newtype, wire};

pub use replies::*;
pub use requests::*;

include!(concat!(env!("OUT_DIR"), "/generated/EventTapId.rs"));

include!(concat!(env!("OUT_DIR"), "/generated/EventTapLocation.rs"));

impl EventTapLocation {
    /// Whether [`PlaceTap`] takes it: `cmp r15d, 0x2; jbe` in `__XPlaceTap`.
    #[must_use]
    pub const fn is_known(self) -> bool {
        self.0 <= Self::ANNOTATED_SESSION.0
    }
}

include!(concat!(env!("OUT_DIR"), "/generated/EventTapPriority.rs"));

include!(concat!(env!("OUT_DIR"), "/generated/EventTapPlacement.rs"));

wire!(newtype Field: EventTapId, EventTapLocation, EventTapPriority, EventTapPlacement);

include!(concat!(env!("OUT_DIR"), "/generated/EventTapOptions.rs"));

wire!(bitflags Field: EventTapOptions);

#[cfg(test)]
mod tests;
