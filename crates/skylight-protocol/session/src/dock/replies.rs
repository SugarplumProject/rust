//! The replies to the requests about the Dock.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/dock/replies/generated.rs"));
}

pub use generated::*;
