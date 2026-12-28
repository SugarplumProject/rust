//! The replies to the requests about the order of the windows.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/ordering/replies/generated.rs"));
}
mod impls;

use sugarplum_models::WindowId;

pub use generated::*;

/// The reply to [`GetWindowOrderingGroup`](super::GetWindowOrderingGroup): the windows of the group.
///
/// - **Layout:** 56 bytes, complex: the window ids as an out-of-line array of `u32`s, then a word that is the array's
///   length in bytes.
/// - **Samples:** 88, and 12 in `goal27-mig-status-items`, which are all empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderingGroupReply {
    /// The whole group of the window, itself included, from the top one to the bottom one. Nothing for a window in no group.
    pub windows: Vec<WindowId>,
}
