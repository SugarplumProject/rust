//! The routines that name one window: what they share before each does its own work.

use sugarplum_models::{ReturnCode, WindowId};
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::routine::RequestMessage;

use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::Reason;
use crate::{Backings, Window, WindowKey};

/// Which windows a routine may name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Access {
    /// Any process's: SkyLight's getters answer for every window.
    Read,
    /// One the sender may change: its own, or any for the universal owner.
    Change,
    /// One of the sender's own. The universal owner has no more rights here than others, as on Big Sur.
    Own,
}

/// Answers a routine that names one window, once the checks that such routines share have passed.
pub(super) trait WindowHandler: RequestMessage {
    /// Which window it may name.
    const ACCESS: Access;
    /// How the routine is answered, for the log.
    const OUTCOME: Outcome;

    /// The window it names.
    fn window(&self) -> WindowId;

    /// The limit ([`crate::limits`]) that the request would pass, if any.
    fn over_limit<B: Backings>(&self, _: WindowKey, _: &Cx<'_, B>) -> Option<&'static str> {
        None
    }

    /// The answer when the window named is the menu bar, which is no window of the state's, but clients ask about it: a press
    /// on the bar and `FindWindow` name it. Only the requests seen for it have one.
    fn for_menu_bar<B: Backings>(&self, _: &Cx<'_, B>) -> Option<Answer<Self>> {
        None
    }

    /// The answer when no window has the number named, window 0 included, for a routine that is not refused then.
    fn for_missing_window(&self) -> Option<Answer<Self>> {
        None
    }

    /// Carry the request out on the window with this key, which exists.
    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self>;
}

/// The start of an implementation of [`WindowHandler`] for a request whose window is its `window`: which windows it may name, by
/// the name of an [`Access`], and how it is answered, by the name of an [`Outcome`].
macro_rules! on_window {
    ($access:ident, $outcome:ident) => {
        const ACCESS: $crate::skylight::window::handler::Access =
            $crate::skylight::window::handler::Access::$access;
        const OUTCOME: $crate::skylight::handler::Outcome =
            $crate::skylight::handler::Outcome::$outcome;

        fn window(&self) -> sugarplum_models::WindowId {
            self.window
        }
    };
}
pub(super) use on_window;

/// Implements [`WindowHandler`] for the routines that only store what was sent, up to a limit if one is named. The table starts
/// with the windows that they may name, by the name of an [`Access`].
macro_rules! stored {
    ($access:ident: $($request:ty => |$held:ident, $sent:ident| $store:expr $(, limit $limit:expr)?;)*) => {
        $(impl WindowHandler for $request {
            on_window!($access, Stored);

            $(fn over_limit<B: Backings>(&self, _: WindowKey, _: &Cx<'_, B>) -> Option<&'static str> {
                let $sent = self;
                $limit
            })?

            fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
                let $sent = self;
                cx.server.set_on_window(key, |$held| $store);
                Ok(())
            }
        })*
    };
}
pub(super) use stored;

impl<R: WindowHandler> Handler for R {
    const OUTCOME: Outcome = <R as WindowHandler>::OUTCOME;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let window = self.window();
        // A window that does not exist, window 0 included, is answered with 1000 and nothing changes, unless the routine
        // has an answer of its own.
        let Some(existing) = cx.server.find_window(window).map(Window::key) else {
            if window == WindowId::MENU_BAR
                && let Some(answer) = self.for_menu_bar(cx)
            {
                return answer;
            }
            if let Some(answer) = self.for_missing_window() {
                return answer;
            }
            return Err(Reason::NoWindow(window).with(ReturnCode::CG_FAILURE));
        };
        let key = match R::ACCESS {
            // It is read by its number, whoever owns it.
            Access::Read => Some(existing),
            Access::Change => cx.server.changeable_window(cx.client, window),
            Access::Own => cx.server.own_window(cx.client, window),
        };
        let key = key.ok_or(Reason::OtherWindow(window).with(MigError::BadArguments))?;
        if let Some(limit) = self.over_limit(key, cx) {
            let reason = Reason::WindowLimit { wid: window, limit };
            return Err(reason.with(ReturnCode::CG_FAILURE));
        }
        self.handle(key, cx)
    }
}
