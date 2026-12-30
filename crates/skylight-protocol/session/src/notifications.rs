//! What a connection is told of: its interests, its notification bits and masks, and the broadcasts.

use sugarplum_skylight_protocol_base::wire;

pub use crate::_generated::notifications::{replies::*, requests::*, *};

wire!(newtype Field: NotificationKind);

wire!(newtype Field: InterestOperation);

impl NotificationKind {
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

wire!(bitflags Field: ProcessNotificationMask);

wire!(bitflags u64: GestureMask);

impl SetNotifications {
    /// The word that our server starts every connection with. Big Sur takes it from
    /// [`CreateApplication`](crate::CreateApplication), where the recordings have 0x10.
    pub const INITIAL: ProcessNotificationMask = ProcessNotificationMask::from_bits_retain(0x10);

    /// The connection's word after this request, as the stub computes it.
    #[must_use]
    pub const fn apply(&self, old: ProcessNotificationMask) -> ProcessNotificationMask {
        let (set, clear) = (self.set.bits(), self.clear.bits());
        ProcessNotificationMask::from_bits_retain(
            (set & 0x24_d01e) | ((!clear | 0xffdb_2fe1) & old.bits()),
        )
    }
}

#[cfg(test)]
mod tests;
