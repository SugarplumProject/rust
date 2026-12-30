// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.

use crate::{GetThing, ListThings, PlaceThing, WireMode};
use sugarplum_models::{Point, Several, ThingId};
use sugarplum_skylight_protocol_base::{reply};

reply! {
    /// The reply to [`GetThing`](crate::GetThing): `point`, `hue` and `mode`.
    ///
    /// - **Layout:** 52 bytes: a status of 0, then the fields.
    #[derive(Copy, Eq)]
    GetThingReply for GetThing, 52 bytes
    status body {
        /// A place.
        ///
        /// - `x`: Across. *(recorded)* At 36, an `i32`.
        /// - `y`: Down. *(inferred)* At 40, an `i32`.
        point: Point,
        /// Probably its color. *(inferred)*
        ///
        /// At 44, a `u32`.
        hue: WireMode,
        /// Not understood: a [mode](https://sugarplumproject.github.io/macos-internals/modes.html). *(recorded)* Ours.
        ///
        /// At 48, a `u32`.
        mode: WireMode,
    }
}

reply! {
    /// The reply to [`PlaceThing`](crate::PlaceThing): `old`, `new` and `thing`.
    ///
    /// - **Layout:** 64 bytes, complex: the ports, then the other fields without a status.
    ///
    /// - `old`: the old one. *(recorded)* At 28, a port descriptor (`COPY_SEND`). Our server always sends
    ///   [`PortHandle::NULL`](sugarplum_models::PortHandle::NULL).
    #[derive(Copy, Eq)]
    PlaceThingReply for PlaceThing, 64 bytes
    fixed ports { NULL: CopySend }
    ports {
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
