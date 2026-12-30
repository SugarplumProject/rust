//! The requests about the shape of a window.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/shape/requests/generated.rs"));
}

pub use generated::*;
