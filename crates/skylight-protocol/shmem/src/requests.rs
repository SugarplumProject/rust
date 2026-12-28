//! The requests for shared pages.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/requests/generated.rs"));
}

pub use generated::*;
