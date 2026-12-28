//! The replies to the handshake requests.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/replies/generated.rs"));
}
mod impls;

pub use generated::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/GetSessionPortReply.txt"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetSessionPortReply;
