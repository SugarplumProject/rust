//! Which notifications a connection wants, and those that one connection sends to all.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol::connection::event_stream::NotificationRecord;
use sugarplum_skylight_protocol::session::{
    NotificationKind, PackagesEnableConnectionOcclusionNotifications,
    PackagesEnableConnectionWindowModificationNotifications, PostBroadcastNotification,
    SetConnectionNotifyInterests, SetGestureEventSubmask, SetNotifications, SetNotificationsReply,
    SetProcessNotifyInterests,
};

use crate::Backings;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::Reason;
use crate::skylight::session::helpers::PARAM_ERR;

/// Kept on every connection of the process, and counted for each of them.
impl Handler for SetProcessNotifyInterests {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let taken =
            cx.server
                .connections
                .change_process_interests(cx.pid, self.operation, &self.kinds);
        let clients: Vec<_> = cx
            .server
            .connections
            .apps()
            .map(|(id, pid, _)| (id, pid))
            .collect();
        for (sibling, _) in clients.into_iter().filter(|&(_, of)| of == cx.pid) {
            cx.server.wake_for_waiting(sibling, cx.pid, cx.fx);
        }
        if !taken {
            let reason = Reason::ProcessInterests(self.operation);
            return Err(reason.with(ReturnCode::CG_INVALID_OPERATION));
        }
        Ok(())
    }
}

/// Kept on the connection.
impl Handler for SetConnectionNotifyInterests {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if let Some(app) = cx.server.connections.app_mut(cx.client)
            && !app.change_connection_interests(&self.kinds)
        {
            return Err(Reason::ConnectionInterests.with(ReturnCode::CG_INVALID_OPERATION));
        }
        cx.server.wake_for_waiting(cx.client, cx.pid, cx.fx);
        Ok(())
    }
}

/// Kept on the connection.
impl Handler for SetGestureEventSubmask {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if let Some(app) = cx.server.connections.app_mut(cx.client) {
            app.gesture_mask = self.mask;
        }
        Ok(())
    }
}

/// Kept on the connection.
impl Handler for PackagesEnableConnectionWindowModificationNotifications {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?.window_modification = self.enable;
        // True until a window of the connection has been modified, which nothing records yet.
        Ok(true)
    }
}

/// Kept on the connection.
impl Handler for PackagesEnableConnectionOcclusionNotifications {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?.occlusion = self.enable;
        // False until a window of the connection has been occluded, which nothing records yet.
        Ok(false)
    }
}

/// Change the notification word of the sender's own application.
impl Handler for SetNotifications {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let Some((owner, _)) = cx.server.connections.application(self.process) else {
            // Not `procNotFound`: to Big Sur a psn nobody registered is one that is not the sender's.
            return Err(Reason::NoProcess(self.process).with(PARAM_ERR));
        };
        if owner != cx.client {
            return Err(Reason::OtherProcess(self.process).with(PARAM_ERR));
        }
        let app = cx.app()?;
        app.notifications = self.apply(app.notifications);
        Ok(SetNotificationsReply {
            status: ReturnCode::SUCCESS,
            bits: app.notifications,
        })
    }
}

/// A notification for every connection, the sender's too. Only the universal owner may post one, of the kinds that are for
/// clients.
impl Handler for PostBroadcastNotification {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let Self { kind, payload } = self;
        if !cx.server.is_universal_owner(cx.client) {
            return Err(Reason::NotUniversalOwner(kind).with(ReturnCode::CG_FAILURE));
        }
        if !NotificationKind::BROADCASTS.contains(&kind) {
            return Err(Reason::NotABroadcast(kind).with(ReturnCode::CG_FAILURE));
        }
        let sequence = cx.server.session.next_notification();
        tracing::debug!(
            cid = cx.client.0,
            kind = kind.0,
            bytes = payload.len(),
            "broadcast"
        );
        let notification = NotificationRecord {
            kind,
            sequence,
            rest: payload,
        };
        cx.server
            .queue_notification(&notification, &mut cx.fx.deliveries);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{ConnectionId, PortKind, ProcessSerialNumber};
    use sugarplum_skylight_protocol::message::Message;
    use sugarplum_skylight_protocol::routine::RequestMessage;
    use sugarplum_skylight_protocol::session::{InterestOperation, ProcessNotificationMask};

    use super::*;
    use crate::WindowServer;
    use crate::skylight::request::tests::{
        NoPixels, ask, call, new_client, reply_payload, retcode, send, sender, server,
    };
    use crate::skylight::session::applications::tests::create_application;

    #[test]
    fn the_notification_word_and_the_interests_are_kept_on_the_connection() {
        let mut server = server();
        let client = new_client(&mut server, 30);
        let app = create_application(30, 0x34034);
        let _ = ask(&mut server, client, sender(30, 2), &app);
        for (set, answered) in [(0xd000, 0xd010), (0x20d000, 0x20d010), (0xc000, 0x20d010)] {
            let request = SetNotifications {
                process: app.process,
                set: ProcessNotificationMask::from_bits_retain(set),
                clear: ProcessNotificationMask::empty(),
            };
            let reply = ask(&mut server, client, sender(30, 3), &request);
            let message = Message::parse(&reply).unwrap();
            assert_eq!(
                u32::from_le_bytes(message.body[12..16].try_into().unwrap()),
                answered
            );
        }
        assert_eq!(
            server.connections.app(client).unwrap().notifications,
            ProcessNotificationMask::from_bits_retain(0x20d010)
        );
        // A process of another connection.
        let other = new_client(&mut server, 31);
        let foreign = SetNotifications {
            process: app.process,
            set: ProcessNotificationMask::from_bits_retain(1),
            clear: ProcessNotificationMask::empty(),
        };
        let reply = ask(&mut server, other, sender(31, 5), &foreign);
        assert_eq!(retcode(&reply), -50);

        let interests = SetConnectionNotifyInterests {
            kinds: vec![sugarplum_skylight_protocol::session::NotificationKind(
                0x388,
            )],
        };
        let reply = ask(&mut server, client, sender(30, 6), &interests);
        assert_eq!(retcode(&reply), 0);
        let process = SetProcessNotifyInterests {
            operation: InterestOperation::REPLACE,
            kinds: vec![sugarplum_skylight_protocol::session::NotificationKind(0xc8)],
        };
        let fx = send(&mut server, client, sender(30, 8), &process);
        // It is answered like its sibling: a bare 36-byte success, which the client waits for.
        let [reply] = &fx.deliveries[..] else {
            panic!("expected the reply, got {:?}", fx.deliveries);
        };
        let reply = reply_payload(reply);
        assert_eq!((reply.len(), retcode(reply)), (36, 0));
        let app = server.connections.app(client).unwrap();
        assert_eq!(app.connection_interests(), interests.kinds);
        assert_eq!(app.process_interests(), Some(&process.kinds[..]));
        let mask = SetGestureEventSubmask {
            mask: sugarplum_skylight_protocol::session::GestureMask::from_bits_retain(
                0x6000_0000_0000_0100,
            ),
        };
        let _ = ask(&mut server, client, sender(30, 7), &mask);
        assert_eq!(
            server.connections.app(client).unwrap().gesture_mask,
            mask.mask
        );
    }

    #[test]
    fn the_notification_word_of_a_process_nobody_registered_is_refused_with_param_err() {
        let mut server = server();
        let client = new_client(&mut server, 30);
        let app = create_application(30, 0x34034);
        let unknown = SetNotifications {
            process: ProcessSerialNumber { high: 0, low: 9 },
            set: ProcessNotificationMask::from_bits_retain(1),
            clear: ProcessNotificationMask::empty(),
        };
        // Before and after the sender has registered its own application.
        let reply = ask(&mut server, client, sender(30, 2), &unknown);
        assert_eq!(retcode(&reply), -50);
        let _ = ask(&mut server, client, sender(30, 3), &app);
        let reply = ask(&mut server, client, sender(30, 4), &unknown);
        assert_eq!(retcode(&reply), -50);
        assert_eq!(
            server.connections.app(client).unwrap().notifications,
            SetNotifications::INITIAL
        );
    }

    #[test]
    fn the_package_notifications_are_switched_by_the_low_byte_of_their_flag() {
        /// Send this request with `flag` as its last word.
        fn switch(
            server: &mut WindowServer<NoPixels>,
            client: ConnectionId,
            request: &impl RequestMessage,
            flag: u32,
        ) {
            let mut payload = request.encode();
            let at = payload.len() - 4;
            payload[at..].copy_from_slice(&flag.to_le_bytes());
            let who = sender(30, 2);
            let reply = call(server, client, who, PortKind::Connection, &payload);
            assert_eq!(retcode(&reply), 0);
        }
        let mut server = server();
        let client = new_client(&mut server, 30);
        let modification =
            PackagesEnableConnectionWindowModificationNotifications { enable: false };
        let occlusion = PackagesEnableConnectionOcclusionNotifications { enable: false };
        let mut occluded = false;
        for (flag, on) in [(1, true), (0x100, false), (0xaaaa_aa01, true), (0, false)] {
            switch(&mut server, client, &modification, flag);
            let app = server.connections.app(client).unwrap();
            assert_eq!((app.window_modification, app.occlusion), (on, occluded));
            switch(&mut server, client, &occlusion, flag);
            occluded = on;
            let app = server.connections.app(client).unwrap();
            assert_eq!((app.window_modification, app.occlusion), (on, occluded));
        }
    }

    #[test]
    fn a_process_notify_interest_is_answered_with_a_status() {
        let mut server = server();
        let client = new_client(&mut server, 30);
        let process = SetProcessNotifyInterests {
            operation: InterestOperation::REPLACE,
            kinds: Vec::new(),
        };
        let fx = send(&mut server, client, sender(30, 9), &process);
        let [reply] = &fx.deliveries[..] else {
            panic!("expected the reply");
        };
        assert_eq!(reply_payload(reply).len(), 36);
    }
}
