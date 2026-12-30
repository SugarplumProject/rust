//! The replies to the requests about the place of a window.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/placement/replies/generated.rs"));
}
mod impls;

use sugarplum_models::DesktopRect;

use super::SnapEdges;

pub use generated::*;

/// A rectangle a window can snap to, and at which edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnappingRect {
    /// The rectangle: a window's, or the Dock's.
    pub rect: DesktopRect,
    /// Its edges: all four in every sample. The server leaves out those of a partly covered window that something covers.
    pub edges: SnapEdges,
}
