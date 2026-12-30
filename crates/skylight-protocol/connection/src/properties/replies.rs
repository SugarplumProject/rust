//! The replies to the requests about a connection's properties and its application.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/properties/replies/generated.rs"));
}

pub use generated::*;
