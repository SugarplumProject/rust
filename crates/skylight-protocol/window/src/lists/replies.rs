//! The replies to the requests about a connection's windows.

mod helpers;
mod impls;

use sugarplum_models::WindowId;

pub use helpers::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/lists/generated/GetWindowListWithTagsReply.txt"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetWindowListWithTagsReply {
    /// The windows, front to back: at most [`MAX_LISTED_WINDOWS`].
    pub windows: Vec<WindowId>,
}
