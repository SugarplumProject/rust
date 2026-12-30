//! How the replies about applications are made.

use std::time::Duration;

use super::EventAppUnresponsiveStatusReply;
use crate::UnresponsiveFlags;

impl EventAppUnresponsiveStatusReply {
    /// How an app is doing that has not taken its events for this long, or for no time if it does.
    #[must_use]
    pub const fn new(unresponsive_for: Duration, flags: UnresponsiveFlags) -> Self {
        Self {
            unresponsive_for: unresponsive_for.as_secs_f32(),
            flags,
        }
    }
}
