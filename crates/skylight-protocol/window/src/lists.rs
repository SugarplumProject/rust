//! The windows of a connection.

use sugarplum_models::WindowId;

pub use crate::_generated::lists::{replies::*, requests::*};

/// Of windows from the front one to the back one, no more than [`MAX_WINDOWS`](GetWindowListWithTagsReply::MAX_WINDOWS).
impl From<Vec<WindowId>> for GetWindowListWithTagsReply {
    fn from(windows: Vec<WindowId>) -> Self {
        Self {
            count_again: windows.len() as u32,
            windows,
        }
    }
}
