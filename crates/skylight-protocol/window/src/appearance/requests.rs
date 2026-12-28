//! The requests about the look of a window.

mod generated {
    include!(concat!(
        env!("OUT_DIR"),
        "/appearance/requests/generated.rs"
    ));
}

pub use generated::*;
