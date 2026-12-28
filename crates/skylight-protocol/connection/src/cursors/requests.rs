//! The requests about cursors.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/cursors/requests/generated.rs"));
}
mod helpers;
mod impls;

use euclid::{Point2D, Size2D};
use sugarplum_models::Desktop;

use super::CursorImage;

pub use generated::*;

/// `RegisterCursorImages` (29493): give a cursor a name, for [`SetRegisteredCursor`] to use it by.
///
/// - **Client:** `SLSRegisterCursorWithImages`, whose arguments the flags are.
/// - **Request:** complex: the pixels are out of line.
/// - **Reply:** [`RegisterCursorImagesReply`](super::RegisterCursorImagesReply), or status 1001 for an image that is
///   not inside the pixels.
/// - **Samples:** 3, and 1 in `goal27-mig-dock`.
///
/// A cursor that had the name is replaced.
#[derive(Clone, Debug, PartialEq)]
pub struct RegisterCursorImages {
    /// The cursor's name, such as `com.apple.cursor.13`. One without a name is not registered.
    pub name: String,
    /// Whether the name is for every connection and outlives this one: true in every sample. Otherwise it is for this
    /// connection alone.
    pub for_session: bool,
    /// Whether the connection takes the cursor at once: true in every sample.
    pub make_current: bool,
    /// Its size in points.
    pub size: Size2D<f32, Desktop>,
    /// The point of it that is at the pointer.
    pub hot_spot: Point2D<f32, Desktop>,
    /// How many frames it has: 1 in every sample.
    pub frames: u32,
    /// How long each frame is shown, in seconds: 0 in every sample.
    pub frame_duration: f32,
    /// Its drawings: at 1 and 2 pixels to a point in every sample.
    pub images: Vec<CursorImage>,
    /// The pixels of all images, four bytes each.
    pub pixels: Vec<u8>,
}
