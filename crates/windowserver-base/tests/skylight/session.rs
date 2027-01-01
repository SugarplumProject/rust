//! The session-level routines.

use sugarplum_models::{
    ConnectionId, DesktopSize, FrontOptions, GroupId, Pid, PortKind, ProcessSerialNumber, UserId,
    WindowId,
};
use sugarplum_skylight_protocol::message::Message;
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::session::SessionUser;
use sugarplum_windowserver_base::{Config, WindowServer};

use crate::support::{
    SharedMemory, ask, client_with_window, connect, reply, retcode, send, server, status, word,
};

#[test]
fn the_session_dictionary_is_built_from_the_servers_user_and_the_requests_ids() {
    use sugarplum_skylight_protocol::formats::plist::{PropertyList, Value};
    use sugarplum_skylight_protocol::session::{AuditSessionId, CopySessionClientDictionary};
    let server = |long_name: &str| {
        let config = Config {
            desktop: DesktopSize::new(1280, 800),
            scale: sugarplum_models::DisplayScale::new(1),
            hotkeys: false,
        };
        let user = SessionUser {
            gid: GroupId(20),
            short_name: "tester".into(),
            long_name: long_name.into(),
        };
        WindowServer::new(config, user, SharedMemory::default())
    };
    let ask = |server: &mut WindowServer<SharedMemory>| {
        let socket = server.connect(None).unwrap();
        let request = CopySessionClientDictionary {
            session: AuditSessionId(100_006),
            user: UserId(501),
            unknown_40: 0,
        };
        let answer = reply(&send(
            server,
            socket,
            1300,
            1,
            PortKind::Session,
            &RequestMessage::encode(&request),
        ));
        let message = Message::parse(&answer).unwrap();
        let plist = message.region(0).unwrap();
        assert_eq!(
            u32::from_le_bytes(message.body[8..12].try_into().unwrap()) as usize,
            plist.len()
        );
        let plist = PropertyList::from(plist.to_vec());
        plist.read().unwrap().into_dictionary().unwrap()
    };
    let entries = ask(&mut server("Test User"));
    let int = |number: i64| Value::from(number);
    let text = |text: &str| Value::String(text.into());
    let expected = [
        ("kCGSSessionOnConsoleKey", Value::Boolean(true)),
        ("kCGSSessionIDKey", int(257)),
        ("kSCSecuritySessionID", int(100_006)),
        ("kCGSSessionAuditIDKey", int(100_006)),
        ("kCGSSessionUserIDKey", int(501)),
        ("kCGSSessionGroupIDKey", int(20)),
        ("kCGSSessionUserNameKey", text("tester")),
        ("kCGSessionLongUserNameKey", text("Test User")),
        ("kCGSessionLoginDoneKey", Value::Boolean(true)),
        ("kCGSSessionSystemSafeBoot", Value::Boolean(false)),
        ("kCGSSessionLoginwindowSafeLogin", Value::Boolean(false)),
    ];
    assert_eq!(entries.len(), expected.len());
    for ((key, value), (expected_key, expected_value)) in entries.iter().zip(expected) {
        assert_eq!((key.as_str(), value), (expected_key, &expected_value));
    }
    // With no full name the long name is the short one.
    let entries = ask(&mut server(""));
    assert_eq!(
        entries.iter().nth(7),
        Some((&"kCGSessionLongUserNameKey".to_owned(), &text("tester")))
    );
}

#[test]
fn an_application_psn_must_be_neither_reserved_nor_registered_already() {
    use sugarplum_skylight_protocol::session::{
        AuditSessionId, CreateApplication, ProcessNotificationMask,
    };
    let mut server = server();
    let (first, _) = client_with_window(&mut server, 2200);
    let (second, _) = client_with_window(&mut server, 2201);
    let create = |pid, low| CreateApplication {
        process: sugarplum_models::ProcessSerialNumber { high: 0, low },
        pid: Pid(pid),
        name: "App".into(),
        session: AuditSessionId(0),
        unknown_44: 0,
        unknown_48: 0,
        for_other: false,
        connection: ConnectionId(0),
        notifications: ProcessNotificationMask::empty(),
    };
    // The reserved numbers (kNoProcess, kSystemProcess, kCurrentProcess) are no application's.
    for (low, code) in [(0, -108), (1, -304), (2, -304)] {
        let answer = ask(
            &mut server,
            first,
            2200,
            70,
            &RequestMessage::encode(&create(2200, low)),
        );
        assert_eq!(retcode(&answer), code, "psn 0:{low}");
    }
    assert_eq!(
        retcode(&ask(
            &mut server,
            first,
            2200,
            71,
            &RequestMessage::encode(&create(2200, 0x2e02e))
        )),
        0
    );
    // First come, first served: neither another connection nor the same one can register it again.
    for (client, pid) in [(second, 2201), (first, 2200)] {
        let request = create(pid, 0x2e02e).encode();
        let answer = ask(&mut server, client, pid, 72, &request);
        assert_eq!(retcode(&answer), -50, "pid {pid}");
    }
    assert_eq!(
        retcode(&ask(
            &mut server,
            second,
            2201,
            73,
            &RequestMessage::encode(&create(2201, 0x2f02f))
        )),
        0
    );
}

/// Register an application for a client, with the process serial number `0:low`.
fn application(server: &mut WindowServer<SharedMemory>, client: ConnectionId, pid: u32, low: u32) {
    use sugarplum_skylight_protocol::session::{
        AuditSessionId, CreateApplication, ProcessNotificationMask,
    };
    let create = CreateApplication {
        process: psn(low),
        pid: Pid(pid),
        name: "App".into(),
        session: AuditSessionId(0),
        unknown_44: 0,
        unknown_48: 0,
        for_other: false,
        connection: ConnectionId(0),
        notifications: ProcessNotificationMask::empty(),
    };
    let answer = ask(server, client, pid, 70, &create.encode());
    assert_eq!(retcode(&answer), 0);
}

const fn psn(low: u32) -> ProcessSerialNumber {
    ProcessSerialNumber { high: 0, low }
}

#[test]
fn the_next_app_is_the_one_that_was_in_front_last_and_is_still_there() {
    use sugarplum_skylight_protocol::session::{GetNextToFrontProcess, SetFrontProcess};
    let mut server = server();
    let clients = [60, 61, 62, 63].map(|pid| connect(&mut server, pid, "com.apple.app"));
    let [dock, finder, calculator, unregistered] = clients;
    for (client, pid) in [(dock, 60), (finder, 61), (calculator, 62)] {
        application(&mut server, client, pid, pid * 0x1001);
    }
    let front = |server: &mut _, client, pid| {
        let request = SetFrontProcess {
            process: ProcessSerialNumber::CURRENT_PROCESS,
            options: FrontOptions::empty(),
            window: WindowId::NONE,
        };
        let _ = ask(server, client, pid, 72, &request.encode());
    };
    // The number, whose high word is 0 in all, of a reply with a status of 0.
    let next = |server: &mut _| {
        let answer = ask(server, dock, 60, 71, &GetNextToFrontProcess.encode());
        assert_eq!(
            (answer.len(), retcode(&answer), word(&answer, 12)),
            (44, 0, 0)
        );
        word(&answer, 16)
    };
    assert_eq!(next(&mut server), 0, "nothing has been in front");
    front(&mut server, finder, 61);
    assert_eq!(next(&mut server), 0, "the front app itself is not the next");
    front(&mut server, calculator, 62);
    assert_eq!(next(&mut server), 61 * 0x1001);
    front(&mut server, finder, 61);
    assert_eq!(next(&mut server), 62 * 0x1001);
    // One that registered no application has no number, so the next after it is meant.
    front(&mut server, unregistered, 63);
    front(&mut server, finder, 61);
    assert_eq!(next(&mut server), 62 * 0x1001);
    let _ = server.disconnect(calculator);
    assert_eq!(next(&mut server), 0, "Dock was never in front");
    // With no other app that has been in front, none is.
    let _ = server.disconnect(unregistered);
    let _ = server.disconnect(finder);
    assert_eq!(server.active_pid(), None);
    assert_eq!(next(&mut server), 0);
}

#[test]
fn the_next_app_is_a_regular_one_and_behind_a_ui_element_the_menu_bars_owner() {
    use sugarplum_ipc::ClientMessage;
    use sugarplum_models::AppType;
    use sugarplum_skylight_protocol::handshake::GetSessionPort;
    use sugarplum_skylight_protocol::session::{GetNextToFrontProcess, SetFrontProcess};
    let mut server = server();
    let relay = server.connect(None).unwrap();
    let port = PortKind::Session;
    let _ = send(&mut server, relay, 60, 1, port, &GetSessionPort.encode());
    let [finder, calculator, agent, dock] = [61, 62, 63, 64].map(|pid| {
        let client = connect(&mut server, pid, "com.apple.app");
        application(&mut server, client, pid, pid * 0x1001);
        (client, pid)
    });
    let report = |server: &mut WindowServer<_>, (_, pid): (_, u32), app_type| {
        let psn = psn(pid * 0x1001);
        let _ = server.handle(relay, ClientMessage::MachAppTypeReported { psn, app_type });
    };
    report(&mut server, agent, AppType::UiElement);
    report(&mut server, dock, AppType::UiElement);
    let front = |server: &mut _, (client, pid)| {
        let request = SetFrontProcess {
            process: ProcessSerialNumber::CURRENT_PROCESS,
            options: FrontOptions::empty(),
            window: WindowId::NONE,
        };
        let _ = ask(server, client, pid, 72, &request.encode());
    };
    let next = |server: &mut _| {
        let answer = ask(server, dock.0, dock.1, 71, &GetNextToFrontProcess.encode());
        word(&answer, 16) / 0x1001
    };
    for app in [finder, calculator, agent, finder] {
        front(&mut server, app);
    }
    assert_eq!(next(&mut server), 62, "not the UI element that is next");
    front(&mut server, agent);
    front(&mut server, dock);
    assert_eq!(next(&mut server), 61);
    // One that turns into a regular app in the background was in front later than Finder, but does not have the bar.
    report(&mut server, agent, AppType::Regular);
    assert_eq!(next(&mut server), 61);
    report(&mut server, agent, AppType::UiElement);
    // Finder has the bar, and Calculator gets it.
    let _ = server.disconnect(finder.0);
    assert_eq!(next(&mut server), 62);
    let _ = server.disconnect(calculator.0);
    assert_eq!(next(&mut server), 0);
}

#[test]
fn there_is_one_universal_owner_until_it_leaves() {
    use sugarplum_skylight_protocol::session::SetUniversalOwner;
    let mut server = server();
    let dock = connect(&mut server, 50, "com.apple.dock");
    let other = connect(&mut server, 51, "com.apple.finder");
    let request = SetUniversalOwner.encode();
    for (client, pid, status) in [(dock, 50, 0), (dock, 50, 0), (other, 51, 1000)] {
        let answer = ask(&mut server, client, pid, 5, &request);
        assert_eq!(retcode(&answer), status, "pid {pid}");
    }
    let _ = server.disconnect(dock);
    let answer = ask(&mut server, other, 51, 6, &request);
    assert_eq!(retcode(&answer), 0);
}

#[test]
fn an_auxiliary_connection_belongs_to_the_application_that_names_it() {
    use sugarplum_skylight_protocol::connection::SetAuxConn;
    let mut server = server();
    let dock = connect(&mut server, 50, "com.apple.dock");
    let second = connect(&mut server, 50, "com.apple.dock");
    let finder = connect(&mut server, 51, "com.apple.finder");
    application(&mut server, dock, 50, 0x1000);
    application(&mut server, finder, 51, 0x2000);
    let nobody = ConnectionId(u32::MAX);
    for (client, pid, low, connection, status) in [
        (dock, 50, 0x3000, second, -600),
        // The sender is not of that application, or there is no such connection.
        (dock, 50, 0x2000, second, 1002),
        (second, 50, 0x1000, second, 1002),
        (dock, 50, 0x1000, nobody, 1002),
        // The connection is already of another application.
        (dock, 50, 0x1000, finder, 1010),
        (dock, 50, 0x1000, second, 0),
        (dock, 50, 0x1000, second, 0),
        // Now that it belongs to the application, it may speak for it.
        (second, 50, 0x1000, dock, 0),
    ] {
        let request = SetAuxConn {
            process: psn(low),
            connection,
        }
        .encode();
        let answer = ask(&mut server, client, pid, 5, &request);
        assert_eq!(
            retcode(&answer),
            status,
            "psn {low:#x}, connection {connection:?}"
        );
    }
    let belongs = server.app_connection(second).unwrap();
    assert_eq!(belongs.psn(), Some(psn(0x1000)));
    assert!(belongs.application.is_none());
}

#[test]
fn a_special_key_is_for_one_process_until_it_gives_it_up_or_leaves() {
    use sugarplum_skylight_protocol::connection::{RegisterForKey, SpecialKey};
    use sugarplum_skylight_protocol::fields::WideBool;
    let mut server = server();
    let dock = connect(&mut server, 50, "com.apple.dock");
    let finder = connect(&mut server, 51, "com.apple.finder");
    application(&mut server, dock, 50, 0x1000);
    application(&mut server, finder, 51, 0x2000);
    let mut register = |client, pid, low, key, register| {
        let request = RegisterForKey {
            psn: psn(low),
            key: SpecialKey(key),
            register: WideBool(register),
        };
        retcode(&ask(&mut server, client, pid, 5, &request.encode()))
    };
    assert_eq!(register(dock, 50, 0x1000, 7, true), -50);
    assert_eq!(register(dock, 50, 0x3000, 1, true), -600);
    assert_eq!(register(dock, 50, 0x2000, 1, true), 1010, "not its own");
    assert_eq!(register(dock, 50, 0x1000, 1, false), 1010, "not held");
    assert_eq!(register(dock, 50, 0x1000, 1, true), 0);
    assert_eq!(register(dock, 50, 0x1000, 1, true), 0);
    assert_eq!(register(finder, 51, 0x2000, 1, true), 1011);
    assert_eq!(register(dock, 50, 0x1000, 1, false), 0);
    assert_eq!(register(finder, 51, 0x2000, 1, true), 0);
    let _ = server.disconnect(finder);
    let request = RegisterForKey {
        psn: psn(0x1000),
        key: SpecialKey(1),
        register: WideBool(true),
    };
    let answer = ask(&mut server, dock, 50, 6, &request.encode());
    assert_eq!(retcode(&answer), 0, "the key is free again");
}

#[test]
fn a_registered_application_is_responsive_and_an_unknown_one_an_error() {
    use sugarplum_skylight_protocol::session::EventAppUnresponsiveStatus;
    let mut server = server();
    let dock = connect(&mut server, 50, "com.apple.dock");
    application(&mut server, dock, 50, 0x1000);
    let mut status = |low| {
        let request = EventAppUnresponsiveStatus { process: psn(low) }.encode();
        ask(&mut server, dock, 50, 5, &request)
    };
    let responsive = status(0x1000);
    assert_eq!((responsive.len(), retcode(&responsive)), (44, 0));
    assert_eq!(responsive[36..], [0; 8]);
    assert_eq!(retcode(&status(0x2000)), 1001);
}

#[test]
fn an_exclusive_event_capture_keeps_others_from_capturing() {
    use sugarplum_models::EventMask;
    use sugarplum_skylight_protocol::connection::{EventCaptureOptions, SetEventCapture};
    let mut server = server();
    let (dock, wid) = client_with_window(&mut server, 50);
    let (finder, _) = client_with_window(&mut server, 51);
    let mut capture = |client, pid, wid, mask, options| {
        let request = SetEventCapture {
            window: wid,
            mask: EventMask::from_bits_retain(mask),
            options,
        };
        retcode(&ask(&mut server, client, pid, 5, &request.encode()))
    };
    let (shared, exclusive) = (
        EventCaptureOptions::default(),
        EventCaptureOptions::EXCLUSIVE,
    );
    assert_eq!(capture(dock, 50, WindowId(999), 6, shared), 1001);
    assert_eq!(capture(dock, 50, wid, 6, exclusive), 0);
    assert_eq!(capture(finder, 51, WindowId::NONE, 6, shared), 1014);
    assert_eq!(capture(finder, 51, WindowId::NONE, 0, shared), 0);
    assert_eq!(capture(dock, 50, wid, 0, shared), 0);
    assert_eq!(capture(finder, 51, WindowId::NONE, 6, shared), 0);
}

#[test]
fn the_displays_may_be_enabled_again_and_again() {
    use sugarplum_skylight_protocol::session::InitialEnableOfDisplayUpdates;
    let mut server = server();
    let (client, _) = client_with_window(&mut server, 50);
    let request = InitialEnableOfDisplayUpdates.encode();
    for token in [5, 6] {
        let message = send(&mut server, client, 50, token, PortKind::Session, &request);
        assert_eq!(retcode(&reply(&message)), 0);
    }
}

#[test]
fn a_connections_interests_change_by_one_kind_at_a_time() {
    use sugarplum_skylight_protocol::session::{NotificationKind, SetConnectionNotifyInterests};
    let mut server = server();
    let client = connect(&mut server, 50, "com.apple.dock");
    // The list that is sent, the status, and what is kept then.
    let steps: [(&[u32], i32, &[u32]); 9] = [
        (&[], 1010, &[]),
        (&[904, 1201], 1010, &[]),
        (&[904], 0, &[904]),
        (&[904], 1010, &[904]),
        (&[1201], 1010, &[904]),
        // The order does not count, and a kind may be there twice.
        (&[1201, 904], 0, &[904, 1201]),
        (&[904, 1201, 904], 0, &[904, 904, 1201]),
        (&[904, 1201], 0, &[904, 1201]),
        (&[1201], 0, &[1201]),
    ];
    for (sent, answered, kept) in steps {
        let request = SetConnectionNotifyInterests {
            kinds: sent.iter().copied().map(NotificationKind).collect(),
        };
        assert_eq!(
            status(&mut server, client, 50, &request),
            answered,
            "{sent:?}"
        );
        let interests = server
            .app_connection(client)
            .unwrap()
            .connection_interests();
        let kept: Vec<_> = kept.iter().copied().map(NotificationKind).collect();
        assert_eq!(interests, kept, "{sent:?}");
    }
}

#[test]
fn a_processs_interests_change_on_all_its_connections_as_the_operation_says() {
    use sugarplum_skylight_protocol::session::{
        InterestOperation, NotificationKind, SetProcessNotifyInterests,
    };
    type Change = InterestOperation;
    let kinds = |list: &[u32]| {
        list.iter()
            .copied()
            .map(NotificationKind)
            .collect::<Vec<_>>()
    };
    let mut server = server();
    let first = connect(&mut server, 50, "com.apple.dock");
    let second = connect(&mut server, 50, "com.apple.dock");
    let stranger = connect(&mut server, 51, "com.apple.finder");
    let set = |server: &mut _, client, operation: InterestOperation, list: &[u32]| {
        let request = SetProcessNotifyInterests {
            operation,
            kinds: kinds(list),
        };
        status(server, client, 50, &request)
    };
    let kept = |server: &WindowServer<SharedMemory>, client| {
        let app = server.app_connection(client).unwrap();
        app.process_interests().map(<[_]>::to_vec)
    };
    // Before a list is taken there is nothing to add to or take from.
    for operation in [Change::ADD, Change::REMOVE, InterestOperation(4)] {
        assert_eq!(set(&mut server, first, operation, &[1]), 1010);
        assert_eq!(kept(&server, first), None);
    }
    // The operation, the list, the status, and what is kept then.
    let steps: [(InterestOperation, &[u32], i32, &[u32]); 11] = [
        (Change::CONFIRM, &[1], 0, &[1]),
        (Change::CONFIRM, &[1], 0, &[1]),
        (Change::CONFIRM, &[2], 1010, &[1]),
        (Change::ADD, &[2, 1], 0, &[1, 2]),
        (Change::ADD, &[1, 2], 1010, &[1, 2]),
        (Change::ADD, &[1, 2, 3, 4], 1010, &[1, 2]),
        (Change::ADD, &[1, 3, 4], 1010, &[1, 2]),
        (Change::REMOVE, &[2], 0, &[2]),
        (Change::REMOVE, &[2], 1010, &[2]),
        (InterestOperation(4), &[2], 1010, &[2]),
        (Change::REPLACE, &[7, 6, 5], 0, &[5, 6, 7]),
    ];
    for (operation, sent, answered, then) in steps {
        let step = (operation, sent);
        assert_eq!(
            set(&mut server, second, operation, sent),
            answered,
            "{step:?}"
        );
        for client in [first, second] {
            assert_eq!(kept(&server, client), Some(kinds(then)), "{step:?}");
        }
    }
    assert_eq!(kept(&server, stranger), None);
    // A new connection has no list, so the process can't add until one is set for all of it. The older connections have
    // taken the list by then.
    let third = connect(&mut server, 50, "com.apple.dock");
    assert_eq!(set(&mut server, first, Change::ADD, &[5, 6, 7, 8]), 1010);
    assert_eq!(kept(&server, first), Some(kinds(&[5, 6, 7, 8])));
    assert_eq!(kept(&server, third), None);
    assert_eq!(set(&mut server, third, Change::REPLACE, &[9]), 0);
    for client in [first, second, third] {
        assert_eq!(kept(&server, client), Some(kinds(&[9])));
    }
}
