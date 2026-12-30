//! The replies to the requests about notifications.

mod generated {
    include!(concat!(
        env!("OUT_DIR"),
        "/notifications/replies/generated.rs"
    ));
}

pub use generated::*;
