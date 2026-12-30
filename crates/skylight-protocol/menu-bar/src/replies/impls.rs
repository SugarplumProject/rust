//! How the bounds of the menu bar are made.

use euclid::{Rect, point2, size2};
use sugarplum_models::{Desktop, DesktopRect};

use super::GetRevealedMenuBarBoundsReply;

/// Apple's `CGRectNull`, which is no rectangle.
const NULL_RECT: Rect<f64, Desktop> =
    Rect::new(point2(f64::INFINITY, f64::INFINITY), size2(0.0, 0.0));

/// The bounds of a bar, or `CGRectNull` for none.
impl From<Option<DesktopRect>> for GetRevealedMenuBarBoundsReply {
    fn from(bounds: Option<DesktopRect>) -> Self {
        Self {
            bounds: bounds.map_or(NULL_RECT, DesktopRect::to_f64),
        }
    }
}
