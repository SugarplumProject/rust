//! The requests about notifications.

mod generated {
    include!(concat!(
        env!("OUT_DIR"),
        "/notifications/requests/generated.rs"
    ));
}
mod helpers;
mod impls;

pub use generated::*;
