// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.

use crate::event_stream::{FieldId};
use crate::event_stream::shapes::{Wire};

/// Each field, the type of its values, and how many there are, unless that varies.
pub(crate) const SHAPES: &[(FieldId, Wire, Option<usize>)] = &[
    (FieldId::UNKNOWN_3, Wire::Int, Some(15)),
    (FieldId::TEXT, Wire::Int, None),
    (FieldId::BLOB, Wire::Bytes, None),
    (FieldId::PLACE, Wire::Float, Some(2)),
    (FieldId::PHASE, Wire::Wide, Some(1)),
    (FieldId::TYPE, Wire::Int, Some(1)),
];
