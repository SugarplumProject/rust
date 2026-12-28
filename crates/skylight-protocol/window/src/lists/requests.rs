//! The requests about a connection's windows.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/lists/requests/generated.rs"));
}

pub use generated::*;
