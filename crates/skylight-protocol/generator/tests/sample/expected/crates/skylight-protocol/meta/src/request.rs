// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.

use crate::group::{CopyThings, CountThings, DrawThing, GetEvents, GetThing, HasThing, ListThings, MoveThing, PlaceThing, SetThings};
use crate::routine::{Routine};
use sugarplum_skylight_protocol_base::{calls};

calls! {
    /// A request that passed the generic checks.
    Call -> CallReply {
        GetThing,
        SetThings,
        HasThing,
        CopyThings,
        CountThings,
        PlaceThing,
        DrawThing,
        MoveThing,
        GetEvents,
        ListThings,
    }
    groups {
    }
    otherwise {
        /// A routine the server has, valid in size and shape, that is not decoded yet.
        Unhandled(&'static Routine),
    }
}
