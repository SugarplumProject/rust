//! The surface requests.

mod impls;

use euclid::Rect;
use sugarplum_models::{SurfaceId, WindowId, WindowLocal};
use sugarplum_skylight_protocol_base::formats::region::Region;

use super::SurfaceContent;
use crate::_generated::doc;

pub use crate::_generated::requests::*;

#[doc = doc!(BindSurface)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindSurface {
    /// The window.
    pub window: WindowId,
    /// The surface.
    pub surface: SurfaceId,
    /// What it shows. Its kind is before the flags on the wire, and its id after them.
    pub content: SurfaceContent,
    /// Not understood.
    pub unknown_44: u32,
}

#[doc = doc!(ShapeSurfaceInline)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapeSurfaceInline {
    /// The window.
    pub window: WindowId,
    /// The surface.
    pub surface: SurfaceId,
    /// Its bounds. The width and height are signed on the wire.
    pub bounds: Rect<i32, WindowLocal>,
    /// The part of the bounds that is drawn, or `None` (no bytes) for all of it.
    pub shape: Option<Region<WindowLocal>>,
}
