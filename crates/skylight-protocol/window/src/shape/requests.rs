//! The requests about the shape of a window.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/shape/requests/generated.rs"));
}
mod impls;

use sugarplum_models::{WindowId, WindowLocal};
use sugarplum_skylight_protocol_base::formats::region::Region;

pub use generated::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/shape/generated/ShapeWindow.txt"))]
/// The type leaves out the second shape.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapeWindow {
    /// The window.
    pub window: WindowId,
    /// The shape, in window coordinates.
    pub shape: Region<WindowLocal>,
    /// Not understood.
    pub unknown_72: u32,
    /// Not understood.
    pub unknown_76: u32,
}

#[doc = include_str!(concat!(env!("OUT_DIR"), "/shape/generated/SetWindowCornerMask.txt"))]
/// The type keeps what follows the byte count as sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetWindowCornerMask {
    /// The window.
    pub window: WindowId,
    /// The body after the byte count, as sent.
    pub parameters: Vec<u8>,
    /// The out-of-line mask.
    pub mask: Vec<u8>,
}
