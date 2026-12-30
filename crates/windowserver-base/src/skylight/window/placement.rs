//! Where a window is on the desktop, and what it is placed by and with.

use sugarplum_models::{DesktopPoint, DesktopRect, DisplayUuid, ReturnCode, window_to_desktop};
use sugarplum_skylight_protocol::window::{
    AddWindowToWindowMovementGroup, ClearWindowMovementGroup, CopyManagedDisplayForWindow,
    CopyManagedDisplayForWindowReply, GetWindowMovementGroup, GetWindowMovementGroupReply,
    GetWindowSnappingRects2, GetWindowSnappingRects2Reply, GetWindowTransform,
    MoveWindowOnMatchingDisplayChangedSeed, PackagesSetWindowConstraints,
    RemoveWindowFromWindowMovementGroup, SetWindowOriginRelativeToWindow, SetWindowTransform,
    SnapEdges, SnappingRect,
};

use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::Reason;
use crate::skylight::window::handler::{WindowHandler, on_window, stored};
use crate::skylight::window::helpers::window_transform;
use crate::{Backings, SizeConstraints, Window, WindowKey, WindowTransform};

/// For any window of any process. A window that does not exist has the displays and no frame, as on Big Sur.
impl Handler for GetWindowSnappingRects2 {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let snap = |rect| SnappingRect {
            rect,
            edges: SnapEdges::all(),
        };
        let rects = cx.server.snapping_rects(self.window);
        let rects = rects.into_iter().flatten().map(snap).collect();
        let desktop = cx.server.desktop();
        let display = DesktopRect::new(0, 0, desktop.width, desktop.height);
        let bounds = cx.server.find_window(self.window).map(Window::rect);
        Ok(GetWindowSnappingRects2Reply::new(
            &self,
            rects,
            vec![display],
            bounds,
        ))
    }
}

impl WindowHandler for GetWindowTransform {
    on_window!(Read, Answered);

    fn for_menu_bar<B: Backings>(&self, _: &Cx<'_, B>) -> Option<Answer<Self>> {
        // The bar starts at the desktop's origin.
        Some(Ok(window_transform(*self, None)))
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(window_transform(self, cx.server.window(key)))
    }
}

impl WindowHandler for SetWindowTransform {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let transform = WindowTransform {
            options: self.options,
            transform: self.transform,
        };
        let set = cx
            .server
            .scene
            .set_window_transform(key, self.placement, transform);
        match set {
            Ok(changed) => cx.fx.redraw |= changed,
            // Big Sur logs it too, and answers nothing.
            Err(error) => peer_warn!(
                cx.server,
                cx.client,
                "window transform",
                cid = cx.client.0,
                pid = cx.pid.0,
                wid = self.window.0,
                matrix = ?self.transform.to_array(),
                %error,
                "window transform refused"
            ),
        }
        Ok(())
    }
}

/// For any window of any process, and with status 1001 for one that does not exist.
impl Handler for GetWindowMovementGroup {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let Some(key) = cx.server.find_window(self.window).map(Window::key) else {
            return Err(Reason::NoWindow(self.window).with(ReturnCode::CG_ILLEGAL_ARGUMENT));
        };
        let members = cx.server.scene.movement_group(key);
        Ok(GetWindowMovementGroupReply {
            windows: members.iter().map(|&(_, wid)| wid).collect(),
        })
    }
}

/// The status is 0 whether anything happened or not, as on Big Sur.
impl Handler for AddWindowToWindowMovementGroup {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server
            .add_to_movement_group(cx.client, cx.pid, self.parent, self.window);
        Ok(())
    }
}

/// As for [`AddWindowToWindowMovementGroup`], the status is always 0.
impl Handler for RemoveWindowFromWindowMovementGroup {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server
            .remove_from_movement_group(cx.client, cx.pid, self.parent, self.window);
        Ok(())
    }
}

/// As for [`AddWindowToWindowMovementGroup`], the status is always 0.
impl Handler for ClearWindowMovementGroup {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server
            .clear_movement_group(cx.client, cx.pid, self.window);
        Ok(())
    }
}

/// Provisional: all ones in 2 of 2 replies, which reads as "no managed display".
impl WindowHandler for CopyManagedDisplayForWindow {
    on_window!(Read, Provisional);

    fn handle<B: Backings>(self, _: WindowKey, _: &mut Cx<'_, B>) -> Answer<Self> {
        let display = DisplayUuid::from_bytes([0xff; 16]);
        Ok(CopyManagedDisplayForWindowReply { display })
    }
}

impl WindowHandler for MoveWindowOnMatchingDisplayChangedSeed {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        // A seed that is not the current one is of a display configuration that the client has not caught up with.
        let config = cx.server.display();
        let seeds = cx.server.display_description.seeds(config);
        if self.seed == seeds.changed {
            cx.server.move_window(key, self.origin, cx.fx);
            cx.server.tell_clients(cx.fx);
        }
        Ok(())
    }
}

/// The other window may be of any process. The place is rounded to whole points, as every window of this server is at one, and a
/// place that is no point of the desktop, such as one with a NaN, changes nothing.
///
/// On Big Sur the sender may attach its window to any other. Here, as in [`AddWindowToWindowMovementGroup`], it may only do so
/// if it may change both.
impl WindowHandler for SetWindowOriginRelativeToWindow {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let reference = cx.server.find_window(self.reference);
        let from = reference.map_or_else(DesktopPoint::zero, |win| win.rect().origin);
        let to_desktop = window_to_desktop(from).cast::<f64>();
        let place = to_desktop.transform_point(self.offset.to_f64());
        let Some(origin) = place.round().try_cast() else {
            return Err(Reason::OriginOffDesktop(self.window).with(ReturnCode::CG_ILLEGAL_ARGUMENT));
        };
        cx.server.move_window(key, origin, cx.fx);
        if self.attach.0 {
            cx.server
                .add_to_movement_group(cx.client, cx.pid, self.reference, self.window);
        }
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}

stored! {
    PackagesSetWindowConstraints => |held, sent| held.constraints = SizeConstraints {
        min: sent.min,
        max: sent.max,
        size: sent.size,
    };
}
