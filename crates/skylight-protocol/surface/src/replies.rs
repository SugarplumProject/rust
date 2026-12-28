//! The replies to the surface requests.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/replies/generated.rs"));
}

pub use generated::*;
