//! The replies to the requests about the Dock.

mod impls;

use super::DockFrame;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/dock/generated/GetDockRectWithReasonReply.txt"))]
/// The client's `SLSGetDockRectWithOrientation` returns the reason and the orientation in the same order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GetDockRectWithReasonReply {
    /// Where the Dock is, and why.
    pub dock: DockFrame,
}
