//! The requests about the menu bar's status items.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/requests/generated.rs"));
}

pub use generated::*;
