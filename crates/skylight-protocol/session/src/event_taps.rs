//! Event taps: how a client asks to see the events of the whole session (`CGEventTapCreate`).

mod replies;
mod requests;

use bitflags::bitflags;
use sugarplum_skylight_protocol_base::wire;

pub use replies::*;
pub use requests::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/EventTapId.txt"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventTapId(pub u32);

impl EventTapId {
    /// No tap has this number. [`EnableEventTap`] means every tap by it.
    pub const ALL: Self = Self(0);
}

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/EventTapLocation.txt"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventTapLocation(pub u32);

impl EventTapLocation {
    /// Where the events of the devices enter WindowServer.
    pub const HID: Self = Self(0);
    /// Where the events of the devices and of other processes enter the session.
    pub const SESSION: Self = Self(1);
    /// Where the events of the session have been assigned to an app.
    pub const ANNOTATED_SESSION: Self = Self(2);

    /// Whether [`PlaceTap`] takes it: `cmp r15d, 0x2; jbe` in `__XPlaceTap`.
    #[must_use]
    pub const fn is_known(self) -> bool {
        self.0 <= Self::ANNOTATED_SESSION.0
    }
}

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/EventTapPriority.txt"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct EventTapPriority(pub u32);

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/EventTapPlacement.txt"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventTapPlacement(pub u32);

impl EventTapPlacement {
    /// Before them.
    pub const HEAD: Self = Self(0);
    /// After them.
    pub const TAIL: Self = Self(1);
}

wire!(newtype Field: EventTapId, EventTapLocation, EventTapPriority, EventTapPlacement);

bitflags! {
    #[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/EventTapOptions.txt"))]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct EventTapOptions: u32 {
        /// It only sees them. A tap without this bit can change them and hold them back.
        const LISTEN_ONLY = 1;
    }
}

wire!(bitflags Field: EventTapOptions);

#[cfg(test)]
mod tests;
