//! The requests about the Dock.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/dock/requests/generated.rs"));
}

pub use generated::*;
