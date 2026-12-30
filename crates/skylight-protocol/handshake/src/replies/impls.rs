//! The version the server answers by default.

use super::GetCoreGraphicsServerVersionReply;
use crate::ServerVersion;

impl Default for GetCoreGraphicsServerVersionReply {
    fn default() -> Self {
        Self {
            version: ServerVersion(600),
            unknown_52: 0,
            unknown_56: 1,
        }
    }
}
