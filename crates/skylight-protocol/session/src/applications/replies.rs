//! The replies to the requests about applications.

mod generated {
    include!(concat!(
        env!("OUT_DIR"),
        "/applications/replies/generated.rs"
    ));
}
mod impls;

use std::time::Duration;

use super::UnresponsiveFlags;

pub use generated::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/applications/generated/EventAppUnresponsiveStatusReply.txt"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventAppUnresponsiveStatusReply {
    /// For how long the app has not taken its events, or 0 if it does.
    pub unresponsive_for: Duration,
    /// How it is doing.
    pub flags: UnresponsiveFlags,
}
