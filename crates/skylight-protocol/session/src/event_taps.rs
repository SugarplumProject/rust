//! Event taps: how a client asks to see the events of the whole session (`CGEventTapCreate`).

mod replies;
mod requests;

use sugarplum_skylight_protocol_base::wire;

pub use crate::_generated::event_taps::*;
pub use replies::*;
pub use requests::*;

impl EventTapLocation {
    /// Whether [`PlaceTap`] takes it: `cmp r15d, 0x2; jbe` in `__XPlaceTap`.
    #[must_use]
    pub const fn is_known(self) -> bool {
        self.0 <= Self::ANNOTATED_SESSION.0
    }
}

wire!(newtype Field: EventTapId, EventTapLocation, EventTapPriority, EventTapPlacement);

wire!(bitflags Field: EventTapOptions);

#[cfg(test)]
mod tests;
