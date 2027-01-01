//! Apple's routines that order windows. They end in the function that the pointer uses too, so there is one order.

use sugarplum_models::{OrderPlace, ReturnCode, WindowId, WindowLevel};
use sugarplum_skylight_protocol::fields::WideBool;
use sugarplum_skylight_protocol::window::{
    AddWindowToWindowOrderingGroup, BlockWindowOrdering, BlockWindowOrderingReply,
    DoDeferredOrdering, GetWindowLevel, GetWindowLevelReply, GetWindowOrderingGroup,
    GetWindowOrderingGroupReply, OrderFrontConditionally, OrderWindow, OrderWindowList,
    RemoveWindowFromWindowOrderingGroup, ReorderWindows, SetWindowLevel, WindowIsOrderedIn,
};

use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::{Reason, status};
use crate::skylight::window::handler::{WindowHandler, on_window};
use crate::{Backings, Window, WindowKey};

/// The sender needs the right to change the window. The app that owns it is told what it would be told if it had ordered it
/// itself.
impl Handler for OrderWindow {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let Self {
            window,
            mode,
            against: relative,
        } = self;
        let key = cx.server.changeable_window(cx.client, window);
        let ordered = match (key, OrderPlace::of(mode)) {
            (None, _) => Err(Reason::OtherWindow(window).with(ReturnCode::CG_FAILURE)),
            (_, None) => Err(Reason::NoOrderMode(mode).with(ReturnCode::CG_ILLEGAL_ARGUMENT)),
            (Some(key), Some(place)) => {
                cx.server.order_window(key, place, relative, cx.fx);
                cx.server.tell_clients(cx.fx);
                Ok(())
            }
        };
        tracing::debug!(
            pid = cx.pid.0,
            wid = window.0,
            mode = i32::from(mode),
            relative = relative.0,
            status = status(&ordered).0,
            "OrderWindow"
        );
        ordered
    }
}

/// Every window is ordered or none is, and the clients are told once: one menu takes the place of another in one step. The
/// sender needs the right to change each, as for [`OrderWindow`].
impl Handler for OrderWindowList {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let Self { windows } = self;
        // The rights are looked at first. What Apple's server does with a mode that does not exist is not known for a list. This is
        // its status for one window, and nothing is ordered.
        let keys = windows.iter().map(|order| {
            let key = cx.server.changeable_window(cx.client, order.window);
            key.ok_or(Reason::OtherWindow(order.window).with(ReturnCode::CG_FAILURE))
        });
        let places = keys.collect::<Result<Vec<_>, _>>().and_then(|keys| {
            let places = keys.into_iter().zip(&windows).map(|(key, order)| {
                OrderPlace::of(order.mode)
                    .map(|place| (key, place, order.against))
                    .ok_or(Reason::NoOrderMode(order.mode).with(ReturnCode::CG_ILLEGAL_ARGUMENT))
            });
            places.collect::<Result<Vec<_>, _>>()
        });
        let ordered = places.map(|places| {
            cx.server.order_windows(places, cx.fx);
            cx.server.tell_clients(cx.fx);
        });
        tracing::debug!(
            pid = cx.pid.0,
            windows = windows.len(),
            status = status(&ordered).0,
            "OrderWindowList"
        );
        ordered
    }
}

/// Apple's server compares the number with a counter of the orderings it did. There is none here, so nothing is ever held
/// back.
impl Handler for BlockWindowOrdering {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if self.number != 0 {
            tracing::debug!(
                pid = cx.pid.0,
                number = self.number,
                "BlockWindowOrdering: not acted on"
            );
        }
        Ok(BlockWindowOrderingReply {
            pending: WideBool(false),
        })
    }
}

impl WindowHandler for SetWindowLevel {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.set_window_level(key, self.level, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}

impl WindowHandler for GetWindowLevel {
    on_window!(Read, Answered);

    fn for_menu_bar<B: Backings>(&self, _: &Cx<'_, B>) -> Option<Answer<Self>> {
        let level = WindowLevel::MAIN_MENU;
        Some(Ok(GetWindowLevelReply { level }))
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let win = cx.server.window(key);
        let level = win.map_or(WindowLevel::NORMAL, Window::own_level);
        Ok(GetWindowLevelReply { level })
    }
}

/// The window's ordered state, not whether it is drawn: a window fading out is still drawn and not ordered in.
impl WindowHandler for WindowIsOrderedIn {
    on_window!(Read, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(cx.server.window(key).is_some_and(Window::is_ordered_in))
    }
}

impl WindowHandler for GetWindowOrderingGroup {
    on_window!(Read, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(GetWindowOrderingGroupReply {
            windows: cx.server.ordering_group(key),
        })
    }
}

/// A parent of another connection and one that is attached to the window itself are refused. The client hears nothing of it:
/// the message has no reply.
impl WindowHandler for AddWindowToWindowOrderingGroup {
    on_window!(Own, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server
            .add_to_ordering_group(key, self.parent, self.place);
        Ok(())
    }
}

impl WindowHandler for RemoveWindowFromWindowOrderingGroup {
    on_window!(Own, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.remove_from_ordering_group(key);
        Ok(())
    }
}

/// The window is ordered in front whatever the event time, which is 0 [at launch](https://sugarplumproject.github.io/macos-internals/desktop/ordering.html#transactions).
/// Whether WindowServer skips a stale one is not established.
impl WindowHandler for OrderFrontConditionally {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server
            .order_window(key, OrderPlace::Above, WindowId::NONE, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}

/// Apple's server brings the window to the front if `force` is set or the event number is newer than the last one it handled,
/// then activates the process if `activate` is set (`DoDeferredOrdering.sky` in skylight-protocol). Ours completes
/// the pending click only and does not act on the two flags.
impl WindowHandler for DoDeferredOrdering {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        tracing::debug!(
            pid = cx.pid.0,
            wid = self.window.0,
            psn = %self.psn,
            force = self.force.0,
            activate = self.activate.0,
            event_time_ns = self.time.as_nanos(),
            event_number = self.event_number.0,
            activation_number = self.activation_number,
            "deferred ordering"
        );
        cx.server.complete_pending_click(key, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}

/// Provisional: nothing says what it reorders.
impl Handler for ReorderWindows {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(())
    }
}
