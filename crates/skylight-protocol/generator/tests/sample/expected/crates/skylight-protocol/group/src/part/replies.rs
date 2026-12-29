// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.

use crate::{GetThing, PlaceThing, WireMode};
use sugarplum_models::{Point, ThingId};
use sugarplum_skylight_protocol_base::{reply};

reply! {
    /// The reply to [`GetThing`](crate::GetThing): `point`, `hue` and `mode`.
    ///
    /// - **Layout:** 52 bytes: a status of 0, then the fields.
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

impl crate::ListThingsReply {
    /// The most items that `things` has on the wire.
    pub const MAX_THINGS: usize = 100;
}
