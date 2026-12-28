//! What a connection is told of: its interests, its notification bits and masks, and the broadcasts.

mod replies;
mod requests;

use bitflags::bitflags;
use num_enum::{FromPrimitive, IntoPrimitive};
use sugarplum_skylight_protocol_base::body::Field;
use sugarplum_skylight_protocol_base::layout::Number;
use sugarplum_skylight_protocol_base::wire;

pub use replies::*;
pub use requests::*;

/// A notification or event kind number in an interest list: Big Sur's own numbering, not decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NotifyKind(pub u32);

wire!(newtype Field: NotifyKind);

/// How the list of a [`SetProcessNotifyInterests`] has to go with the kinds that the server keeps. The numbers are Big Sur's,
/// read from `__XSetProcessNotifyInterests`, and the names are ours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, FromPrimitive, IntoPrimitive)]
#[repr(u32)]
pub enum InterestOperation {
    /// The list takes the place of the kept kinds.
    Replace = 0,
    /// The list is kept if none was yet. Otherwise it has to be the kept kinds.
    Confirm = 1,
    /// The list is the kept kinds and one more.
    Add = 2,
    /// The list is the kept kinds without one of them.
    Remove = 3,
    /// Any other number, as sent. Apple's server refuses it.
    #[num_enum(catch_all)]
    Other(u32),
}

impl Field for InterestOperation {
    const NUMBER: Number = Number::U32;
    fn from_word(word: u32) -> Self {
        Self::from(word)
    }
    fn word(self) -> u32 {
        self.into()
    }
}

impl NotifyKind {
    /// Dock's `newo`, once at each launch, by the four bytes it carries. What it says is not understood.
    pub const DOCK_STARTED: Self = Self(1200);
    /// The Dock's rectangle changed: the payload is the body of a
    /// [`SetDockRectWithReason`](crate::SetDockRectWithReason) after the NDR record.
    pub const DOCK_RECT: Self = Self(1201);
    /// A status item is in the menu bar now: the payload is its window number. Only the connection that owns the item gets it.
    pub const STATUS_ITEM_SHOWN: Self = Self(1310);
    /// The menu bar has no more room for a status item, with the same payload. Read from the server's binary.
    pub const STATUS_ITEM_HIDDEN: Self = Self(1311);

    /// The kinds a client may post itself ([`PostBroadcastNotification`]). Only the first three are in the recording.
    pub const BROADCASTS: [Self; 7] = [
        Self::DOCK_STARTED,
        Self::DOCK_RECT,
        Self(1202),
        Self(1204),
        Self(1205),
        Self(1207),
        Self(1208),
    ];
}

bitflags! {
    /// The process notifications a connection asks for with [`SetNotifications`], a bit for each kind
    /// (`connection::event_stream::ProcessNotification::interest`). Clients set bits of other kinds too, and every
    /// connection starts with one, which are kept without a name.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ProcessNotificationMask: u32 {
        /// `ProcessNotification::KEY_FOCUS_DISPLACED`.
        const KEY_FOCUS_DISPLACED = 0x1000;
        /// `ProcessNotification::KEY_FOCUS_TAKEN`.
        const KEY_FOCUS_TAKEN = 0x4000;
        /// `ProcessNotification::KEY_FOCUS_RETURNED`.
        const KEY_FOCUS_RETURNED = 0x8000;
        /// `ProcessNotification::TYPING_FOCUS_CHANGED`.
        const TYPING_FOCUS_CHANGED = 0x20_0000;
    }
}

wire!(bitflags Field: ProcessNotificationMask);

/// A gesture event mask: bits of Big Sur's gesture event types, not decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GestureMask(pub u64);

wire!(newtype u64: GestureMask);

#[cfg(test)]
mod tests;
