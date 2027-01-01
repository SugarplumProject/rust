//! Which window is in front, by its level, its place in the stack and its ordering group, and which app has the keyboard as a
//! result.

use std::collections::BTreeSet;

use sugarplum_models::{
    AppType, FrontOptions, GroupOrdering, OrderPlace, Pid, WindowId, WindowLevel,
};

use crate::{Backings, Event, Outgoing, WindowKey, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// Make `target` the front app, as the process `pid` asked. Nothing happens if it is not connected.
    pub(crate) fn request_activation(
        &mut self,
        pid: Pid,
        target: Pid,
        options: FrontOptions,
        fx: &mut Outgoing,
    ) {
        if target == Pid::default() {
            return;
        }
        if self.connections.client_for(target).is_none() {
            tracing::info!(
                requester = pid.0,
                target = target.0,
                options = options.bits(),
                "activation request dropped: target not connected"
            );
            return;
        }
        // Big Sur leaves raising to the app's own `SLSOrderFrontConditionally`, except
        // perhaps with the all-windows option.
        let raised = if options.contains(FrontOptions::ALL_WINDOWS) {
            self.scene.raise_all_of(target)
        } else {
            0
        };
        let activated = self.activate(target, fx);
        // An app that turned into a regular one while it is in front asks for the front once more, and gets the menu bar. Big Sur
        // looks up the type at each request. One that changes the front app leads to a report of it, with which the relay looks.
        if !activated && let Some(psn) = self.connections.psn_of(target) {
            self.ask_app_type(psn, fx);
        }
        tracing::info!(
            requester = pid.0,
            target = target.0,
            options = options.bits(),
            windows = raised,
            activated,
            "activation requested"
        );
        fx.redraw |= raised > 0 || activated;
    }

    /// Carry out the click activation that waits for the window's owner, if there is one.
    pub(crate) fn complete_pending_click(&mut self, key: WindowKey, fx: &mut Outgoing) {
        let (pid, wid) = key;
        if self.focus.take_pending_click_on(key) {
            tracing::debug!(
                pid = pid.0,
                wid = wid.0,
                "deferred ordering completes the click"
            );
            fx.redraw |= self.complete_click(key, fx);
        } else {
            tracing::debug!(
                pid = pid.0,
                wid = wid.0,
                "deferred ordering without a pending click"
            );
        }
    }

    /// Order a window alone: in, at a place among the others of its level, or out. Ordering the front app's front window out
    /// can make another app the front one ([`Self::pass_focus_on`]).
    pub(crate) fn order_window(
        &mut self,
        key: WindowKey,
        place: OrderPlace,
        relative_to: WindowId,
        fx: &mut Outgoing,
    ) {
        self.order_windows([(key, place, relative_to)], fx);
    }

    /// Order windows one after another, each as [`Self::order_window`] does, but look at the focus only once all are in their
    /// places. So a window that takes the place of the front window, in either order, leaves the app in front.
    pub(crate) fn order_windows(
        &mut self,
        orders: impl IntoIterator<Item = (WindowKey, OrderPlace, WindowId)>,
        fx: &mut Outgoing,
    ) {
        let front = self.active_front_window();
        let mut left = BTreeSet::new();
        for (key, place, relative_to) in orders {
            if !self.scene.order(key, place, relative_to) {
                continue;
            }
            fx.redraw = true;
            if place == OrderPlace::Out {
                left.insert(key);
            } else {
                left.remove(&key);
            }
        }
        for key in &left {
            self.focus.forget_window(*key);
        }
        self.pass_focus_on(front.is_some_and(|key| left.contains(&key)), fx);
    }

    /// Order a window with the windows attached under it. Out orders them all out. Any other place
    /// puts the window where a single order would, then each attached window that is ordered in
    /// directly above or below its parent, keeping group order; one that is ordered out stays out. An
    /// attached window of another level stays in it, at the end nearest to its parent.
    pub(crate) fn order_group(
        &mut self,
        key: WindowKey,
        place: OrderPlace,
        relative_to: WindowId,
        fx: &mut Outgoing,
    ) {
        self.order_window(key, place, relative_to, fx);
        if place == OrderPlace::Out {
            // Each on its own: any of them may be the front window, whose order-out passes the focus on.
            for member in self.scene.descendants(key) {
                self.order_window(member, OrderPlace::Out, WindowId::NONE, fx);
            }
        } else {
            self.scene.place_attached(key);
        }
    }

    /// Set a window's own level, which is not the one it is stacked at if it has a [system level](Self::set_system_level). A
    /// status item keeps its level.
    pub(crate) fn set_window_level(
        &mut self,
        key: WindowKey,
        level: WindowLevel,
        fx: &mut Outgoing,
    ) {
        let (pid, wid) = key;
        if !self.scene.contains(key) {
            return;
        }
        fx.redraw = true;
        let level = if self.status_items.contains(key) {
            WindowLevel::STATUS
        } else {
            level
        };
        self.scene.set_own_level(key, level);
        tracing::info!(
            pid = pid.0,
            wid = wid.0,
            level = i32::from(level),
            "window level set"
        );
    }

    /// Give a window a system level, which counts instead of its own level from now on.
    /// [`Window::own_level`](crate::Window::own_level) stays what it was.
    pub(crate) fn set_system_level(
        &mut self,
        key: WindowKey,
        level: WindowLevel,
        fx: &mut Outgoing,
    ) {
        if !self.scene.contains(key) {
            return;
        }
        fx.redraw = true;
        self.scene.set_system_level(key, level);
        tracing::info!(
            pid = key.0.0,
            wid = key.1.0,
            level = i32::from(level),
            "window system level set"
        );
    }

    /// Attach a window to another of the same process and connection, instead of the one it is attached to. Nothing changes if
    /// there is no such window, or if it is attached to this one itself.
    pub(crate) fn add_to_ordering_group(
        &mut self,
        key: WindowKey,
        parent: WindowId,
        ordering: GroupOrdering,
    ) {
        let (pid, wid) = key;
        let attached = self.scene.attach((pid, parent), key, ordering);
        tracing::debug!(
            pid = pid.0,
            parent = parent.0,
            child = wid.0,
            ordering = i32::from(ordering),
            attached,
            "ordering group add"
        );
    }

    /// Detach a window from the one it is attached to. Those attached to it stay with it.
    pub(crate) fn remove_from_ordering_group(&mut self, key: WindowKey) {
        let (pid, wid) = key;
        self.scene.detach(key);
        tracing::debug!(pid = pid.0, wid = wid.0, "ordering group remove");
    }

    /// The active app's topmost window that can take the keyboard, if no window of another regular app is above it. One of an app
    /// that is not a regular one can be, because it does not bring that app to the front.
    pub(crate) fn active_front_window(&self) -> Option<WindowKey> {
        let active = self.focus.active()?;
        self.front_window_of(|pid| pid == active || self.connections.is_regular(pid))
            .filter(|key| key.0 == active)
    }

    /// Make an app the front app, which has the keyboard and, if it is a regular one, the menu bar. `false` if it was already, or
    /// if it [can't be](Self::can_be_front).
    pub(crate) fn activate(&mut self, pid: Pid, fx: &mut Outgoing) -> bool {
        if !self.can_be_front(pid) {
            self.refuse_front(pid, fx);
            return false;
        }
        let Some(previous) = self.focus.activate(pid) else {
            return false;
        };
        // The relay gives it the type back. If it can't, or another app is in front by then, it says so.
        if self.connections.app_type(pid) == Some(AppType::Dormant) {
            self.connections.set_app_type(pid, AppType::Regular);
        }
        tracing::info!(pid = pid.0, ?previous, "app activated");
        self.key_focus_front_changed(fx);
        // The bar follows the front app, but stays with its owner while a UI element is in front.
        if self.connections.is_regular(pid) {
            self.give_menu_bar(Some(pid), fx);
        }
        let told = previous.map(|previous| (previous, false));
        for (pid, active) in told.into_iter().chain([(pid, true)]) {
            if let Some(to) = self.connections.client_for(pid) {
                fx.events.push(Event::AppActivation { to, pid, active });
            }
        }
        true
    }

    /// After the active app's front window (see [`Self::active_front_window`]) left the screen, by being
    /// ordered out or released: activate the [next app](Self::next_front_app), unless another window of the active app is the
    /// front window now. If there is no next app, the active one stays.
    /// AppKit can close its last document without disconnecting. Whichever of the order-out and the
    /// release comes first does it, and the other finds the window no longer front.
    pub(crate) fn pass_focus_on(&mut self, was_front: bool, fx: &mut Outgoing) {
        let Some(active) = self.focus.active().filter(|_| was_front) else {
            return;
        };
        if self.active_front_window().is_some() {
            return;
        }
        let was_regular = self.connections.is_regular(active);
        if let Some(next) = self.next_front_app(was_regular, false) {
            self.activate(next, fx);
        }
    }
}
