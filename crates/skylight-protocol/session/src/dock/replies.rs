//! The replies to the requests about the Dock.

mod impls;

use euclid::Rect;
use sugarplum_models::{Desktop, DockOrientation, DockReason};

#[doc = include_str!(concat!(env!("OUT_DIR"), "/dock/generated/GetDockRectWithReasonReply.txt"))]
/// The client's `SLSGetDockRectWithOrientation` returns the reason and the orientation in the same order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GetDockRectWithReasonReply {
    /// The Dock's bounds in points.
    pub rect: Rect<f32, Desktop>,
    /// Why it has them.
    pub reason: DockReason,
    /// Which edge it is on.
    pub orientation: DockOrientation,
}
