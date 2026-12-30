//! The replies to the requests about the order of the windows.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/ordering/replies/generated.rs"));
}

pub use generated::*;
