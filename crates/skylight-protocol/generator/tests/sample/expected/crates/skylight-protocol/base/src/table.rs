// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.

use crate::routine::{RequestSize, Routine, Subsystem};
use sugarplum_models::{MessageId};

/// Every routine, sorted by message id.
#[rustfmt::skip]
pub static ROUTINES: [Routine; 4] = [
    Routine { subsystem: Subsystem::WindowServer, id: MessageId(1), name: "GetThing", size: RequestSize::Fixed(36), complex: Some(false) },
    Routine { subsystem: Subsystem::WindowServer, id: MessageId(2), name: "SetThings", size: RequestSize::Between(84, 212), complex: Some(true) },
    Routine { subsystem: Subsystem::Rendezvous, id: MessageId(3), name: "HasThing", size: RequestSize::Fixed(24), complex: Some(false) },
    Routine { subsystem: Subsystem::Services, id: MessageId(4), name: "CopyThings", size: RequestSize::Fixed(24), complex: Some(false) },
];
