//! How the replies about a connection's windows are made.

use sugarplum_models::WindowId;
use sugarplum_skylight_protocol_base::replies::WordsRoutine;

use super::GetWindowListWithTagsReply;
use crate::GetOnScreenWindowCount;

/// Of windows from the front one to the back one, no more than [`MAX_WINDOWS`](GetWindowListWithTagsReply::MAX_WINDOWS).
impl From<Vec<WindowId>> for GetWindowListWithTagsReply {
    fn from(windows: Vec<WindowId>) -> Self {
        Self {
            count_again: windows.len() as u32,
            windows,
        }
    }
}

impl WordsRoutine for GetOnScreenWindowCount {
    const REPLY_WORDS: usize = 1;
}
