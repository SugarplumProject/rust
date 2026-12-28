//! The replies to the requests about showing and hiding apps.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/show_hide/replies/generated.rs"));
}

pub use generated::*;
