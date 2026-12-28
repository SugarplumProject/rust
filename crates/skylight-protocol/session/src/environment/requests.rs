//! The requests about the session.

mod generated {
    include!(concat!(
        env!("OUT_DIR"),
        "/environment/requests/generated.rs"
    ));
}

pub use generated::*;
