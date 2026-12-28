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

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/BindSurface.txt"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindSurface {
    /// The window.
    pub wid: WindowId,
    /// The surface.
    pub surface: SurfaceId,
    /// What it shows. Its kind is before the flags on the wire, and its id after them.
    pub content: SurfaceContent,
    /// Not understood.
    pub flags: u32,
}

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/ShapeSurfaceInline.txt"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapeSurfaceInline {
    /// The window.
    pub wid: WindowId,
    /// The surface.
    pub surface: SurfaceId,
    /// Its bounds. The width and height are signed on the wire.
    pub bounds: Rect<i32, WindowLocal>,
    /// The part of the bounds that is drawn, or `None` (no bytes) for all of it.
    pub shape: Option<Region<WindowLocal>>,
}
