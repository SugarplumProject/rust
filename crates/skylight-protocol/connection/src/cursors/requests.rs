//! The requests about cursors.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/cursors/requests/generated.rs"));
}
mod impls;

use euclid::{Point2D, Size2D};
use sugarplum_models::Desktop;
use sugarplum_skylight_protocol_base::body::Text;
use sugarplum_skylight_protocol_base::fields::Seconds;

use super::CursorImage;

pub use generated::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/cursors/generated/RegisterCursorImages.txt"))]
#[derive(Clone, Debug, PartialEq)]
pub struct RegisterCursorImages {
    /// The cursor's name.
    pub name: Text,
    /// Whether the name is for the whole session.
    pub for_session: bool,
    /// Whether the connection takes the cursor at once.
    pub make_current: bool,
    /// Its size in points.
    pub size: Size2D<f32, Desktop>,
    /// The point of it that is at the pointer.
    pub hot_spot: Point2D<f32, Desktop>,
    /// How many frames it has.
    pub frames: u32,
    /// How long each frame is shown.
    pub frame_time: Seconds,
    /// Its drawings, each at another number of pixels to a point.
    pub images: Vec<CursorImage>,
    /// The pixels of all images, four bytes each.
    pub pixels: Vec<u8>,
}
