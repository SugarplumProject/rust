//! The requests about applications.

mod generated {
    include!(concat!(
        env!("OUT_DIR"),
        "/applications/requests/generated.rs"
    ));
}

pub use generated::*;
