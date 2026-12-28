//! The replies to the handshake requests.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/replies/generated.rs"));
}
mod impls;

pub use generated::*;

/// The reply to [`GetSessionPort`](super::GetSessionPort): a send right to the session port.
///
/// - **Layout:** 40 bytes, complex: one port descriptor (`MAKE_SEND`).
/// - **Samples:** 139, and the recorded name is the session port in all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetSessionPortReply;
