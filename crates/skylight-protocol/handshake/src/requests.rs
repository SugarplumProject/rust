//! The handshake requests.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/requests/generated.rs"));
}
mod impls;

use sugarplum_models::PortHandle;

use super::ClientFlags;

pub use generated::*;

/// `NewConnectionPort` (29800): the client asks for a connection.
///
/// - **Request:** session port, complex, `0x44` bytes plus the padded string: one port descriptor, the port the server
///   later wakes the client on, sent `MOVE_SEND` (the stub refuses another disposition with `MIG_TYPE_ERROR`); the NDR
///   record; a `u32` zero (the inline array's offset); the bundle identifier's length including its NUL; the
///   identifier, padded to four bytes; and three `u32` flag words ([`ClientFlags`]).
/// - **Reply:** [`NewConnectionPortReply`](super::NewConnectionPortReply).
/// - **Samples:** 69. The array's offset is 0 in all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewConnectionPort {
    /// The relay's handle for the event wakeup port.
    pub event_port: PortHandle,
    /// The client's bundle identifier.
    pub bundle: String,
    /// The flag words, carried and not used.
    pub flags: ClientFlags,
}
