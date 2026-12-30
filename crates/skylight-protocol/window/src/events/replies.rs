//! The replies to the requests about the events of a window.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/events/replies/generated.rs"));
}
mod helpers;
mod impls;

use sugarplum_models::{ConnectionId, WindowId, WindowPoint};

pub use generated::*;
pub use helpers::*;

/// A window under a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoundWindow {
    /// The window.
    pub window: WindowId,
    /// The connection that owns it, or 0.
    pub owner: ConnectionId,
    /// The point in the window's coordinates.
    pub point: WindowPoint,
}
