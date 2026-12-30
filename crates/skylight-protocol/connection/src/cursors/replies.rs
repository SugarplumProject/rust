//! The replies to the requests about cursors.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/cursors/replies/generated.rs"));
}

pub use generated::*;
