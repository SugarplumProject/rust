//! The requests about Spaces and managed displays.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/requests/generated.rs"));
}
mod impls;

pub use generated::*;
