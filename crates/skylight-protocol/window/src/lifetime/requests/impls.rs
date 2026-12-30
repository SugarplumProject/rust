//! How the request for a new window is converted.

use sugarplum_skylight_protocol_base::formats::region::Region;
use sugarplum_skylight_protocol_base::message::MigError;

use super::{CreateWindow, CreateWindowWire};

/// The checks of the stub after those of the message, in its order, with statuses that no codec gives: a backing type of 2, 3 or 5
/// (else status 1001), and a region that is present, not empty and readable (else status 1000).
impl TryFrom<CreateWindowWire> for CreateWindow {
    type Error = MigError;

    fn try_from(wire: CreateWindowWire) -> Result<Self, MigError> {
        let CreateWindowWire {
            backing,
            shape,
            flags,
            tags,
            unknown_72,
        } = wire;
        if !matches!(backing.0, 2 | 3 | 5) {
            return Err(MigError::CgIllegalArgument);
        }
        if shape.is_empty() {
            return Err(MigError::CgFailure);
        }
        Ok(Self {
            backing,
            shape: Region::decode(&shape).map_err(|_| MigError::CgFailure)?,
            flags,
            tags,
            unknown_72,
        })
    }
}

impl From<&CreateWindow> for CreateWindowWire {
    fn from(request: &CreateWindow) -> Self {
        let CreateWindow {
            backing,
            shape,
            flags,
            tags,
            unknown_72,
        } = request;
        Self {
            backing: *backing,
            shape: shape.encode(),
            flags: *flags,
            tags: *tags,
            unknown_72: *unknown_72,
        }
    }
}
