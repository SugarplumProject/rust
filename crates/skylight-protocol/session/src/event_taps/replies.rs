//! The replies to the requests about event taps.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/event_taps/replies/generated.rs"));
}

pub use generated::*;
