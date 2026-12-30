//! The replies to the requests about the menu bar.

use euclid::{Rect, point2, size2};
use sugarplum_models::{Desktop, DesktopRect, DisplayUuid};
use sugarplum_skylight_protocol_base::formats::plist::{PropertyList, Value};

pub use crate::_generated::replies::*;

/// The reply plist of [`CopyActiveMenuBarDisplayIdentifier`](crate::CopyActiveMenuBarDisplayIdentifier): a display's
/// UUID as text.
#[must_use]
pub fn display_identifier(display: DisplayUuid) -> PropertyList {
    PropertyList::write(&Value::from(display.to_string()))
}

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
