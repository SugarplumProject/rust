//! The requests about structural regions.

mod generated {
    include!(concat!(
        env!("OUT_DIR"),
        "/structural_regions/requests/generated.rs"
    ));
}

pub use generated::*;
