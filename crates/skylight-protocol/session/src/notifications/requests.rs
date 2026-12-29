//! The requests about notifications.

mod generated {
    include!(concat!(
        env!("OUT_DIR"),
        "/notifications/requests/generated.rs"
    ));
}
mod impls;

pub use generated::*;
