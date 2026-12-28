//! The requests about a connection's events.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/events/requests/generated.rs"));
}

pub use generated::*;
