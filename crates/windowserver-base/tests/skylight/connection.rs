//! The connection-level routines: structural regions, and what a connection keeps and how much.

use euclid::{point2, size2};
use sugarplum_ipc::relay::ToRelay;
use sugarplum_models::{
    ConnectionId, DesktopPoint, DesktopVector, EventType, FrontOptions, HostTime, HotKeyId,
    LayerContextId, OrderPlace, Pid, PortHandle, PortKind, ProcessSerialNumber, ShowHideOperation,
    StructuralRegionId, StructuralRegionType, UpdateSeed, WindowBox, WindowId,
};
use sugarplum_skylight_protocol::body::Text;
use sugarplum_skylight_protocol::connection::event_stream::StreamRecord;
use sugarplum_skylight_protocol::connection::{
    AddStructuralRegionOfType, CursorImage, DisableUpdateForConnection, GetConnectionProperty,
    IsCursorRegistered, ObscureCursor, ReenableUpdateForConnectionSync, RegisterCursorImages,
    SetConnectionProperty, SetRegisteredCursor, ShowCursor,
};
use sugarplum_skylight_protocol::fields::Seconds;
use sugarplum_skylight_protocol::formats::region::Region;
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::session::{
    NotificationKind, SetConnectionNotifyInterests, SetFrontProcess,
};
use sugarplum_skylight_protocol::window::TerminateWindow;
use sugarplum_windowserver_base::{Input, Outgoing, ToClient, WindowServer, limits};

use crate::support::{
    SharedMemory, ask, client_with_window, connect, fetch, flush, not_utf_8, notifications, order,
    region, region_of_bands, register_application, render_server, reply, reserve, retcode, send,
    server, set_context, shaped_client, status, window_region, woken, word, words_reply,
};

/// Send a request that has no reply port, as the relay forwards it (token 0): nothing comes back.
fn tell(server: &mut WindowServer<SharedMemory>, client: ConnectionId, pid: u32, request: &[u8]) {
    let fx = send(server, client, pid, 0, PortKind::Connection, request);
    assert!(fx.deliveries.is_empty());
}

fn add_region(
    server: &mut WindowServer<SharedMemory>,
    client: ConnectionId,
    pid: u32,
    wid: WindowId,
    id: u64,
) {
    let request = region(id, wid, window_region(10, 10));
    tell(server, client, pid, &RequestMessage::encode(&request));
}

#[test]
fn structural_regions_need_a_reserved_id_and_the_senders_window_and_die_with_their_window() {
    let mut server = server();
    let (client, window) = client_with_window(&mut server, 1700);
    let (other, other_wid) = client_with_window(&mut server, 1701);
    let range = reserve(&mut server, client, 1700, 100);
    let first = u64::from(word(&range, 12)) | (u64::from(word(&range, 16)) << 32);
    let other_range = reserve(&mut server, other, 1701, 100);
    let other_first = u64::from(word(&other_range, 12)) | (u64::from(word(&other_range, 16)) << 32);
    assert!(other_first >= first + 100, "ranges do not overlap");
    let count = |server: &WindowServer<SharedMemory>| server.structural_regions().count();
    // An id inside the range, on the sender's window, and in a layer context without a window: kept.
    add_region(&mut server, client, 1700, window, first);
    let in_context = AddStructuralRegionOfType {
        layer_context: LayerContextId(0x75ec_ef90),
        ..region(first + 1, WindowId::NONE, window_region(10, 10))
    };
    tell(&mut server, client, 1700, &in_context.encode());
    assert_eq!(count(&server), 2);
    // An id outside every reserved range, one in another connection's range, and another connection's window: refused.
    add_region(&mut server, client, 1700, window, first + 100);
    add_region(&mut server, client, 1700, window, other_first);
    add_region(&mut server, client, 1700, other_wid, first + 2);
    assert_eq!(count(&server), 2);
    // The other connection cannot overwrite the first one's region with its own: the id is not in its range.
    add_region(&mut server, other, 1701, other_wid, first);
    assert!(
        server
            .structural_regions()
            .all(|(_, region)| region.owner == client)
    );
    // A region goes with its window and the rest with the connection.
    assert_eq!(
        status(&mut server, client, 1700, &TerminateWindow { window }),
        0
    );
    assert_eq!(
        count(&server),
        1,
        "only the region without a window is left"
    );
    let _ = server.disconnect(client);
    assert_eq!(count(&server), 0);
}

#[test]
fn a_tracking_regions_pressure_configuration_is_checked_and_always_answered() {
    use sugarplum_skylight_protocol::connection::TrackingRegionSetForceConfig;
    use sugarplum_skylight_protocol::formats::plist::{Dictionary, PropertyList, Value};
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 1750);
    let (other, _) = client_with_window(&mut server, 1751);
    let range = reserve(&mut server, client, 1750, 10);
    let id = u64::from(word(&range, 12));
    add_region(&mut server, client, 1750, wid, id);
    // A second connection of the first process.
    let sibling = connect(&mut server, 1750, "com.apple.calculator");

    let behavior = Dictionary::from_iter([("BehaviorID", 4)]);
    let configuration = PropertyList::write(&Value::Dictionary(Dictionary::from_iter([
        ("Version", Value::from(1)),
        ("Behaviors", Value::Array(vec![behavior.into()])),
    ])));
    let set = |server: &mut _, client, pid, id, configuration: &PropertyList| {
        let request = TrackingRegionSetForceConfig {
            region: sugarplum_models::StructuralRegionId(id),
            configuration: configuration.clone().into(),
        };
        // The client waits for the status for as long as it takes.
        let answer = ask(server, client, pid, 40, &RequestMessage::encode(&request));
        assert_eq!(answer.len(), 36);
        assert_eq!(answer[20..24], 29702i32.to_le_bytes());
        retcode(&answer)
    };
    let (none, unreadable) = (
        PropertyList::default(),
        PropertyList::from_static(b"not a plist"),
    );
    let before: Vec<_> = server
        .structural_regions()
        .map(|(id, region)| (id, region.clone()))
        .collect();
    for (client, pid) in [(client, 1750), (sibling, 1750)] {
        assert_eq!(set(&mut server, client, pid, id, &configuration), 0);
        assert_eq!(
            set(&mut server, client, pid, id, &none),
            0,
            "none removes it"
        );
        assert_eq!(set(&mut server, client, pid, id, &unreadable), 1000);
    }
    // The region is looked up before its owner, and the owner before the configuration.
    assert_eq!(set(&mut server, other, 1751, id, &unreadable), 1010);
    assert_eq!(set(&mut server, other, 1751, id + 1, &unreadable), 1001);
    assert_eq!(set(&mut server, client, 1750, id | 1 << 32, &none), 1001);
    // Nothing is kept of it.
    assert!(
        server
            .structural_regions()
            .eq(before.iter().map(|(id, region)| (*id, region)))
    );
}

#[test]
fn reserved_ranges_and_regions_are_bounded() {
    use sugarplum_windowserver_base::limits::{
        MAX_RESERVED_STRUCTURAL_IDS, MAX_STRUCTURAL_REGIONS_PER_CONNECTION,
    };
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 1800);
    let answer = reserve(
        &mut server,
        client,
        1800,
        MAX_RESERVED_STRUCTURAL_IDS as u32 + 1,
    );
    assert_eq!((answer.len(), retcode(&answer)), (36, 1000));
    let answer = reserve(
        &mut server,
        client,
        1800,
        MAX_RESERVED_STRUCTURAL_IDS as u32,
    );
    assert_eq!(retcode(&answer), 0);
    let first = u64::from(word(&answer, 12));
    let again = reserve(&mut server, client, 1800, 1);
    assert_eq!(
        retcode(&again),
        1000,
        "the connection has reserved all it may"
    );
    for index in 0..MAX_STRUCTURAL_REGIONS_PER_CONNECTION as u64 + 10 {
        add_region(&mut server, client, 1800, wid, first + index);
    }
    assert_eq!(
        server.structural_regions().count(),
        MAX_STRUCTURAL_REGIONS_PER_CONNECTION
    );
}

#[test]
fn connection_state_is_bounded_and_keyed() {
    use sugarplum_skylight_protocol::connection::{
        GetConnectionProperty, HotKeyNumber, SetConnectionProperty, SetKeyTranslationTable,
        SetSymbolicHotKeyWithOption,
    };
    use sugarplum_windowserver_base::limits::{MAX_CONNECTION_PROPERTIES, MAX_KEY_TABLE_BYTES};
    let mut server = server();
    let (client, _) = client_with_window(&mut server, 2000);
    // Hot keys are kept by hot key id: the same id three times is one entry holding the last option.
    for option in 0..3 {
        let hot = SetSymbolicHotKeyWithOption {
            number: HotKeyNumber(2),
            hot_key: HotKeyId(0xa3),
            option,
        };
        assert_eq!(
            retcode(&ask(
                &mut server,
                client,
                2000,
                50,
                &RequestMessage::encode(&hot)
            )),
            0
        );
    }
    let held = server.app_connection(client).unwrap();
    assert_eq!(held.hot_keys.len(), 1);
    assert_eq!(
        held.hot_keys[&HotKeyId(0xa3)],
        SetSymbolicHotKeyWithOption {
            number: HotKeyNumber(2),
            hot_key: HotKeyId(0xa3),
            option: 2,
        }
    );
    // The connection's own id only.
    let own = client;
    let property = |connection: ConnectionId, key: &str| SetConnectionProperty {
        connection,
        key: key.into(),
        value: vec![1, 2, 3].into(),
    };
    assert_eq!(
        retcode(&ask(
            &mut server,
            client,
            2000,
            51,
            &RequestMessage::encode(&property(own, "a"))
        )),
        0
    );
    let foreign = ask(
        &mut server,
        client,
        2000,
        52,
        &RequestMessage::encode(&property(ConnectionId(own.0 + 1), "b")),
    );
    assert_eq!((foreign.len(), retcode(&foreign)), (36, 1000));
    let get = |connection: ConnectionId, name: &str| GetConnectionProperty {
        connection,
        key: name.into(),
    };
    let answer = ask(
        &mut server,
        client,
        2000,
        53,
        &RequestMessage::encode(&get(ConnectionId(own.0 + 1), "a")),
    );
    assert_eq!((answer.len(), retcode(&answer)), (36, 1000));
    assert_ne!(
        retcode(&ask(
            &mut server,
            client,
            2000,
            54,
            &RequestMessage::encode(&get(own, "a"))
        )),
        1000
    );
    for index in 0..MAX_CONNECTION_PROPERTIES {
        let _ = ask(
            &mut server,
            client,
            2000,
            55,
            &RequestMessage::encode(&property(own, &format!("k{index}"))),
        );
    }
    let answer = ask(
        &mut server,
        client,
        2000,
        56,
        &RequestMessage::encode(&property(own, "one more")),
    );
    assert_eq!(retcode(&answer), 1000);
    // The key translation table has a size limit.
    let table = |len| SetKeyTranslationTable {
        layout: vec![0; len],
    };
    assert_eq!(
        retcode(&ask(
            &mut server,
            client,
            2000,
            57,
            &RequestMessage::encode(&table(5032))
        )),
        0
    );
    assert_eq!(
        retcode(&ask(
            &mut server,
            client,
            2000,
            58,
            &RequestMessage::encode(&table(MAX_KEY_TABLE_BYTES + 1))
        )),
        1000
    );
}

#[test]
fn the_cursors_the_recordings_always_find_are_registered_from_the_start() {
    let mut server = server();
    let (client, _) = client_with_window(&mut server, 2160);
    for (name, registered) in [
        ("com.apple.coregraphics.Arrow", 1),
        ("com.apple.coregraphics.IBeam", 1),
        ("com.apple.cursor.34", 0),
    ] {
        let request = IsCursorRegistered { name: name.into() };
        let answer = ask(
            &mut server,
            client,
            2160,
            62,
            &RequestMessage::encode(&request),
        );
        assert_eq!(word(&answer, 12) & 0xff, registered, "{name}");
    }
}

/// An app's thread waits on the semaphore of each `ReenableUpdateForConnectionSync`, for a second if nobody signals it.
#[test]
fn reenabling_updates_signals_the_clients_semaphore_once() {
    let mut server = server();
    let clients = [(41, 7), (42, 8)].map(|(pid, handle)| {
        let client = connect(&mut server, pid, "com.apple.calculator");
        (client, pid, PortHandle(handle))
    });
    let held_back = |server: &WindowServer<SharedMemory>, client| {
        server.app_connection(client).unwrap().updates_disabled
    };
    // Every delivery, as who it is for and the handle to signal: the requests are one-way, so nothing else is sent.
    let signals = |fx: &Outgoing| -> Vec<_> {
        fx.deliveries
            .iter()
            .map(|delivery| match delivery.message {
                ToClient::Relay(ToRelay::Signal { port }) => (delivery.to, port),
                ref other => panic!("{other:?}"),
            })
            .collect()
    };
    let disable = RequestMessage::encode(&DisableUpdateForConnection {
        begin_transaction: true,
    });
    let reenable = |semaphore| {
        RequestMessage::encode(&ReenableUpdateForConnectionSync {
            coalescing: PortHandle::NULL,
            semaphore,
            seed: Some(UpdateSeed(1)),
        })
    };
    let port = PortKind::Connection;
    for (client, pid, semaphore) in clients {
        for _ in 0..2 {
            let fx = send(&mut server, client, pid, 0, port, &disable);
            assert!(signals(&fx).is_empty());
        }
        // Each request has its own signal, also while the client still holds updates back.
        for left in [1, 0] {
            let fx = send(&mut server, client, pid, 0, port, &reenable(semaphore));
            assert_eq!(signals(&fx), [(client, semaphore)]);
            assert_eq!(held_back(&server, client), left);
        }
        // And one that ends nothing: the client waits all the same.
        let fx = send(&mut server, client, pid, 0, port, &reenable(semaphore));
        assert_eq!(signals(&fx), [(client, semaphore)]);
        // Without a semaphore the updates are on again and nobody is signalled.
        let _ = send(&mut server, client, pid, 0, port, &disable);
        let fx = send(
            &mut server,
            client,
            pid,
            0,
            port,
            &reenable(PortHandle::NULL),
        );
        assert!(signals(&fx).is_empty());
        assert_eq!(held_back(&server, client), 0);
    }
}

/// Whether a client is told that a cursor name is registered.
fn cursor_is_registered(
    server: &mut WindowServer<SharedMemory>,
    client: ConnectionId,
    pid: u32,
    name: &str,
) -> bool {
    let request = IsCursorRegistered { name: name.into() }.encode();
    word(&ask(server, client, pid, 62, &request), 12) & 0xff != 0
}

/// A request to register a cursor of one pixel.
fn cursor(name: &str, for_session: bool, make_current: bool) -> Vec<u8> {
    RegisterCursorImages {
        name: name.into(),
        for_session,
        make_current,
        size: size2(1.0, 1.0),
        hot_spot: point2(0.0, 0.0),
        frames: 1,
        frame_time: Seconds::from_secs_f32(0.0),
        images: vec![CursorImage {
            width: 1,
            height: 1,
            first: 0,
            count: 1,
        }],
        pixels: vec![0; 4],
    }
    .encode()
}

#[test]
fn cursor_names_that_are_not_utf_8_are_compared_by_their_bytes() {
    let mut server = server();
    let dock = connect(&mut server, 50, "com.apple.dock");
    let mut ask = |request: &[u8]| ask(&mut server, dock, 50, 5, request);
    let known = |name: &str| IsCursorRegistered { name: name.into() }.encode();
    assert_eq!(word(&ask(&not_utf_8(&known("n?me"))), 12) & 0xff, 0);
    let reply = ask(&not_utf_8(&cursor("n?me", false, true)));
    assert_eq!((reply.len(), retcode(&reply)), (40, 0));
    assert_eq!(word(&ask(&not_utf_8(&known("n?me"))), 12) & 0xff, 1);
    // Another name that reads the same with U+FFFD in it, and one with the byte elsewhere.
    for other in [known("n\u{fffd}me"), not_utf_8(&known("?nme"))] {
        assert_eq!(word(&ask(&other), 12) & 0xff, 0);
    }
    let set = SetRegisteredCursor {
        name: "n?me".into(),
    };
    assert_eq!(retcode(&ask(&not_utf_8(&set.encode()))), 0);
}

#[test]
fn a_connection_property_has_no_key_that_is_not_utf_8() {
    let mut server = server();
    let client = connect(&mut server, 50, "com.apple.calculator");
    let set = |connection| SetConnectionProperty {
        connection,
        key: "n?me".into(),
        value: vec![1, 2, 3].into(),
    };
    let get = |connection| GetConnectionProperty {
        connection,
        key: "n?me".into(),
    };
    let other = ConnectionId(client.0 + 1);
    // The key is looked at before the connection, whose status is 1000.
    for connection in [client, other] {
        let reply = ask(
            &mut server,
            client,
            50,
            5,
            &not_utf_8(&set(connection).encode()),
        );
        assert_eq!((reply.len(), retcode(&reply)), (36, 1001));
    }
    assert!(server.app_connection(client).unwrap().properties.is_empty());
    // It has no value, as any key that was not set.
    let unset = ask(&mut server, client, 50, 6, &get(client).encode());
    let reply = ask(
        &mut server,
        client,
        50,
        6,
        &not_utf_8(&get(client).encode()),
    );
    assert_eq!(reply, unset);
    let reply = ask(&mut server, client, 50, 7, &not_utf_8(&get(other).encode()));
    assert_eq!((reply.len(), retcode(&reply)), (36, 1000));
}

#[test]
fn a_registered_cursor_is_known_to_the_session_or_to_its_connection() {
    let mut server = server();
    let dock = connect(&mut server, 50, "com.apple.dock");
    let text_edit = connect(&mut server, 51, "com.apple.TextEdit");
    // The status and the seed, which goes up with each cursor that is taken at once.
    for (name, for_session, make_current, seed) in [
        ("shared", true, true, 1),
        ("own", false, false, 1),
        ("shared", true, true, 2),
        ("", true, true, 3),
    ] {
        let request = cursor(name, for_session, make_current);
        let reply = ask(&mut server, dock, 50, 5, &request);
        assert_eq!((reply.len(), retcode(&reply)), (40, 0), "{name}");
        assert_eq!(word(&reply, 12), seed, "{name}");
        let current = &server.app_connection(dock).unwrap().current_cursor;
        let want = (!name.is_empty()).then_some("shared");
        assert_eq!(
            current.as_ref().and_then(Text::as_str),
            want,
            "after {name:?}"
        );
    }
    for (client, pid, name, known) in [
        (dock, 50, "shared", true),
        (dock, 50, "own", true),
        (text_edit, 51, "shared", true),
        (text_edit, 51, "own", false),
        (dock, 50, "", false),
    ] {
        let registered = cursor_is_registered(&mut server, client, pid, name);
        assert_eq!(registered, known, "{name:?} for {pid}");
    }
    let _ = server.disconnect(dock);
    assert!(cursor_is_registered(&mut server, text_edit, 51, "shared"));
}

#[test]
fn a_connection_registers_a_limited_number_of_cursors() {
    let mut server = server();
    let client = connect(&mut server, 50, "com.apple.dock");
    let mut register = |name: &str, for_session| {
        let request = cursor(name, for_session, false);
        retcode(&ask(&mut server, client, 50, 5, &request))
    };
    for (for_session, max) in [
        (true, limits::MAX_SESSION_CURSORS),
        (false, limits::MAX_CURSORS_PER_CONNECTION),
    ] {
        for number in 0..max {
            assert_eq!(register(&number.to_string(), for_session), 0);
        }
        assert_eq!(register("one more", for_session), 1000);
        assert_eq!(register("0", for_session), 0, "a name it has");
    }
}

#[test]
fn ids_and_show_or_hide_requests_are_answered_with_these_whole_messages() {
    use sugarplum_models::{ColorSpaceId, ProcessSerialNumber};
    use sugarplum_skylight_protocol::connection::{
        AppShowHideOp, DequeueHideOrShowServiceReq, RegisterColorSpace,
        ReserveStructuralRegionIDRange, recorded_color_space,
    };
    let mut server = server();
    let (client, _) = client_with_window(&mut server, 2170);
    let color_space = recorded_color_space(ColorSpaceId(0x7ba0_6ee3)).unwrap();
    let register = RegisterColorSpace { plist: color_space }.encode();
    let fx = send(&mut server, client, 2170, 5, PortKind::Session, &register);
    let expected = words_reply::<RegisterColorSpace>(&[0x7ba0_6ee3]);
    assert_eq!(reply(&fx), expected);
    for first in [1, 1001] {
        let expected = words_reply::<ReserveStructuralRegionIDRange>(&[first, 0]);
        assert_eq!(reserve(&mut server, client, 2170, 1000), expected);
    }
    let process = ProcessSerialNumber {
        high: 0,
        low: 0x2f02f,
    };
    register_application(&mut server, client, 2170, process);
    // Another app that is visible, without which this one could not be hidden.
    let other = connect(&mut server, 2171, "com.apple.finder");
    register_application(&mut server, other, 2171, serial(0x29029));
    let mut ask = |request: Vec<u8>| ask(&mut server, client, 2170, 5, &request);
    let nothing = words_reply::<DequeueHideOrShowServiceReq>(&[0, 4, 0, 0x2f02f]);
    assert_eq!(ask(DequeueHideOrShowServiceReq.encode()), nothing);
    for (operation, words) in [(7, [3, 8, 0, 0x2f02f]), (2, [2, 13, 0, 0x2f02f])] {
        let operation = ShowHideOperation(operation);
        ask(AppShowHideOp { operation, process }.encode());
        let expected = words_reply::<DequeueHideOrShowServiceReq>(&words);
        assert_eq!(ask(DequeueHideOrShowServiceReq.encode()), expected);
    }
    let again = words_reply::<DequeueHideOrShowServiceReq>(&[2, 17, 0, 0x2f02f]);
    assert_eq!(ask(DequeueHideOrShowServiceReq.encode()), again);
}

/// Add regions with the ids of the connection's one range, and expect a status for each. Requests are changed to have the
/// next id, so that none is refused for one that was used.
struct Regions {
    server: WindowServer<SharedMemory>,
    next_id: u64,
}

impl Regions {
    /// Expect this status, and that only a region that is not refused is stored.
    #[track_caller]
    fn add(
        &mut self,
        client: ConnectionId,
        pid: u32,
        request: AddStructuralRegionOfType,
        code: i32,
    ) {
        let stored = self.server.structural_regions().count();
        let request = request.encode();
        let answer = ask(&mut self.server, client, pid, 5, &request);
        assert_eq!((answer.len(), retcode(&answer)), (36, code));
        let added = usize::from(code == 0);
        assert_eq!(self.server.structural_regions().count(), stored + added);
    }

    /// The same for the next id.
    #[track_caller]
    fn next(&mut self, client: ConnectionId, request: AddStructuralRegionOfType, code: i32) {
        let id = StructuralRegionId(self.next_id);
        self.next_id += 1;
        self.add(
            client,
            1850,
            AddStructuralRegionOfType {
                region: id,
                ..request
            },
            code,
        );
    }
}

#[test]
fn a_structural_region_is_refused_with_big_surs_statuses_in_its_order() {
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 1850);
    let (other, foreign) = client_with_window(&mut server, 1851);
    let sibling = connect(&mut server, 1850, "com.apple.calculator");
    let first = u64::from(word(&reserve(&mut server, client, 1850, 100), 12));
    let others = u64::from(word(&reserve(&mut server, other, 1851, 10), 12));
    let siblings = u64::from(word(&reserve(&mut server, sibling, 1850, 10), 12));
    let mut regions = Regions {
        server,
        next_id: first,
    };
    let empty = || Region::from_box(WindowBox::zero());
    let large = || region_of_bands(limits::MAX_BLOB_BYTES as i32 / 16);
    let on = |wid| region(0, wid, window_region(10, 10));
    let inside = |parent, wid| AddStructuralRegionOfType {
        parent: StructuralRegionId(parent),
        ..on(wid)
    };
    let in_context = |wid| AddStructuralRegionOfType {
        layer_context: LayerContextId(9),
        ..on(wid)
    };
    let none = WindowId(0xffff);
    regions.next(client, on(wid), 0);
    regions.add(other, 1851, region(others, foreign, window_region(9, 9)), 0);

    // An id outside the range, and one that was used, come before all else.
    let everything_wrong = |id| AddStructuralRegionOfType {
        kind: StructuralRegionType(2),
        ..region(id, none, empty())
    };
    regions.add(client, 1850, everything_wrong(first + 100), 1001);
    regions.add(client, 1850, everything_wrong(first), 1001);
    // Then the type, and then being in two places.
    let both = |kind| AddStructuralRegionOfType {
        kind,
        parent: StructuralRegionId(others),
        ..in_context(none)
    };
    regions.next(client, both(StructuralRegionType(2)), 1008);
    regions.next(client, both(StructuralRegionType::PLAIN), 1001);
    // A window that does not exist, none at all, and another process's.
    regions.next(client, on(none), 1010);
    regions.next(client, on(WindowId::NONE), 1010);
    regions.next(client, on(foreign), 1001);
    // A region that does not exist, that is of another window, and that is another process's.
    regions.next(client, inside(first + 99, wid), 1001);
    regions.next(client, inside(first, WindowId::NONE), 1001);
    regions.next(client, inside(others, foreign), 1010);
    // Any layer context, but not with every window.
    regions.next(client, in_context(none), 1010);
    regions.next(client, in_context(foreign), 1001);
    // The place comes before the shape.
    for shape in [Region::default(), empty(), large()] {
        let with = |request| AddStructuralRegionOfType {
            shape: shape.clone(),
            ..request
        };
        regions.next(client, with(on(none)), 1010);
        regions.next(client, with(on(wid)), 1000);
        regions.next(client, with(in_context(WindowId::NONE)), 1000);
    }

    // What is accepted is kept as it was sent, also in a region that another connection of the process added.
    let next = regions.next_id;
    for request in [
        inside(first, wid),
        in_context(WindowId::NONE),
        in_context(wid),
    ] {
        regions.next(client, request, 0);
    }
    let of_sibling = AddStructuralRegionOfType {
        region: StructuralRegionId(siblings),
        ..inside(first, wid)
    };
    regions.add(sibling, 1850, of_sibling, 0);
    let kept = regions.server.structural_regions();
    let kept = kept.filter(|(id, _)| (next..next + 3).contains(&id.0));
    let kept: Vec<_> = kept
        .map(|(_, region)| (region.parent.0, region.layer_context.0, region.wid))
        .collect();
    assert_eq!(kept, [(first, 0, wid), (0, 9, WindowId::NONE), (0, 9, wid)]);
}

#[test]
fn an_id_of_a_structural_region_is_used_up_by_the_first_request_with_it() {
    use sugarplum_skylight_protocol::connection::RemoveStructuralRegion;
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 1860);
    let most = limits::MAX_STRUCTURAL_REGIONS_PER_CONNECTION as u64;
    let first = u64::from(word(
        &reserve(&mut server, client, 1860, most as u32 + 9),
        12,
    ));
    let add = |server: &mut _, id, wid| {
        status(
            server,
            client,
            1860,
            &region(id, wid, window_region(10, 10)),
        )
    };
    // A refused region uses its id, and so does one that is removed.
    assert_eq!(add(&mut server, first, WindowId(0xffff)), 1010);
    assert_eq!(add(&mut server, first, wid), 1001);
    let id = StructuralRegionId(first + 1);
    assert_eq!(add(&mut server, id.0, wid), 0);
    tell(
        &mut server,
        client,
        1860,
        &RemoveStructuralRegion { region: id }.encode(),
    );
    assert_eq!(server.structural_regions().count(), 0);
    assert_eq!(add(&mut server, id.0, wid), 1001);
    // Up to the limit, and one more.
    for index in 0..most {
        assert_eq!(add(&mut server, first + 2 + index, wid), 0);
    }
    assert_eq!(add(&mut server, first + 2 + most, wid), 1000);
    assert_eq!(server.structural_regions().count() as u64, most);
}

/// The fields of type 21 as Big Sur sends them for a hide, and for a show.
#[test]
fn an_app_is_told_of_a_request_to_hide_and_to_show() {
    use sugarplum_models::ProcessSerialNumber;
    use sugarplum_skylight_protocol::connection::AppShowHideOp;
    use sugarplum_skylight_protocol::connection::event_stream::FieldId;
    let mut server = server();
    let (asking, _) = client_with_window(&mut server, 2190);
    let (target, _) = client_with_window(&mut server, 2191);
    let psn = ProcessSerialNumber {
        high: 0,
        low: 0x2a02a,
    };
    register_application(&mut server, target, 2191, psn);
    let other = serial(0x29029);
    register_application(&mut server, asking, 2190, other);
    let _ = fetch(&mut server, asking, 2190);
    let _ = fetch(&mut server, target, 2191);
    for (operation, value, reason) in [
        (ShowHideOperation::HIDE, 2, 100),
        (ShowHideOperation(7), 3, 101),
    ] {
        let request = AppShowHideOp {
            operation,
            process: psn,
        };
        assert_eq!(status(&mut server, asking, 2190, &request), 0);
        assert!(fetch(&mut server, asking, 2190).is_empty());
        let told = fetch(&mut server, target, 2191);
        let [StreamRecord::Event(event)] = &told[..] else {
            panic!("{told:?}")
        };
        assert_eq!(event.event_type(), Some(EventType::PROCESS_NOTIFICATION));
        for (field, expected) in [
            (FieldId::PROCESS_NOTIFICATION, 0x10),
            (FieldId::UNKNOWN_65, 0),
            (FieldId::PROCESS_PSN_LOW, 0x2a02a),
            (FieldId::PROCESS_PSN_HIGH, 0),
            (FieldId::UNKNOWN_69, value),
            (FieldId::UNKNOWN_70, reason),
            (FieldId::PROCESS_PID, 2191),
            (FieldId::UNKNOWN_75, 3),
        ] {
            assert_eq!(event.get_int(field), Some(expected), "{field}");
        }
    }
}

/// The connections of two apps, of pid 2100 and 2101, with those numbers as their processes' serial numbers.
fn two_registered(server: &mut WindowServer<SharedMemory>) -> [ConnectionId; 2] {
    [2100, 2101].map(|pid| {
        let client = connect(server, pid, "com.apple.calculator");
        register_application(server, client, pid, serial(pid));
        let _ = fetch(server, client, pid);
        client
    })
}

const fn serial(low: u32) -> sugarplum_models::ProcessSerialNumber {
    sugarplum_models::ProcessSerialNumber { high: 0, low }
}

/// The status of an `AppShowHideOp` that app 2100 sends.
fn show_or_hide(
    server: &mut WindowServer<SharedMemory>,
    client: ConnectionId,
    operation: u32,
    low: u32,
) -> i32 {
    let request = sugarplum_skylight_protocol::connection::AppShowHideOp {
        operation: ShowHideOperation(operation),
        process: serial(low),
    };
    status(server, client, 2100, &request)
}

/// The operation, the number and the process of the request that an app takes.
fn take_request(
    server: &mut WindowServer<SharedMemory>,
    client: ConnectionId,
    pid: u32,
) -> [u32; 3] {
    let request = sugarplum_skylight_protocol::connection::DequeueHideOrShowServiceReq;
    let taken = ask(server, client, pid, 5, &request.encode());
    assert_eq!(retcode(&taken), 0);
    [12, 16, 24].map(|at| word(&taken, at))
}

fn complete_request(
    server: &mut WindowServer<SharedMemory>,
    client: ConnectionId,
    pid: u32,
    [_, id, _]: [u32; 3],
) {
    let request = sugarplum_skylight_protocol::connection::CompleteServiceReq {
        id: sugarplum_skylight_protocol::connection::ServiceRequestId(id),
        result: 0,
    };
    tell(server, client, pid, &request.encode());
}

#[test]
fn an_app_takes_only_the_latest_request_to_show_or_to_hide() {
    let mut server = server();
    let [asking, target] = two_registered(&mut server);
    let events = |server: &mut _| fetch(server, target, 2101).len();
    // 7 shows too. 5 does nothing, and neither does one for a process that does not exist.
    for (asked, taken, id) in [(7, 3, 4), (2, 2, 9), (3, 3, 12)] {
        assert_eq!(show_or_hide(&mut server, asking, asked, 2101), 0);
        assert_eq!(events(&mut server), 1);
        for nothing in [(5, 2101), (2, 999)] {
            assert_eq!(show_or_hide(&mut server, asking, nothing.0, nothing.1), 0);
        }
        // The same again is not told again while the first waits.
        assert_eq!(show_or_hide(&mut server, asking, asked, 2101), 0);
        assert_eq!(events(&mut server), 0);
        assert_eq!(take_request(&mut server, target, 2101), [taken, id, 2101]);
    }
    // A newer one replaces the one that waits, and comes again if the app asks once more.
    assert_eq!(show_or_hide(&mut server, asking, 2, 2101), 0);
    assert_eq!(show_or_hide(&mut server, asking, 3, 2101), 0);
    assert_eq!(events(&mut server), 2);
    assert_eq!(take_request(&mut server, target, 2101), [3, 16, 2101]);
    assert_eq!(take_request(&mut server, target, 2101), [3, 20, 2101]);
}

#[test]
fn an_app_that_takes_no_process_notifications_still_gets_the_latest_request() {
    use sugarplum_skylight_protocol::session::{ProcessNotificationMask, SetNotifications};
    let mut server = server();
    let [asking, target] = two_registered(&mut server);
    let nothing = SetNotifications {
        process: serial(2101),
        set: ProcessNotificationMask::empty(),
        clear: ProcessNotificationMask::all(),
    };
    tell(&mut server, target, 2101, &nothing.encode());
    assert_eq!(show_or_hide(&mut server, asking, 2, 2101), 0);
    assert!(fetch(&mut server, target, 2101).is_empty());
    let all = SetNotifications {
        process: serial(2101),
        set: ProcessNotificationMask::all(),
        clear: ProcessNotificationMask::empty(),
    };
    tell(&mut server, target, 2101, &all.encode());
    assert_eq!(show_or_hide(&mut server, asking, 3, 2101), 0);
    assert_eq!(fetch(&mut server, target, 2101).len(), 1);
    assert_eq!(take_request(&mut server, target, 2101)[0], 3);
}

#[test]
fn the_last_visible_app_can_not_be_hidden() {
    let mut server = server();
    let apps @ [asking, other] = two_registered(&mut server);
    let hide = |server: &mut _, low| show_or_hide(server, asking, 2, low);
    // One that was only asked to hide does not count as visible any more.
    assert_eq!(hide(&mut server, 2101), 0);
    assert_eq!(hide(&mut server, 2100), -600);
    let request = take_request(&mut server, other, 2101);
    // Until it says that it is done, it does.
    assert_eq!(hide(&mut server, 2100), 0);
    let _ = take_request(&mut server, asking, 2100);
    complete_request(&mut server, other, 2101, request);
    assert_eq!(hide(&mut server, 2100), -600);
    assert!(apps.map(|app| server.app_connection(app).unwrap().hidden) == [false, true]);
    assert_eq!(show_or_hide(&mut server, asking, 7, 2101), 0);
    let request = take_request(&mut server, other, 2101);
    complete_request(&mut server, other, 2101, request);
    assert!(!server.app_connection(other).unwrap().hidden);
    assert_eq!(hide(&mut server, 2100), 0);
}

/// A front app with a window under the pointer, and an app behind it. Nothing waits for either.
fn front_and_behind(server: &mut WindowServer<SharedMemory>) -> [(ConnectionId, u32); 2] {
    let (front, wid) = shaped_client(server, 60, 100, 100);
    let behind = connect(server, 61, "com.apple.finder");
    let presenting = render_server(server);
    let _ = set_context(server, front, 60, wid, 7);
    order(server, front, 60, wid, OrderPlace::Above);
    flush(server, presenting, wid, 100, 100);
    server.mark_presented((Pid(60), wid));
    let to_front = SetFrontProcess {
        process: ProcessSerialNumber::CURRENT_PROCESS,
        options: FrontOptions::empty(),
        window: WindowId::NONE,
    };
    assert_eq!(status(server, front, 60, &to_front), 0);
    let origin = server.find_window(wid).unwrap().rect().origin;
    server.place_pointer(DesktopPoint::new(origin.x + 10, origin.y + 10));
    let apps = [(front, 60), (behind, 61)];
    for (client, pid) in apps {
        let _ = fetch(server, client, pid);
    }
    apps
}

/// The kind and the number of each notification that waits for a connection, none of which may have a payload.
fn told(
    server: &mut WindowServer<SharedMemory>,
    (client, pid): (ConnectionId, u32),
) -> Vec<(NotificationKind, u32)> {
    let told = notifications(server, client, pid).into_iter();
    told.map(|told| {
        assert!(told.rest.is_empty(), "{told:?}");
        (told.kind, told.sequence)
    })
    .collect()
}

#[test]
fn every_connection_is_told_each_time_the_front_app_shows_the_cursor() {
    let mut server = server();
    let apps @ [(front, _), (behind, _)] = front_and_behind(&mut server);
    // It is told too, and not woken: it wants another kind.
    let interests = SetConnectionNotifyInterests {
        kinds: vec![NotificationKind::DOCK_RECT],
    };
    assert_eq!(status(&mut server, behind, 61, &interests), 0);
    let show = |server: &mut _, (client, pid), connection, reset| {
        let request = ShowCursor { connection, reset }.encode();
        let fx = send(server, client, pid, 5, PortKind::Session, &request);
        assert_eq!(retcode(&reply(&fx)), 0);
        fx
    };
    // For an app behind, no connection and one that does not exist nothing happens. Nor does it without `reset`, as no app
    // can have hidden the cursor.
    for (connection, reset) in [
        (behind, true),
        (ConnectionId(0), true),
        (ConnectionId(9999), true),
        (front, false),
    ] {
        for sender in apps {
            let fx = show(&mut server, sender, connection, reset);
            assert!(woken(&fx).is_empty());
        }
    }
    for app in apps {
        assert_eq!(told(&mut server, app), []);
    }

    // The connection in the message counts, not the sender's. The cursor was not hidden, so the screen stays as it is.
    for (sender, wakes) in [(apps[0], vec![front]), (apps[1], vec![])] {
        let fx = show(&mut server, sender, front, true);
        assert_eq!((woken(&fx), fx.redraw), (wakes, false));
    }
    let shown = NotificationKind::CURSOR_SHOWN;
    for app in apps {
        assert_eq!(told(&mut server, app), [(shown, 1), (shown, 2)]);
    }

    // It also ends the hiding of an obscured cursor, which the next move then does not do again.
    let obscure = ObscureCursor { connection: front };
    assert_eq!(status_on_session(&mut server, apps[0], &obscure), 0);
    assert_eq!(server.cursor_position(), None);
    assert!(show(&mut server, apps[0], front, true).redraw);
    assert_eq!(server.cursor_position(), Some(server.pointer_position()));
    let away = Input::MotionBy(DesktopVector::new(5.0, 0.0));
    let _ = server.input(away, HostTime::default());
    let hidden = NotificationKind::CURSOR_HIDDEN;
    for app in apps {
        assert_eq!(told(&mut server, app), [(hidden, 3), (shown, 4)]);
    }
}

#[test]
fn an_obscured_cursor_is_announced_once_and_so_is_the_move_that_shows_it() {
    let mut server = server();
    let apps @ [front, behind] = front_and_behind(&mut server);
    let step = || Input::MotionBy(DesktopVector::new(1.0, 0.0));
    let _ = server.input(step(), HostTime::default());
    // The app behind hides nothing, and a key press while the cursor is hidden already changes nothing.
    for app in [behind, front, front] {
        let obscure = ObscureCursor { connection: app.0 };
        assert_eq!(status_on_session(&mut server, app, &obscure), 0);
    }
    let hidden = NotificationKind::CURSOR_HIDDEN;
    for app in apps {
        assert_eq!(told(&mut server, app), [(hidden, 1)]);
    }

    // Motion that leads nowhere shows nothing.
    let here = server.pointer_position();
    let _ = server.input(Input::Motion(here), HostTime::default());
    assert_eq!(told(&mut server, front), []);
    let there = DesktopPoint::new(here.x + 1, here.y);
    for input in [Input::Motion(there), step(), step()] {
        let _ = server.input(input, HostTime::default());
    }
    // The front app finds all of it in one fetch, and the other only what is for all.
    let records = fetch(&mut server, front.0, front.1);
    let moves = records.iter().filter_map(StreamRecord::as_event);
    let moves = moves.filter(|event| event.event_type() == Some(EventType::MOUSE_MOVED));
    assert_eq!(moves.count(), 3);
    let shown = (NotificationKind::CURSOR_SHOWN, 2);
    let notified = records.iter().filter_map(|record| match record {
        StreamRecord::Notification(told) => Some((told.kind, told.sequence)),
        StreamRecord::Event(_) => None,
    });
    assert_eq!(notified.collect::<Vec<_>>(), [shown]);
    assert_eq!(told(&mut server, behind), [shown]);
}

/// The status of a request on the session port.
fn status_on_session(
    server: &mut WindowServer<SharedMemory>,
    (client, pid): (ConnectionId, u32),
    request: &impl RequestMessage,
) -> i32 {
    let port = PortKind::Session;
    retcode(&reply(&send(
        server,
        client,
        pid,
        5,
        port,
        &request.encode(),
    )))
}
