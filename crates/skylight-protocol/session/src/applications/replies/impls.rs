//! How the replies about applications are made.

use std::time::Duration;

use sugarplum_skylight_protocol_base::fields::Seconds;

use super::EventAppUnresponsiveStatusReply;
use crate::UnresponsiveFlags;

impl EventAppUnresponsiveStatusReply {
    /// How an app is doing that has not taken its events for this long, or for no time if it does.
    #[must_use]
    pub fn new(unresponsive_for: Duration, flags: UnresponsiveFlags) -> Self {
        Self {
            unresponsive_for: Seconds::from_secs_f32(unresponsive_for.as_secs_f32()),
            flags,
        }
    }
}
