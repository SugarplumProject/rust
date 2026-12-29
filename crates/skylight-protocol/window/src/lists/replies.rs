//! The replies to the requests about a connection's windows.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/lists/replies/generated.rs"));
}
mod impls;

use sugarplum_models::WindowId;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/lists/generated/GetWindowListWithTagsReply.txt"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetWindowListWithTagsReply {
    /// The windows, front to back: at most [`Self::MAX_WINDOWS`], whatever the request's maximum.
    pub windows: Vec<WindowId>,
}
