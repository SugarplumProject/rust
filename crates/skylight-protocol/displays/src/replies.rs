//! The replies to the requests about the displays.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/replies/generated.rs"));
}
mod helpers;

pub use generated::*;
pub use helpers::*;
