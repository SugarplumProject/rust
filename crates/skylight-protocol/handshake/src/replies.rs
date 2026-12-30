//! The replies to the handshake requests.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/replies/generated.rs"));
}
mod impls;

pub use generated::*;
