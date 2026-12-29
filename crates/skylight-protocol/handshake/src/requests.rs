//! The handshake requests.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/requests/generated.rs"));
}
mod impls;

use sugarplum_models::PortHandle;
use sugarplum_skylight_protocol_base::body::Text;

pub use generated::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/NewConnectionPort.txt"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewConnectionPort {
    /// The relay's handle for the event wakeup port.
    pub event_port: PortHandle,
    /// The client's bundle identifier.
    pub bundle: Text,
    /// The first flag. It is not understood, and the server does not use it.
    pub unknown_56: u32,
    /// The second flag, as the first.
    pub unknown_60: u32,
    /// The third flag, as the first.
    pub unknown_64: u32,
}
