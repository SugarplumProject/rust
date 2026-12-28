//! The replies to the requests about making and releasing windows.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/lifetime/replies/generated.rs"));
}
mod helpers;

pub use generated::*;
pub use helpers::*;
