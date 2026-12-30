//! The requests of a window's backing.

mod impls;

use sugarplum_models::{WindowId, WindowLocal};
use sugarplum_skylight_protocol_base::formats::region::Region;

use crate::_generated::doc;

pub use crate::_generated::requests::*;

#[doc = doc!(FlushRegion)]
#[derive(Clone, Debug, PartialEq)]
pub struct FlushRegion {
    /// The window.
    pub window: WindowId,
    /// What was drawn, or `None` (no bytes) for the whole window.
    pub region: Option<Region<WindowLocal>>,
}
