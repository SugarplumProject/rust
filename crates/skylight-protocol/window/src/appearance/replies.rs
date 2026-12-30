//! The replies to the requests about the look of a window.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/appearance/replies/generated.rs"));
}

pub use generated::*;
