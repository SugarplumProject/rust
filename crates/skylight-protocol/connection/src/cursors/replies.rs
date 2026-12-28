//! The replies to the requests about cursors.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/cursors/replies/generated.rs"));
}
mod impls;

pub use generated::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/cursors/generated/GetCursorScaleReply.txt"))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GetCursorScaleReply {
    /// The size of the cursor.
    pub scale: f32,
}
