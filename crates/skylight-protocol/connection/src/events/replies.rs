//! The replies to the requests about a connection's events.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/events/replies/generated.rs"));
}

pub use generated::*;
