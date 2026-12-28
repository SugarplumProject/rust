//! The requests about color spaces.

mod generated {
    include!(concat!(
        env!("OUT_DIR"),
        "/color_spaces/requests/generated.rs"
    ));
}

pub use generated::*;
