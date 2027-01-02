//! The application a client registers, the front process and the universal owner.

use std::time::Duration;

use sugarplum_models::{ProcessSerialNumber, ReturnCode};
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::session::{
    CreateApplication, EventAppUnresponsiveStatus, EventAppUnresponsiveStatusReply,
    GetNextToFrontProcess, GetNextToFrontProcessReply, SetFrontProcess, SetLastDeactivated,
    SetUniversalOwner, UnresponsiveFlags,
};

use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::Reason;
use crate::skylight::session::helpers::{PARAM_ERR, PROC_NOT_FOUND};
use crate::{Application, Backings};

/// Record the application a client registers. The stub refuses a pid that is not the connection's.
///
/// The psn is the client's choice: LaunchServices hands them out, and nothing in the request shows which it gave to the client
/// (in the four recordings it is `0:N*0x1001`, with N counting up by one for each application that registers). So the first
/// one to register a psn has it, as on Big Sur, which only refuses one that LaunchServices keeps for another pid. This
/// server doesn't know those.
impl Handler for CreateApplication {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let reserved =
            self.process.high == 0 && self.process.low <= ProcessSerialNumber::CURRENT_PROCESS.low;
        if self.pid != cx.pid {
            let (pid, psn) = (self.pid, self.process);
            let reason = Reason::ApplicationOfOtherPid { pid, psn };
            return Err(reason.with(MigError::BadArguments));
        }
        if self.process == ProcessSerialNumber::default() {
            return Err(Reason::ReservedProcess(self.process).with(ReturnCode::MEM_FULL_ERR));
        }
        if reserved {
            return Err(Reason::ReservedProcess(self.process).with(MigError::BadArguments));
        }
        if cx.server.connections.application(self.process).is_some() {
            return Err(Reason::TakenProcess(self.process).with(PARAM_ERR));
        }
        let pid = cx.pid;
        let app = cx.app()?;
        tracing::info!(pid = pid.0, psn = %self.process, name = %self.name, "Mach application");
        app.application = Some(Application {
            psn: self.process,
            name: self.name.to_string(),
        });
        cx.server.ask_app_type(self.process, cx.fx);
        Ok(())
    }
}

/// Make a registered process the front process. `kCurrentProcess` names the sender.
impl Handler for SetFrontProcess {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let target = if self.process == ProcessSerialNumber::CURRENT_PROCESS {
            cx.pid
        } else {
            let Some((_, target)) = cx.server.connections.application(self.process) else {
                // `procNotFound` is the Carbon status for a psn nobody registered, not a MIG error.
                return Err(Reason::NoFrontProcess(self.process).with(PROC_NOT_FOUND));
            };
            target
        };
        if !cx.server.can_be_front(target) {
            cx.server.refuse_front(target, cx.fx);
            return Err(Reason::BackgroundOnly(self.process).with(ReturnCode::APP_IS_DAEMON));
        }
        cx.server
            .request_activation(cx.pid, target, self.options, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}

/// An app gives up being active. Another one comes to the front by messages of its own. Big Sur's server keeps the number, but
/// nothing was found there that reads it.
impl Handler for SetLastDeactivated {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        tracing::debug!(pid = cx.pid.0, psn = %self.process, "app deactivated");
        Ok(())
    }
}

/// While an app that is not a regular one is in front, the owner of the menu bar. Otherwise the regular app that was in front last
/// of those that are still connected and registered: one that never was is not in the list. Big Sur goes through
/// LaunchServices' list instead (`_XGetNextToFrontProcess`, 0x7fff24da5721). Hidden apps are left out, as there.
impl Handler for GetNextToFrontProcess {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let process = cx.server.next_to_front();
        Ok(GetNextToFrontProcessReply {
            process: process.unwrap_or_default(),
        })
    }
}

/// Being the universal owner lets a connection broadcast and change the windows of every app. Apple's server also wants an
/// entitlement, which this one cannot see: the first connection that asks is the universal owner.
impl Handler for SetUniversalOwner {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if !cx.server.claim_universal_owner(cx.client) {
            return Err(Reason::UniversalOwnerTaken.with(ReturnCode::CG_FAILURE));
        }
        Ok(())
    }
}

/// Every app that is connected takes its events, as far as this server knows. Status 1001 for a process that has
/// registered no application.
impl Handler for EventAppUnresponsiveStatus {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if cx.server.connections.application(self.process).is_none() {
            return Err(Reason::NoProcess(self.process).with(ReturnCode::CG_ILLEGAL_ARGUMENT));
        }
        Ok(EventAppUnresponsiveStatusReply::new(
            Duration::ZERO,
            UnresponsiveFlags::empty(),
        ))
    }
}

#[cfg(test)]
pub(super) mod tests {
    use sugarplum_ipc::relay::ToRelay;
    use sugarplum_models::{ConnectionId, FrontOptions, Pid, PortHandle, WindowId};
    use sugarplum_skylight_protocol::session::{AuditSessionId, ProcessNotificationMask};

    use super::*;
    use crate::ToClient;
    use crate::skylight::request::tests::{
        ask, code, new_client, reply_payload, retcode, send, sender, server,
    };

    pub(crate) fn create_application(pid: u32, low: u32) -> CreateApplication {
        CreateApplication {
            process: ProcessSerialNumber { high: 0, low },
            pid: Pid(pid),
            name: "Calculator".into(),
            session: AuditSessionId(0x186a6),
            unknown_44: 0x2030,
            unknown_48: 3,
            for_other: false,
            connection: ConnectionId(0),
            notifications: ProcessNotificationMask::from_bits_retain(0x10),
        }
    }

    #[test]
    fn a_registered_application_can_be_made_the_front_process() {
        let mut server = server();
        let client = new_client(&mut server, 30);
        let other = new_client(&mut server, 31);
        let app = create_application(30, 0x34034);
        let reply = ask(&mut server, client, sender(30, 2), &app);
        assert_eq!(retcode(&reply), 0);
        assert_eq!(
            server
                .connections
                .app(client)
                .unwrap()
                .application
                .as_ref()
                .unwrap()
                .name,
            "Calculator"
        );
        // It cannot register the same number again, and another process neither that nor a pid that is not its own.
        let reply = ask(&mut server, client, sender(30, 3), &app);
        assert_eq!(retcode(&reply), -50, "paramErr");
        let again = create_application(31, 0x34034);
        let reply = ask(&mut server, other, sender(31, 2), &again);
        assert_eq!(retcode(&reply), -50, "paramErr");
        let wrong = create_application(99, 0x35035);
        let reply = ask(&mut server, other, sender(31, 3), &wrong);
        assert_eq!(retcode(&reply), code(MigError::BadArguments));

        assert_eq!(server.active_pid(), None);
        let front = SetFrontProcess {
            process: app.process,
            options: FrontOptions::empty(),
            window: WindowId::NONE,
        };
        let fx = send(&mut server, client, sender(30, 4), &front);
        // The activation is queued for the app as an event, and its event port is woken, ahead of the reply.
        assert!(matches!(
            fx.deliveries[0].message,
            ToClient::Relay(ToRelay::Wake {
                port: PortHandle(3)
            })
        ));
        assert!(!server.app_connection(client).unwrap().events.is_empty());
        assert_eq!(retcode(reply_payload(fx.deliveries.last().unwrap())), 0);
        assert_eq!(server.active_pid(), Some(Pid(30)));
        // An unknown number is refused, and kCurrentProcess names the sender.
        let unknown = SetFrontProcess {
            process: ProcessSerialNumber { high: 0, low: 7 },
            ..front
        };
        let reply = ask(&mut server, client, sender(30, 5), &unknown);
        assert_eq!(
            (reply.len(), retcode(&reply)),
            (36, -600),
            "procNotFound, a Carbon status"
        );
        let current = SetFrontProcess {
            process: ProcessSerialNumber::CURRENT_PROCESS,
            ..front
        };
        let _ = send(&mut server, other, sender(31, 6), &current);
        assert_eq!(server.active_pid(), Some(Pid(31)));
    }
}
