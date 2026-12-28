//! The requests about the events of a window.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/events/requests/generated.rs"));
}

pub use generated::*;
