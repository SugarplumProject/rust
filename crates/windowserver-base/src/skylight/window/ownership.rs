//! Who owns a window, and who has rights to it.

use sugarplum_models::{ConnectionId, ReturnCode};
use sugarplum_skylight_protocol::window::{
    GetWindowOwner, GetWindowRightHolder, WindowIDArrayIsDefaultScreenCapturable,
};

use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::Reason;
use crate::skylight::window::handler::{WindowHandler, on_window};
use crate::skylight::window::helpers::{right_holder, window_owner};
use crate::{Backings, WindowKey};

/// The connection that owns a window.
impl WindowHandler for GetWindowOwner {
    on_window!(Read, Answered);

    fn for_menu_bar<B: Backings>(&self, _: &Cx<'_, B>) -> Option<Answer<Self>> {
        // Unlike `FindWindow`, this names the connection the bar really belongs to, WindowServer's own 0, and not the front
        // app's.
        Some(Ok(window_owner(ConnectionId::default())))
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let win = cx.server.window(key);
        let win = win.ok_or(Reason::NoWindow(self.window).with(ReturnCode::CG_FAILURE))?;
        Ok(window_owner(win.owner()))
    }
}

impl WindowHandler for GetWindowRightHolder {
    on_window!(Read, Answered);

    fn for_menu_bar<B: Backings>(&self, cx: &Cx<'_, B>) -> Option<Answer<Self>> {
        // As in `FindWindow`: the front app's, or none.
        let owner = cx.server.menu_bar_owner().unwrap_or_default();
        Some(right_holder(self.right, owner))
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let win = cx.server.window(key);
        let win = win.ok_or(Reason::NoWindow(self.window).with(ReturnCode::CG_FAILURE))?;
        right_holder(self.right, win.owner())
    }
}

/// Provisional: no, as in the one recorded reply. What makes a window one that may be captured is not known.
impl Handler for WindowIDArrayIsDefaultScreenCapturable {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(false)
    }
}
