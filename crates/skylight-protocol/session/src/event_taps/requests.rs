//! The requests about event taps.

use sugarplum_models::EventMask;
use sugarplum_skylight_protocol_base::fields::WideBool;
use sugarplum_skylight_protocol_base::request;

use super::{
    EventTapId, EventTapIsEnabledReply, EventTapLocation, EventTapOptions, EventTapPlacement,
    EventTapPriority, PlaceTapReply,
};

request! {
    /// `PlaceTap` (29828): add an event tap, which is enabled from the start.
    ///
    /// - **Client:** `CGEventTapCreate`.
    /// - **Request:** session port, complex, 68 bytes: one port descriptor, the port that the events go to, sent `MOVE_SEND`,
    ///   then the NDR record and the fields below.
    /// - **Reply:** [`PlaceTapReply`](super::PlaceTapReply), or a status: 1007 for a location that does not exist, 1002 for a tap
    ///   that is not listen-only by a client that may not have one, and 1007 if no events are left without those of the keys,
    ///   which most clients may not see.
    /// - **Samples:** 12, all listen-only at the head of the session's taps with priority 0. The mask is `0x80000000`,
    ///   `0xffffffff` or `0x1000` (flags changed), which FinderKit sends for a save or open panel.
    #[derive(Copy, Eq)]
    PlaceTap = 29828 -> PlaceTapReply
    ports {
        /// The relay's handle for the port. Like that of any port that comes on the session port, it is only valid until the
        /// request is answered.
        port: MoveSend,
    }
    body {
        /// Where the tap goes.
        location: EventTapLocation,
        /// Its priority: 0 in every sample.
        priority: EventTapPriority,
        /// Where it goes among the taps with its location and priority.
        placement: EventTapPlacement,
        /// What it may do.
        options: EventTapOptions,
        /// The events it asks for: the low word of a `CGEventMask`.
        mask: EventMask,
    }
}

request! {
    /// `ReleaseEventTap` (29830): remove an event tap, and every other one that was placed with the same port.
    ///
    /// - **Request:** session port.
    /// - **Reply:** a status: 1007 for a tap that does not exist.
    /// - **Samples:** 8.
    ///
    /// Big Sur's server removes the tap of any client.
    #[derive(Copy, Eq)]
    ReleaseEventTap = 29830 -> () {
        /// The tap.
        id: EventTapId,
    }
}

request! {
    /// `EnableEventTap` (29831): switch an event tap on or off.
    ///
    /// - **Client:** `CGEventTapEnable`.
    /// - **Request:** session port.
    /// - **Reply:** a status: 1007 for a tap that does not exist.
    /// - **Samples:** 12, of both kinds.
    ///
    /// Big Sur's server switches the tap of any client.
    #[derive(Copy, Eq)]
    EnableEventTap = 29831 -> () {
        /// The tap, or [`EventTapId::ALL`].
        id: EventTapId,
        /// Whether to switch it on.
        enable: WideBool,
    }
}

request! {
    /// `EventTapIsEnabled` (29832): whether an event tap is switched on.
    ///
    /// - **Client:** `CGEventTapIsEnabled`.
    /// - **Request:** session port.
    /// - **Reply:** [`EventTapIsEnabledReply`](super::EventTapIsEnabledReply), or status 1007 for a tap that does not exist.
    /// - **Samples:** none; the layout is from the stub.
    #[derive(Copy, Eq)]
    EventTapIsEnabled = 29832 -> EventTapIsEnabledReply {
        /// The tap.
        id: EventTapId,
    }
}
