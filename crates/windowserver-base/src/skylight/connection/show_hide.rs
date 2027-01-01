//! Show and hide requests between processes.

use sugarplum_models::{ReturnCode, ShowHideOperation};
use sugarplum_skylight_protocol::connection::{
    AppShowHideOp, CompleteServiceReq, DequeueHideOrShowServiceReq,
    DequeueHideOrShowServiceReqReply,
};

use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::Reason;
use crate::{Backings, ServiceRequest};

/// The app has ordered its windows out or in. Only now it counts as hidden or shown, and when the front app is hidden, another
/// one comes to the front. The number says which of the two it was, as on Big Sur.
impl Handler for CompleteServiceReq {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let app = cx.app()?;
        if self.result != 0 || app.application.is_none() {
            tracing::debug!(
                id = self.id.0,
                result = self.result,
                "show or hide request not done"
            );
        } else if self.id.hides() {
            cx.server.app_hidden(cx.client, cx.pid, cx.fx);
            cx.server.tell_clients(cx.fx);
        } else {
            app.hidden = false;
        }
        Ok(())
    }
}

/// Ask the app that the request names to show or to hide itself, and tell it, so that it takes the request with
/// `DequeueHideOrShowServiceReq`. The app orders its windows out or in itself.
impl Handler for AppShowHideOp {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let psn = self.process;
        // Asked for: 2 to hide, 3 and 7 to show, 4 to hide the others and 6 to show all, as 3 does for psn 0:0. The target
        // gets 2 to hide and 3 to show. Big Sur answers 5 and any other number with 0 and does nothing. Ours does that for 4
        // and 6 too, which it can't carry out yet.
        let op = match self.operation {
            ShowHideOperation::HIDE => ShowHideOperation::HIDE,
            ShowHideOperation::SHOW | ShowHideOperation(7) => ShowHideOperation::SHOW,
            other => {
                tracing::debug!(op = other.0, psn = %psn, "show or hide operation ignored");
                return Ok(());
            }
        };
        let Some(target) = cx.server.connections.application(psn) else {
            // Not a refusal: Big Sur answers 0 too for a process that does not exist.
            peer_warn!(cx.server, cx.client, "show or hide request for an unknown process", op = self.operation.0, psn = %psn, "AppShowHideOp for an unknown process");
            return Ok(());
        };
        let connections = &mut cx.server.connections;
        let asked = Some(ServiceRequest { op, waits: true });
        let latest = connections
            .app(target.0)
            .and_then(|app| app.service_request);
        if latest == asked {
            return Ok(());
        }
        if !connections.is_regular(target.1) {
            let op = self.operation;
            return Err(Reason::ShowHideType { op, psn }.with(ReturnCode::PROC_NOT_FOUND));
        }
        if op == ShowHideOperation::HIDE && !connections.another_is_visible(target.1) {
            return Err(Reason::LastVisibleApp(psn).with(ReturnCode::PROC_NOT_FOUND));
        }
        if let Some(app) = connections.app_mut(target.0) {
            app.service_request = asked;
        }
        cx.server
            .queue_show_or_hide(target, op, psn, &mut cx.fx.deliveries);
        Ok(())
    }
}

/// Take the latest show or hide request. If it was taken already it comes again, with a new number.
impl Handler for DequeueHideOrShowServiceReq {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let app = cx.app()?;
        let Some(process) = app.application.as_ref().map(|registered| registered.psn) else {
            return Err(Reason::NoApplication.with(ReturnCode::PROC_NOT_FOUND));
        };
        // Big Sur answers 0 before the first request.
        let mut operation = ShowHideOperation(0);
        if let Some(latest) = &mut app.service_request {
            latest.waits = false;
            operation = latest.op;
        }
        Ok(DequeueHideOrShowServiceReqReply {
            operation,
            id: cx.server.connections.number_service_request(operation),
            process,
        })
    }
}
