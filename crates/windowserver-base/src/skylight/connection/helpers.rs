//! What the connection-level routines use to answer, and what tells those concerned of a change of the key focus or
//! the cursor.

use sugarplum_models::{
    ConnectionId, HotKeyId, LayerContextId, Pid, ProcessSerialNumber, ReturnCode,
    StructuralRegionId, WindowId,
};
use sugarplum_skylight_protocol::body::Text;
use sugarplum_skylight_protocol::connection::event_stream::{
    NotificationRecord, ProcessNotification,
};
use sugarplum_skylight_protocol::connection::{AddStructuralRegionOfType, HotKeyRepresentation};
use sugarplum_skylight_protocol::session::NotificationKind;

use crate::hot_keys::default_hot_key;
use crate::skylight::refusal::{Reason, Refusal};
use crate::structural_regions::StructuralRegion;
use crate::{
    AppConnection, Backings, KeyFocusEvent, KeyFocusHolder, KeyFocusNotice, Outgoing, WindowServer,
};

/// Implements [`Handler`](crate::skylight::handler::Handler) for the routines that only store what was sent, on the
/// sender's connection.
macro_rules! stored_on_connection {
    ($($request:ty => |$app:ident, $sent:ident| $store:expr;)*) => {
        $(impl Handler for $request {
            const OUTCOME: Outcome = Outcome::Stored;

            fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
                let ($app, $sent) = (cx.app()?, self);
                $store;
                Ok(())
            }
        })*
    };
}
pub(super) use stored_on_connection;

/// Implements [`Handler`](crate::skylight::handler::Handler) for the routines that only store what was sent, on a
/// structural region of the sender's.
macro_rules! stored_on_region {
    ($($request:ty => |$region:ident, $sent:ident| $store:expr;)*) => {
        $(impl Handler for $request {
            const OUTCOME: Outcome = Outcome::Stored;

            fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
                cx.app()?;
                let $sent = self;
                cx.server
                    .structural_change(cx.client, $sent.region, |$region| $store);
                Ok(())
            }
        })*
    };
}
pub(super) use stored_on_region;

impl<B: Backings> WindowServer<B> {
    /// The application a connection is part of.
    pub(super) fn application_of(&self, client: ConnectionId) -> Option<ProcessSerialNumber> {
        self.connections.app(client).and_then(AppConnection::psn)
    }

    /// Whether a connection can use a cursor by this name: one of its own, of the session's or of the system's.
    pub(super) fn knows_cursor(&self, client: ConnectionId, name: &Text) -> bool {
        let own = self.connections.app(client).map(|app| &app.cursors);
        own.is_some_and(|own| own.contains(name)) || self.cursors.knows(name)
    }

    /// Tell every connection that the cursor is shown, or that it is hidden now.
    ///
    /// SkyLight in an app also needs a first notification, whatever it says, to stop asking for the display state each time
    /// that it uses it ([`GetDisplaySystemState`](sugarplum_skylight_protocol::displays::GetDisplaySystemState)). From then on
    /// it trusts its copy, so a change of the displays will have to be announced with a notification. No session changes them
    /// yet.
    pub(crate) fn tell_of_cursor(&mut self, shown: bool, fx: &mut Outgoing) {
        let kind = if shown {
            NotificationKind::CURSOR_SHOWN
        } else {
            NotificationKind::CURSOR_HIDDEN
        };
        let notification = NotificationRecord {
            kind,
            sequence: self.session.next_notification(),
            rest: Vec::new(),
        };
        self.queue_notification(&notification, &mut fx.deliveries);
    }

    /// How a symbolic hot key is pressed, or why a request for it is refused: 1007 for an id past the last
    /// one, and 1000 for one this server has no default for, which Apple's has.
    pub(super) fn symbolic_hot_key(
        &self,
        hot_key: HotKeyId,
    ) -> Result<HotKeyRepresentation, Refusal> {
        if hot_key > HotKeyId::LAST {
            return Err(Reason::NoSymbolicHotKey(hot_key).with(ReturnCode::CG_RANGE_CHECK));
        }
        default_hot_key(hot_key)
            .ok_or(Reason::HotKeyWithoutDefault(hot_key).with(ReturnCode::CG_FAILURE))
    }

    /// Check what a new structural region goes into: a region, a layer context or a window, and only a layer context without a
    /// window. The statuses and their order are Big Sur's.
    pub(super) fn check_region_place(
        &self,
        client: ConnectionId,
        pid: Pid,
        request: &AddStructuralRegionOfType,
    ) -> Result<(), Refusal> {
        let (id, wid, parent) = (request.region, request.window, request.parent);
        let in_region = parent != StructuralRegionId::NONE;
        let in_context = request.layer_context != LayerContextId::NONE;
        if in_region && in_context {
            return Err(Reason::RegionInTwo(id).with(ReturnCode::CG_ILLEGAL_ARGUMENT));
        }
        if in_region {
            let found = self.structural_regions.get(parent);
            let Some(region) = found.filter(|region| region.wid == wid) else {
                let reason = Reason::RegionInNoRegion { id, parent, wid };
                return Err(reason.with(ReturnCode::CG_ILLEGAL_ARGUMENT));
            };
            // Every connection of its process may change a region.
            if self.pid_of(region.owner) != Some(pid) {
                let reason = Reason::RegionInOtherRegion { id, parent };
                return Err(reason.with(ReturnCode::CG_INVALID_OPERATION));
            }
            return Ok(());
        }
        if in_context && wid == WindowId::NONE {
            return Ok(());
        }
        if self.find_window(wid).is_none() {
            let reason = Reason::RegionOfNoWindow { id, wid };
            return Err(reason.with(ReturnCode::CG_INVALID_OPERATION));
        }
        if self.own_window(client, wid).is_none() {
            let reason = Reason::RegionOfOtherWindow { id, wid };
            return Err(reason.with(ReturnCode::CG_ILLEGAL_ARGUMENT));
        }
        Ok(())
    }

    /// Change a structural region the client added.
    pub(super) fn structural_change(
        &mut self,
        client: ConnectionId,
        id: StructuralRegionId,
        change: impl FnOnce(&mut StructuralRegion),
    ) {
        match self.structural_regions.owned_mut(client, id) {
            Some(region) => change(region),
            None => tracing::debug!(
                id = id.0,
                cid = client.0,
                "structural region change for no region of this connection"
            ),
        }
    }

    /// Tell a connection what a change of the key focus is for it, if it asked for that with `SetNotifications`. One that only
    /// asked to hear of the typing focus is told that instead.
    pub(crate) fn key_focus_changed(&mut self, notice: KeyFocusNotice, fx: &mut Outgoing) {
        let receiver = match notice.to {
            KeyFocusHolder::Connection(to) => self.pid_of(to).map(|pid| (to, pid)),
            KeyFocusHolder::FrontApp(front) => front
                .and_then(|pid| self.connections.psn_of(pid))
                .and_then(|psn| self.connections.application(psn)),
        };
        let Some((to, pid)) = receiver else { return };
        let Some(app) = self.connections.app(to) else {
            return;
        };
        let wants = |kind: ProcessNotification| app.notifications.intersects(kind.interest());
        let typing = ProcessNotification::TYPING_FOCUS_CHANGED;
        // With the value of the typing focus event for the same change: whether the receiver has it now.
        let (kind, gained) = match notice.event {
            KeyFocusEvent::Taken => (ProcessNotification::KEY_FOCUS_TAKEN, false),
            KeyFocusEvent::Displaced => (ProcessNotification::KEY_FOCUS_DISPLACED, false),
            KeyFocusEvent::Returned => (ProcessNotification::KEY_FOCUS_RETURNED, true),
            KeyFocusEvent::TypingGained => (typing, true),
            KeyFocusEvent::TypingLost => (typing, false),
        };
        let (kind, value) = if wants(kind) {
            (kind, notice.typing)
        } else if notice.typing_changed && wants(typing) {
            (typing, gained)
        } else {
            return;
        };
        let (psn, holder) = match notice.holder {
            KeyFocusHolder::Connection(cid) => (self.application_of(cid), self.pid_of(cid)),
            KeyFocusHolder::FrontApp(pid) => {
                (pid.and_then(|pid| self.connections.psn_of(pid)), pid)
            }
        };
        let subject = (psn.unwrap_or_default(), holder.unwrap_or_default());
        self.queue_process_notification((to, pid), kind, value, subject, &mut fx.deliveries);
    }
}
