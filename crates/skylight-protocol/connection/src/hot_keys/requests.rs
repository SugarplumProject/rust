//! The requests about hot keys.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/hot_keys/requests/generated.rs"));
}
mod impls;

pub use generated::*;
