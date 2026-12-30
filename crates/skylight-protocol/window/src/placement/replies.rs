//! The replies to the requests about the place of a window.

use euclid::{Rect, Transform2D};
use sugarplum_models::{Desktop, DesktopRect, WindowLocal};

use super::{GetWindowSnappingRects2, SnapEdges};

pub use crate::_generated::placement::replies::*;

/// A rectangle a window can snap to, and at which edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnappingRect {
    /// The rectangle: a window's, or the Dock's.
    pub rect: DesktopRect,
    /// Its edges: all four in every sample. The server leaves out those of a partly covered window that something covers.
    pub edges: SnapEdges,
}

impl GetWindowTransformReply {
    /// The window's main transform, from desktop points to the window's. The one of a window at rest is the translation by minus
    /// the window's origin. It has no options.
    #[must_use]
    pub fn main(transform: Transform2D<f32, Desktop, WindowLocal>) -> Self {
        Self {
            options: 0,
            // The field has one type for both kinds of transform. A stored one takes points of the window's picture, and this
            // one takes points of the desktop.
            transform: transform.with_source(),
        }
    }

    /// The transform stored for a placement, from a point of the picture to the point of the window that is shown there, and the
    /// options that it was set with. If there is none, these are the identity and 0.
    #[must_use]
    pub const fn stored(
        options: u32,
        transform: Transform2D<f32, WindowLocal, WindowLocal>,
    ) -> Self {
        Self { options, transform }
    }
}

impl GetWindowSnappingRects2Reply {
    /// The frame of a window that does not exist: the bits of all four numbers are 1.
    const NO_FRAME: Rect<f64, Desktop> = {
        let ones = f64::from_bits(u64::MAX);
        Rect::new(euclid::point2(ones, ones), euclid::size2(ones, ones))
    };

    /// The reply to `request`, which holds as many of `rects` and `displays` as the request has room for. `frame` is that of the
    /// window, or `None` if it does not exist.
    #[must_use]
    pub fn new(
        request: &GetWindowSnappingRects2,
        mut rects: Vec<SnappingRect>,
        mut displays: Vec<DesktopRect>,
        frame: Option<DesktopRect>,
    ) -> Self {
        let limit = |max: u64, most: usize| usize::try_from(max).map_or(most, |max| max.min(most));
        let (all_rectangles, all_displays) = (rects.len() as u64, displays.len() as u64);
        rects.truncate(limit(request.max_rectangles, Self::MAX_RECTANGLES));
        displays.truncate(limit(request.max_displays, Self::MAX_DISPLAYS));
        Self {
            rectangles: rects.iter().map(|snap| snap.rect.to_f64()).collect(),
            edges: rects.iter().map(|snap| snap.edges).collect(),
            all_rectangles,
            displays: displays.into_iter().map(DesktopRect::to_f64).collect(),
            all_displays,
            frame: frame.map_or(Self::NO_FRAME, DesktopRect::to_f64),
        }
    }
}
