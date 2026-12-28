//! The requests of a window's backing, and the enum that decodes them.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/requests/generated.rs"));
}
mod impls;

use sugarplum_models::{WindowId, WindowLocal};
use sugarplum_skylight_protocol_base::calls;
use sugarplum_skylight_protocol_base::formats::region::Region;

pub use generated::*;

calls! {
    /// A decoded request of a window's backing.
    BackingCall -> BackingReply {
        Synchronize(SynchronizeWindowBackingStore),
        Info(GetWindowBackingInfo),
        Port(GetWindowBackingPort),
        Flush(FlushRegion),
    }
}

/// `FlushRegion` (29281): the client drew into a window's backing.
///
/// - **Request:** 60 bytes, complex: one out-of-line region, the NDR record, the window and the region's byte count,
///   which must be the descriptor's size.
/// - **Reply:** none.
/// - **Samples:** 58, all of 36-byte regions.
#[derive(Clone, Debug, PartialEq)]
pub struct FlushRegion {
    /// The window.
    pub wid: WindowId,
    /// What was drawn, in the window's coordinates; `None` (no bytes) is the whole window. Whether the client has already
    /// scaled it by the window's resolution is not known.
    pub shape: Option<Region<WindowLocal>>,
}
