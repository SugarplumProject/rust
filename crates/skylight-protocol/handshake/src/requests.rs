//! The handshake requests.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/requests/generated.rs"));
}

pub use generated::*;
