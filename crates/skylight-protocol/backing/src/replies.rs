//! The replies to the requests of a window's backing.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/replies/generated.rs"));
}

pub use generated::*;
