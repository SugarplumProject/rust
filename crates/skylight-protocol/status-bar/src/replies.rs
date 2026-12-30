//! The replies to the questions about the menu bar's status items.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/replies/generated.rs"));
}
mod helpers;
mod impls;

pub use generated::*;
pub use helpers::*;
