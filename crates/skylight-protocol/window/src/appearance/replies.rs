//! The replies to the requests about the look of a window.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/appearance/replies/generated.rs"));
}
mod impls;

use sugarplum_models::PixelScale;

pub use generated::*;

/// The reply to [`GetWindowResolution`](super::GetWindowResolution): the window's backing scale.
///
/// - **Layout:** 40 bytes: a status and the scale as an `f32`.
/// - **Samples:** 40, and the scale is 1.0 in all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolutionReply {
    /// Backing pixels per point.
    pub resolution: PixelScale,
}
