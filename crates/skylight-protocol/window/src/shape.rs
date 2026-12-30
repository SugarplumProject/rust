//! The shape of a window, and the regions of it that have a meaning of their own.

use euclid::Rect;
use sugarplum_models::DesktopRect;

pub use crate::_generated::shape::{replies::*, requests::*};

impl From<DesktopRect> for GetWindowShapeBoundsReply {
    fn from(DesktopRect { origin, size }: DesktopRect) -> Self {
        let size = euclid::size2(size.width.cast_signed(), size.height.cast_signed());
        Self {
            bounds: Rect::new(origin, size),
        }
    }
}
