//! The replies to the requests about cursors.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/cursors/replies/generated.rs"));
}
mod impls;

pub use generated::*;

/// The reply to [`GetCursorScale`](super::GetCursorScale): the size of the cursor.
///
/// - **Layout:** 40 bytes: a status of 0 and the scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GetCursorScaleReply {
    /// The size of the cursor, where 1 is normal: 1 in the sample.
    pub scale: f32,
}
