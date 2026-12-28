//! The requests about the place of a window.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/placement/requests/generated.rs"));
}

pub use generated::*;
