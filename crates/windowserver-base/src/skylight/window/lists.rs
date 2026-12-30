//! The windows of a connection.

use sugarplum_models::WindowTags;
use sugarplum_skylight_protocol::window::{
    GetOnScreenWindowCount, GetOnScreenWindowCountReply, GetWindowListWithTags,
    GetWindowListWithTagsReply,
};

use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::{Backings, Window};

/// Any client may ask about any connection; 0 is all of them.
impl Handler for GetOnScreenWindowCount {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let count = cx.server.windows_by_order(self.connection, true).count();
        Ok(GetOnScreenWindowCountReply {
            count: count as u32,
        })
    }
}

/// The windows, front to back, whose tags match.
impl Handler for GetWindowListWithTags {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let (any_set, any_clear) = (self.any_set, self.any_clear);
        let windows = cx
            .server
            .windows_by_order(self.connection, self.on_screen)
            // An empty mask takes every window.
            .filter(|win| {
                (any_set == WindowTags::empty() || win.tags().intersects(any_set))
                    && (any_clear == WindowTags::empty() || !win.tags().contains(any_clear))
            })
            .take((self.max as usize).min(GetWindowListWithTagsReply::MAX_WINDOWS))
            .map(Window::wid)
            .collect::<Vec<_>>();
        Ok(windows.into())
    }
}
