//! The replies to the requests about event taps.

use sugarplum_models::EventMask;
use sugarplum_skylight_protocol_base::fields::WideBool;
use sugarplum_skylight_protocol_base::reply;

use super::{EventTapId, EventTapIsEnabled, PlaceTap};

reply! {
    /// The reply to [`PlaceTap`](super::PlaceTap): the new tap.
    ///
    /// - **Layout:** 44 bytes: a status of 0, the tap and the events it gets.
    /// - **Samples:** 12, and the events are the ones asked for in all.
    PlaceTapReply for PlaceTap, 44 bytes
    status body {
        /// The tap.
        id: EventTapId,
        /// The events the tap gets: those asked for, without the ones the client may not see.
        mask: EventMask,
    }
}

reply! {
    /// The reply to [`EventTapIsEnabled`](super::EventTapIsEnabled): whether the tap is switched on.
    ///
    /// - **Layout:** 40 bytes: a status of 0 and a flag, of which Apple's server writes the whole word.
    EventTapIsEnabledReply for EventTapIsEnabled, 40 bytes
    status body {
        /// Whether it is.
        enabled: WideBool,
    }
}
