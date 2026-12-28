//! The requests about showing and hiding apps.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/show_hide/requests/generated.rs"));
}

pub use generated::*;
