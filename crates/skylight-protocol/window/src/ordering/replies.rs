//! The replies to the requests about the order of the windows.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/ordering/replies/generated.rs"));
}
mod impls;

use sugarplum_models::WindowId;

pub use generated::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/ordering/generated/OrderingGroupReply.txt"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderingGroupReply {
    /// The whole group of the window, itself included, from the top one to the bottom one. Nothing for a window in no group.
    pub windows: Vec<WindowId>,
}
