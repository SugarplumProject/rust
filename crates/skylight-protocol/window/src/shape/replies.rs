//! The replies to the requests about the shape of a window.

mod impls;

use sugarplum_models::DesktopRect;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/shape/generated/ShapeBoundsReply.txt"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeBoundsReply {
    /// The window's frame on the desktop.
    pub rect: DesktopRect,
}
