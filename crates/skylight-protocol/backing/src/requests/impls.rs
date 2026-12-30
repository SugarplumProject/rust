//! How the request that is a type of our own is converted.

use sugarplum_skylight_protocol_base::formats::region::Region;
use sugarplum_skylight_protocol_base::message::MigError;

use super::{FlushRegion, FlushRegionWire};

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
