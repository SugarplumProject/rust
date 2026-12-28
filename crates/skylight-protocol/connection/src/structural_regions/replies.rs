//! The replies to the requests about structural regions.

mod generated {
    include!(concat!(
        env!("OUT_DIR"),
        "/structural_regions/replies/generated.rs"
    ));
}

pub use generated::*;
