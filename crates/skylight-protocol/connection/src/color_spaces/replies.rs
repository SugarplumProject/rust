//! The replies to the requests about color spaces.

mod generated {
    include!(concat!(
        env!("OUT_DIR"),
        "/color_spaces/replies/generated.rs"
    ));
}
mod helpers;
mod impls;

pub use generated::*;
pub use helpers::*;
