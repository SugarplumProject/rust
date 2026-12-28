//! The handshake requests.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/requests/generated.rs"));
}
mod impls;

use sugarplum_models::PortHandle;

use super::ClientFlags;

pub use generated::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/NewConnectionPort.txt"))]
/// The three flags are the words of [`ClientFlags`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewConnectionPort {
    /// The relay's handle for the event wakeup port.
    pub event_port: PortHandle,
    /// The client's bundle identifier.
    pub bundle: String,
    /// The flag words, carried and not used.
    pub flags: ClientFlags,
}
