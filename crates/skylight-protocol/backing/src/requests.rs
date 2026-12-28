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

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/FlushRegion.txt"))]
#[derive(Clone, Debug, PartialEq)]
pub struct FlushRegion {
    /// The window.
    pub wid: WindowId,
    /// What was drawn, or `None` (no bytes) for the whole window.
    pub shape: Option<Region<WindowLocal>>,
}
