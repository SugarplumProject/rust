//! The replies to the requests about the place of a window.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/placement/replies/generated.rs"));
}
mod helpers;
mod impls;

use euclid::Transform2D;
use sugarplum_models::{Desktop, DesktopRect, WindowId, WindowLocal};

use super::SnappingEdges;

pub use generated::*;
pub use helpers::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/placement/generated/WindowTransformReply.txt"))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WindowTransformReply {
    /// The window's main transform, from desktop points to the window's; the options are 0. The one of a window at rest is
    /// the translation by minus the window's origin.
    Main(Transform2D<f32, Desktop, WindowLocal>),
    /// The transform stored for a placement: options 0 and the identity if there is none.
    Stored {
        /// Not understood: the options the transform was set with, as sent.
        options: u32,
        /// From a point of the picture to the point of the window that is shown there, as it was sent.
        transform: Transform2D<f32, WindowLocal, WindowLocal>,
    },
}

#[doc = include_str!(concat!(env!("OUT_DIR"), "/placement/generated/MovementGroupReply.txt"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovementGroupReply {
    /// The windows, in the order they were attached.
    pub windows: Vec<WindowId>,
}

/// A rectangle a window can snap to, and at which edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnappingRect {
    /// The rectangle: a window's, or the Dock's.
    pub rect: DesktopRect,
    /// Its edges: all four in every sample. The server leaves out those of a partly covered window that something covers.
    pub edges: SnappingEdges,
}

#[doc = include_str!(concat!(env!("OUT_DIR"), "/placement/generated/GetWindowSnappingRects2Reply.txt"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetWindowSnappingRects2Reply {
    /// The rectangles.
    pub rects: Vec<SnappingRect>,
    /// How many rectangles there are, with those the request had no room for.
    pub total_rects: u64,
    /// The displays' frames.
    pub screens: Vec<DesktopRect>,
    /// How many displays there are, with those the request had no room for.
    pub total_screens: u64,
    /// The window's own frame, or `None` if it does not exist: the bits of all four are 1 then, and there is no rectangle.
    pub bounds: Option<DesktopRect>,
}
