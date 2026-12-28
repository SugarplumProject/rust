//! The requests about the displays.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/requests/generated.rs"));
}

pub use generated::*;
