//! The requests of a window's backing.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/requests/generated.rs"));
}
mod impls;

use sugarplum_models::{WindowId, WindowLocal};
use sugarplum_skylight_protocol_base::formats::region::Region;

pub use generated::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/FlushRegion.txt"))]
#[derive(Clone, Debug, PartialEq)]
pub struct FlushRegion {
    /// The window.
    pub window: WindowId,
    /// What was drawn, or `None` (no bytes) for the whole window.
    pub region: Option<Region<WindowLocal>>,
}
