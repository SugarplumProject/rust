//! How the replies about the shape of a window are made.

use euclid::Rect;
use sugarplum_models::DesktopRect;

use super::GetWindowShapeBoundsReply;

impl From<DesktopRect> for GetWindowShapeBoundsReply {
    fn from(DesktopRect { origin, size }: DesktopRect) -> Self {
        let size = euclid::size2(size.width.cast_signed(), size.height.cast_signed());
        Self {
            bounds: Rect::new(origin, size),
        }
    }
}
