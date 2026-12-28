//! The requests about holding back updates.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/updates/requests/generated.rs"));
}

pub use generated::*;
