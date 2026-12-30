//! The requests of a window's backing.

use sugarplum_models::{WindowId, WindowLocal};
use sugarplum_skylight_protocol_base::formats::region::Region;
use sugarplum_skylight_protocol_base::message::MigError;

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

/// Bytes that are no region flush nothing, so they are refused with status 1000, which a request without a reply port is never
/// sent. No codec gives that status, or tells no bytes from an empty region.
impl TryFrom<FlushRegionWire> for FlushRegion {
    type Error = MigError;

    fn try_from(FlushRegionWire { window, region }: FlushRegionWire) -> Result<Self, MigError> {
        let region = (!region.is_empty())
            .then(|| Region::decode(&region))
            .transpose()
            .map_err(|_| MigError::CgFailure)?;
        Ok(Self { window, region })
    }
}

impl From<&FlushRegion> for FlushRegionWire {
    fn from(FlushRegion { window, region }: &FlushRegion) -> Self {
        Self {
            window: *window,
            region: region.as_ref().map_or_else(Vec::new, Region::encode),
        }
    }
}
