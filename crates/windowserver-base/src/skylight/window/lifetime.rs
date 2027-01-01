//! Making and releasing windows.

use sugarplum_models::{DesktopRect, MemoryAccess, ReturnCode, WindowTags};
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::shmem::Page;
use sugarplum_skylight_protocol::window::{
    CreateWindow, CreateWindowReply, GetWindowShmemReference, GetWindowShmemReferenceReply,
    SetWindowIsOneShot, TerminateWindow, WINDOW_STATE_PAGE_SIZE,
};

use crate::limits::MAX_WINDOWS_PER_CONNECTION;
use crate::scene::DEFAULT_COLOR_SPACE;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::{MEMORY_LIMIT, Reason};
use crate::skylight::window::handler::{WindowHandler, on_window, stored};
use crate::skylight::window::helpers::CREATE_FLAGS_WITH_ALPHA;
use crate::{Backings, WindowKey};

/// It succeeds and does nothing for a window that is not the sender's or does not exist. Whether the universal owner may release
/// the windows of others on Big Sur is not known. Here it may not.
impl Handler for TerminateWindow {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if let Some(key) = cx.server.own_window(cx.client, self.window) {
            cx.server.release_window(key, cx.fx);
            cx.server.tell_clients(cx.fx);
        } else {
            tracing::debug!(
                pid = cx.pid.0,
                wid = self.window.0,
                "TerminateWindow for no window of the sender's"
            );
        }
        Ok(())
    }
}

/// A window of the sender's, with the page its state goes in.
impl Handler for CreateWindow {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        // The bounds of the initial shape are the window's frame.
        let rect = self
            .shape
            .bounds()
            .map_or_else(DesktopRect::default, DesktopRect::from_box);
        if cx.server.connection_windows(cx.client) >= MAX_WINDOWS_PER_CONNECTION {
            return Err(Reason::Limit("windows per connection").with(ReturnCode::CG_FAILURE));
        }
        let created = cx.server.create_window(cx.client, cx.pid, rect, cx.fx);
        cx.server.tell_clients(cx.fx);
        let window = created.ok_or(Reason::Limit("window numbers").with(ReturnCode::CG_FAILURE))?;
        // Whether a new window has an alpha channel depends on `CreateWindow`'s flags word. The four recordings hold 80
        // windows: 40 made with 0x94 (has alpha, every one), 8 with 0x20d (no alpha, every one; each app then calls
        // `SetWindowHasAlpha(1)`), and 32 with 0, whose has-alpha nobody asked. No rule over the bits follows from
        // two values, so exactly these two are modelled and any other word keeps the default (no alpha).
        if self.flags == CREATE_FLAGS_WITH_ALPHA {
            cx.server.scene.set_window_opaque((cx.pid, window), false);
        }
        if self.tags != WindowTags::empty() {
            cx.server
                .set_window_tags((cx.pid, window), self.tags, false);
        }
        // The window's state page stays read-write: nothing known says the client only reads it (unlike the
        // event and display pages), so it keeps the access the relay always gave.
        let state = cx
            .server
            .new_memory(
                cx.client,
                WINDOW_STATE_PAGE_SIZE,
                MemoryAccess::ReadWrite,
                cx.fx,
            )
            .ok_or(MEMORY_LIMIT.with(MigError::BadArguments))?;
        if let Some(win) = cx.server.scene.get_mut((cx.pid, window)) {
            win.state_page = Some(state);
        }
        Ok(CreateWindowReply {
            state,
            window,
            owner: cx.client,
            unknown_56: 0x3_0007,
            unknown_60: 1,
            color_space: DEFAULT_COLOR_SPACE,
        })
    }
}

/// Provisional: a page of zeros, and not the window's own. This server writes nothing to a state page after it was made, so they
/// all hold the same, and one stands for every window.
///
/// It is made when a client first asks, and goes with its process or socket. Big Sur makes an entry for each request. Here that
/// would use up the connection's handles, because Dock asks each time that it minimizes or restores a window.
impl WindowHandler for GetWindowShmemReference {
    on_window!(Read, Provisional);

    fn handle<B: Backings>(self, _: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let state = cx
            .server
            .page(cx.client, cx.pid, Page::WindowState, cx.fx)
            .ok_or(MEMORY_LIMIT.with(ReturnCode::CG_FAILURE))?;
        Ok(GetWindowShmemReferenceReply { state })
    }
}

stored! {
    Change:
    SetWindowIsOneShot => |held, sent| held.one_shot = sent.one_shot;
}
