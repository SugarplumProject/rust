//! The requests about a window's tags and properties.

mod generated {
    include!(concat!(
        env!("OUT_DIR"),
        "/properties/requests/generated.rs"
    ));
}
mod helpers;

pub use generated::*;
pub use helpers::*;
