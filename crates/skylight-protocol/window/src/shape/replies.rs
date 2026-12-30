//! The replies to the requests about the shape of a window.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/shape/replies/generated.rs"));
}
mod impls;

pub use generated::*;
