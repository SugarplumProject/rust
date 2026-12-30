//! The version that the server answers by default, with the session port.

use sugarplum_models::PortHandle;

use super::GetCoreGraphicsServerVersionReply;
use crate::ServerVersion;

impl Default for GetCoreGraphicsServerVersionReply {
    fn default() -> Self {
        Self {
            session: PortHandle::SESSION,
            version: ServerVersion(600),
            unknown_52: 0,
            unknown_56: 1,
        }
    }
}
