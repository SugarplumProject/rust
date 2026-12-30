//! The replies to the requests about a connection's windows.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/lists/replies/generated.rs"));
}
mod impls;

pub use generated::*;
