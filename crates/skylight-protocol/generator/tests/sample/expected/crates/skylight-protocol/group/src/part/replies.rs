// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.

use crate::{CopyThings, CountThings, GetEvents, GetThing, ListThings, PlaceTHING, WireMode};
use sugarplum_models::{Bytes, Outside, Several};
use sugarplum_models::id::{ThingId};
use sugarplum_skylight_protocol_base::{reply};

reply! {
    /// The reply to [`GetThing`](crate::GetThing): `x`, `y`, `hue` and `mode`.
    ///
    /// - **Layout:** 52 bytes: a status of 0, then the fields.
    #[derive(Copy, Eq)]
    GetThingReply for GetThing, 52 bytes
    status body {
        /// Across. *(recorded)*
        ///
        /// At 36, an `i32`.
        x: i32,
        /// Down. *(inferred)*
        ///
        /// At 40, an `i32`.
        y: i32,
        /// Probably its color. *(inferred)*
        ///
        /// At 44, a `u32`.
        hue: WireMode,
        /// Not understood: a [mode](https://sugarplumproject.github.io/macos-internals/reference/find.html#note:mode).
        /// *(recorded)* Ours.
        ///
        /// At 48, a `u32`.
        mode: WireMode,
    }
}

reply! {
    /// The reply to [`CopyThings`](crate::CopyThings): `all`.
    ///
    /// - **Layout:** 56 bytes, complex: the descriptor of its memory, then the other fields without a status.
    #[derive(Eq)]
    CopyThingsReply for CopyThings, 56 bytes
    body {
        /// The things. *(recorded)*
        ///
        /// At 28, the descriptor of memory with an array. `count` at 52, a `u32`: the count. *(recorded)*
        all: Vec<ThingId> as Outside,
    }
}

reply! {
    /// The reply to [`CountThings`](crate::CountThings): `count`.
    ///
    /// - **Layout:** 40 bytes: a status of 0, then the fields.
    #[derive(Copy, Eq)]
    CountThingsReply for CountThings, 40 bytes
    status body {
        /// Finder has 0. *(recorded)*
        ///
        /// At 36, a `u32`.
        count: u32,
    }
}

reply! {
    /// The reply to [`PlaceTHING`](crate::PlaceTHING): `old`, `new` and `thing`.
    ///
    /// - **Layout:** 64 bytes, complex: the ports, then the other fields without a status.
    #[derive(Copy, Eq)]
    PlaceTHINGReply for PlaceTHING, 64 bytes
    ports {
        /// The old one. *(recorded)*
        ///
        /// At 28, a port descriptor (`COPY_SEND`).
        old: CopySend,
        /// The new one. *(recorded)*
        ///
        /// At 40, a port descriptor (`MOVE_SEND`).
        new: MoveSend,
    }
    body {
        /// The thing. *(recorded)*
        ///
        /// At 60, a `u32`.
        thing: ThingId,
    }
}

reply! {
    /// The reply to [`GetEvents`](crate::GetEvents): `events`.
    ///
    /// - **Layout:** 56 bytes, complex: the descriptor of its memory, then the other fields without a status.
    #[derive(Eq)]
    GetEventsReply for GetEvents, 56 bytes
    body {
        /// The events. *(recorded)*
        ///
        /// At 28, the descriptor of memory. `events_size` at 52, a `u32`: the events size. *(recorded)*
        events: Vec<u8> as Bytes,
    }
}

reply! {
    /// The reply to [`ListThings`](crate::ListThings): `items`.
    ///
    /// - **Layout:** 40 to 440 bytes: a status of 0, then the fields.
    #[derive(Eq)]
    ListThingsReply for ListThings, 40 to 440 bytes
    status body {
        /// The things. *(recorded)*
        ///
        /// At 40, an array of `u32`. `count` at 36, a `u32`: the count. *(recorded)*
        items: Vec<ThingId> as Several<100>,
    }
}

impl crate::ListThingsReply {
    /// The most items that `items` has on the wire.
    pub const MAX_ITEMS: usize = 100;
}
