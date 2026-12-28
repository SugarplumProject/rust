//! The requests about a window's owner and the rights to it.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/ownership/requests/generated.rs"));
}

pub use generated::*;
