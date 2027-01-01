//! What kind of app a process is, and so which apps can own the menu bar.
//!
//! LaunchServices knows the types, and Apple's server asks it whenever it needs one. The relay does that for this one
//! ([`ServerMessage::MachAppType`]), and says when a type changed.

use sugarplum_ipc::ServerMessage;
use sugarplum_models::{AppType, ConnectionId, Pid, ProcessSerialNumber};

use crate::{Backings, Outgoing, Window, WindowKey, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// Ask the relay for the type of an app, if there is a relay. One that comes later is asked for all
    /// ([`Self::ask_app_types`]).
    pub(crate) fn ask_app_type(&self, psn: ProcessSerialNumber, fx: &mut Outgoing) {
        if let Some(relay) = self.front_reports.relay() {
            fx.send(relay, ServerMessage::MachAppType { psn });
        }
    }

    /// Ask the relay, which has just come, for the types of all apps.
    pub(crate) fn ask_app_types(&self, fx: &mut Outgoing) {
        for (_, _, app) in self.connections.apps() {
            if let Some(application) = &app.application {
                self.ask_app_type(application.psn, fx);
            }
        }
    }

    /// The relay says what kind of app one is. An app in front that is a regular one takes the menu bar, and one that is none
    /// loses it. A UI element stays in front: on Big Sur too it is up to the app to ask for another. A background-only app does
    /// not if there is another (`_fixBadForegroundProcess`, 0x7fff24bf4f99).
    pub(crate) fn app_type_reported(
        &mut self,
        client: ConnectionId,
        psn: ProcessSerialNumber,
        app_type: AppType,
    ) -> Outgoing {
        let mut fx = Outgoing::default();
        if self.front_reports.relay() != Some(client) {
            peer_warn!(self, client, "app type", cid = client.0, %psn, "an app type from a client that is not the relay");
            return fx;
        }
        let Some((_, pid)) = self.connections.application(psn) else {
            tracing::debug!(%psn, ?app_type, "the type of an app that is gone");
            return fx;
        };
        let is_front = self.focus.active() == Some(pid);
        if is_front && app_type == AppType::Dormant && self.front_reports.awaits(pid) {
            tracing::debug!(pid = pid.0, %psn, "the app was dormant before it came to the front");
            return fx;
        }
        if self.connections.set_app_type(pid, app_type) {
            tracing::info!(pid = pid.0, %psn, ?app_type, "app type");
        } else {
            tracing::debug!(pid = pid.0, %psn, ?app_type, "app type, as before");
        }
        if self.connections.is_regular(pid) {
            if is_front {
                self.give_menu_bar(Some(pid), &mut fx);
            }
        } else {
            // Its bar goes from the screen too, also if the next owner has none yet or if it was only shown until then.
            let shown = self.menu_bars.shown().map(|(client, _)| client);
            let shown = shown.filter(|&client| self.connections.pid_of(client) == Some(pid));
            if let Some(client) = shown {
                self.menu_bars.hide(client);
                fx.redraw = true;
            }
            if self.menu_bar_app() == Some(pid) {
                self.give_menu_bar(self.next_menu_bar_app(), &mut fx);
            } else if shown.is_some() {
                self.layout_status(None, &mut fx);
            }
            let can_stay =
                app_type == AppType::UiElement || !self.connections.another_is_visible(pid);
            if is_front && !can_stay {
                self.bring_another_forward(pid, &mut fx);
            }
        }
        let was_refused = self.front_reports.take_refused(pid, self.focus.active());
        if was_refused && self.can_be_front(pid) {
            fx.redraw |= self.activate(pid, &mut fx);
        }
        self.tell_clients(&mut fx);
        fx
    }

    /// Leave a background-only app behind. Big Sur looks its type up now. Here it can have changed a moment ago, so the relay is
    /// asked, and the app comes to the front if it has another type and the front app is still the same.
    pub(crate) fn refuse_front(&mut self, pid: Pid, fx: &mut Outgoing) {
        tracing::info!(pid = pid.0, "a background-only app stays behind");
        self.front_reports.note_refused(pid, self.focus.active());
        if let Some(psn) = self.connections.psn_of(pid) {
            self.ask_app_type(psn, fx);
        }
    }

    /// Whether an app is the front app or can come to the front: a background-only one can't while another app is visible
    /// (`IsFrontable`, 0x7fff24b3614d, and `SetFrontProcessInternal`, 0x7fff24b348cf).
    pub(crate) fn can_be_front(&self, pid: Pid) -> bool {
        self.focus.active() == Some(pid)
            || self.connections.app_type(pid) != Some(AppType::BackgroundOnly)
            || !self.connections.another_is_visible(pid)
    }

    /// Give the menu bar to an app, or to none.
    pub(crate) fn give_menu_bar(&mut self, app: Option<Pid>, fx: &mut Outgoing) {
        let owner = app.and_then(|pid| self.connections.client_for(pid));
        if self.menu_bars.set_owner(owner) {
            tracing::debug!(
                pid = app.map(|pid| pid.0),
                cid = owner.map(|client| client.0),
                "menu bar owner"
            );
            // The owner's record decides how much of the bar the status items get.
            self.layout_status(None, fx);
            fx.redraw = true;
        }
    }

    /// The app that owns the menu bar, if it is connected.
    fn menu_bar_app(&self) -> Option<Pid> {
        self.connections.pid_of(self.menu_bars.owner()?)
    }

    /// The app that gets the menu bar when its owner can't have it any more: the front app or, if that is no regular one, the
    /// regular app that was in front last. One that never was in front needs a window.
    pub(crate) fn next_menu_bar_app(&self) -> Option<Pid> {
        let front = self.focus.active();
        front
            .filter(|&pid| self.connections.is_regular(pid))
            .or_else(|| self.last_regular_app())
            .or_else(|| self.front_regular_app())
    }

    /// The app that comes to the front when the one there leaves it (`_BringNextApplicationToFrontInternal`, 0x7fff24b353e1).
    ///
    /// After an app that was not `was_regular` it is the owner of the menu bar. After a regular one, or if nobody owns the bar, it
    /// is the regular app with the topmost window. If there is none, an app whose process is `gone` is followed by the regular
    /// app that was in front before it, with or without a window.
    pub(crate) fn next_front_app(&self, was_regular: bool, gone: bool) -> Option<Pid> {
        let owner = self.menu_bar_app().filter(|_| !was_regular);
        owner
            .or_else(|| self.front_regular_app())
            .or_else(|| self.last_regular_app().filter(|_| gone))
    }

    /// The app that `GetNextToFrontProcess` names, of those that registered an application.
    pub(crate) fn next_to_front(&self) -> Option<ProcessSerialNumber> {
        let front = self.focus.active();
        front
            .filter(|&pid| !self.connections.is_regular(pid))
            .and_then(|_| self.connections.psn_of(self.menu_bar_app()?))
            .or_else(|| {
                let behind = self.focus.behind_front();
                let mut regular = behind.filter(|&pid| {
                    self.connections.is_regular(pid) && !self.connections.is_hidden(pid)
                });
                regular.find_map(|pid| self.connections.psn_of(pid))
            })
    }

    /// The regular app with the topmost window that can take the keyboard.
    pub(crate) fn front_regular_app(&self) -> Option<Pid> {
        let front = self.front_window_of(|pid| self.connections.is_regular(pid));
        front.map(|(pid, _)| pid)
    }

    /// The topmost window that can take the keyboard, of the apps that `counts` takes.
    pub(crate) fn front_window_of(&self, counts: impl Fn(Pid) -> bool) -> Option<WindowKey> {
        self.visible_windows()
            .rev()
            .find(|win| win.is_focusable() && counts(win.pid()))
            .map(Window::key)
    }

    /// The regular app that was in front last, not counting the one that is now. One that is hidden only if all are.
    fn last_regular_app(&self) -> Option<Pid> {
        self.regular_app_behind(None)
    }

    /// The same, but never `except`.
    fn regular_app_behind(&self, except: Option<Pid>) -> Option<Pid> {
        let behind = || {
            let behind = self.focus.behind_front();
            behind.filter(move |&pid| Some(pid) != except && self.connections.is_regular(pid))
        };
        let visible = behind().find(|&pid| !self.connections.is_hidden(pid));
        visible.or_else(|| behind().next())
    }

    /// An app said that it has hidden itself. If it is the visible regular app that was in front last, another one comes to the
    /// front, whatever the order of the windows is: the one with the topmost window or, if none has one, the one that was in
    /// front before (`_XCompleteServiceReq`, 0x7fff24da46d7, and `bringNextProcessToFront`, 0x7fff24b35b4c).
    pub(crate) fn app_hidden(&mut self, client: ConnectionId, pid: Pid, fx: &mut Outgoing) {
        if self.connections.is_hidden(pid) {
            return;
        }
        let front = self.focus.active();
        let front = front.filter(|&pid| self.connections.is_regular(pid));
        let was_front = front.or_else(|| self.last_regular_app()) == Some(pid);
        if let Some(app) = self.connections.app_mut(client) {
            app.hidden = true;
        }
        tracing::info!(pid = pid.0, was_front, "app hidden");
        if was_front {
            self.bring_another_forward(pid, fx);
        }
    }

    /// Make a regular app other than `pid` the front app: the one with the topmost window or, if none has one, the one that was in
    /// front last. Nothing happens if there is none.
    fn bring_another_forward(&mut self, pid: Pid, fx: &mut Outgoing) {
        let with_window =
            self.front_window_of(|other| other != pid && self.connections.is_regular(other));
        let next = with_window.map(|(pid, _)| pid);
        if let Some(next) = next.or_else(|| self.regular_app_behind(Some(pid))) {
            fx.redraw |= self.activate(next, fx);
        }
    }
}
