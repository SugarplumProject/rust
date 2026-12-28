//! The surface requests, and the enum that decodes them.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/requests/generated.rs"));
}
mod helpers;
mod impls;

use euclid::Rect;
use sugarplum_models::{SurfaceId, WindowId, WindowLocal};
use sugarplum_skylight_protocol_base::calls;
use sugarplum_skylight_protocol_base::formats::region::Region;

use super::SurfaceContent;

pub use generated::*;

calls! {
    /// A decoded surface routine.
    SurfaceCall -> SurfaceReply {
        Add(AddSurface),
        Remove(RemoveSurface),
        RemoveAll(RemoveAllSurfaces),
        Bind(BindSurface),
        Order(OrderSurface),
        Shape(ShapeSurfaceInline),
        SetOpacity(SetSurfaceOpacity),
        SetResolution(SetSurfaceResolution),
    }
}

/// `BindSurface` (29293): what a surface shows.
///
/// - **Request:** 52 bytes.
/// - **Reply:** a status: 1000 for a window the connection may not change, 1001 for a surface that the window does not
///   have and for content that does not exist, and 1004 for a window that cannot be shown in another one.
/// - **Samples:** 7 in `goal27-mig-dock`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindSurface {
    /// The window.
    pub wid: WindowId,
    /// The surface.
    pub surface: SurfaceId,
    /// What it shows. Its kind is before the flags on the wire, and its id after them.
    pub content: SurfaceContent,
    /// Not understood: 0 in every sample.
    pub flags: u32,
}

/// `ShapeSurfaceInline` (29300): where a surface is in its window.
///
/// - **Client:** `SLSSetSurfaceBounds` and `SLSSetSurfaceShape`.
/// - **Request:** 60 bytes and the region's.
/// - **Reply:** none.
/// - **Samples:** 7 in `goal27-mig-dock`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapeSurfaceInline {
    /// The window.
    pub wid: WindowId,
    /// The surface.
    pub surface: SurfaceId,
    /// Its bounds. The width and height are signed on the wire.
    pub bounds: Rect<i32, WindowLocal>,
    /// The part of the bounds that is drawn, or `None` (no bytes, as in every sample) for all of it.
    pub shape: Option<Region<WindowLocal>>,
}
