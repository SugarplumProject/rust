//! The replies to the requests about a window's tags and properties.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/properties/replies/generated.rs"));
}

pub use generated::*;
