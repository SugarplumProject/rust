//! The replies to the requests about the session.

mod generated {
    include!(concat!(
        env!("OUT_DIR"),
        "/environment/replies/generated.rs"
    ));
}
mod helpers;
mod impls;

pub use generated::*;
pub use helpers::*;
