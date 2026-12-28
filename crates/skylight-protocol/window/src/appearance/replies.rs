//! The replies to the requests about the look of a window.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/appearance/replies/generated.rs"));
}
mod impls;

use sugarplum_models::PixelScale;

pub use generated::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/appearance/generated/ResolutionReply.txt"))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolutionReply {
    /// Backing pixels per point.
    pub resolution: PixelScale,
}
