//! The replies to the requests about applications.

mod generated {
    include!(concat!(
        env!("OUT_DIR"),
        "/applications/replies/generated.rs"
    ));
}
mod impls;

pub use generated::*;
