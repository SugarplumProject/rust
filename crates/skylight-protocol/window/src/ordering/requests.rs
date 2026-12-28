//! The requests about the order of the windows.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/ordering/requests/generated.rs"));
}

pub use generated::*;
