//! The requests about a connection's properties and its application.

mod generated {
    include!(concat!(
        env!("OUT_DIR"),
        "/properties/requests/generated.rs"
    ));
}

pub use generated::*;
