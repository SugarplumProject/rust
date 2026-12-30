// `sugarplum-skylight-protocol-generator` writes this from the definitions of the messages, when the crate is built.

use crate::event_stream::{FieldId};

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod shapes;

impl FieldId {
    /// Not understood. *(recorded)*
    ///
    /// Field 3, 15 `i32`, in mouse events. Seen: 0 or 1. Apple calls it `it`.
    pub const UNKNOWN_3: Self = Self(3);
    /// Text. *(inferred)*
    ///
    /// Field 5, a list of `u32`, in key and scroll events.
    pub const TEXT: Self = Self(5);
    /// Bytes. *(binary)* Ours.
    ///
    /// Field 6, bytes, in posted events.
    pub const BLOB: Self = Self(6);
    /// Where. *(run)*
    ///
    /// Field 7, two `f32`, in events of types 1 and 2.
    pub const PLACE: Self = Self(7);
    /// The phase. *(public)* Field 8, one `u64`, in every event.
    ///
    /// - 0: No phase. *(recorded)*
    /// - 1: Began. *(public)*
    ///
    /// Seen: 0.
    pub const PHASE: Self = Self(8);
    /// See [`EventType`](sugarplum_models::event::EventType) and [`ThingId`](sugarplum_models::id::ThingId). *(recorded)*
    ///
    /// Field 9, one [`EventType`](sugarplum_models::event::EventType) (`u32`), in mouse events.
    pub const TYPE: Self = Self(9);
}
