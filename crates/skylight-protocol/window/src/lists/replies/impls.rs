//! How the replies about a connection's windows are made.

use sugarplum_models::WindowId;

use super::GetWindowListWithTagsReply;

/// Of windows from the front one to the back one, no more than [`MAX_WINDOWS`](GetWindowListWithTagsReply::MAX_WINDOWS).
impl From<Vec<WindowId>> for GetWindowListWithTagsReply {
    fn from(windows: Vec<WindowId>) -> Self {
        Self {
            count_again: windows.len() as u32,
            windows,
        }
    }
}
