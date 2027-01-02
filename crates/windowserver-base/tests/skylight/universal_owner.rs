//! What Dock may do to the windows of other apps, as the session's universal owner.

use euclid::{Transform2D, size2};
use sugarplum_ipc::relay::ToRelay;
use sugarplum_models::{
    ConnectionId, DesktopPoint, DisplayChangedSeed, FrontOptions, GroupOrdering, OrderMode,
    OrderPlace, Pid, PortKind, ProcessSerialNumber, StatusItemRegistration, SurfaceId,
    TransformPlacement, WindowId, WindowLevel, WindowTags,
};
use sugarplum_skylight_protocol::backing::{GetWindowBackingInfo, GetWindowBackingPort};
use sugarplum_skylight_protocol::connection::event_stream::StreamRecord;
use sugarplum_skylight_protocol::fields::Seconds;
use sugarplum_skylight_protocol::message::Message;
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::session::{SetFrontProcess, SetUniversalOwner};
use sugarplum_skylight_protocol::surface::{AddSurface, OrderSurface, RemoveSurface};
use sugarplum_skylight_protocol::transaction::{Operation, OperationList, TransactionCommitAsync};
use sugarplum_skylight_protocol::window::{
    AddWindowToWindowMovementGroup, AddWindowToWindowOrderingGroup, ClearWindowMovementGroup,
    MoveWindowOnMatchingDisplayChangedSeed, OrderWindow, OrderWindowList,
    PackagesGetWindowConstraints, PackagesSetWindowConstraints, PropertyValue,
    RemoveWindowFromWindowMovementGroup, RemoveWindowFromWindowOrderingGroup,
    SetWindowHasKeyAppearance, SetWindowHasMainAppearance, SetWindowLevel, SetWindowListAlpha,
    SetWindowListTags, SetWindowProperty, SetWindowTransform, ShapeWindow, WindowOrder,
};
use sugarplum_windowserver_base::limits::{
    MAX_PROPERTIES_PER_CONNECTION, MAX_PROPERTIES_PER_WINDOW,
};
use sugarplum_windowserver_base::{Outgoing, ToClient, Window, WindowServer};

use crate::support::{
    SharedMemory, ask, client_window, connect, fetch, flush, order, register_application, release,
    render_server, reply, retcode, send, server, set_context, shaped_client, status, window_region,
    word,
};

type Server = WindowServer<SharedMemory>;

const TEXTEDIT: u32 = 1220;
const DOCK: u32 = 1225;
const FINDER: u32 = 1226;

/// A connection of Dock's that is the universal owner.
fn dock(server: &mut Server) -> ConnectionId {
    let dock = connect(server, DOCK, "com.apple.dock");
    assert_eq!(status(server, dock, DOCK, &SetUniversalOwner), 0);
    dock
}

const fn order_to(window: WindowId, mode: OrderMode) -> OrderWindow {
    let against = WindowId::NONE;
    OrderWindow {
        window,
        mode,
        against,
    }
}

#[test]
fn an_app_hears_the_same_of_its_window_whether_dock_or_the_app_itself_orders_it() {
    /// What one order did: what each connection is sent besides the reply, the events of the two apps, and the front app.
    type Effects = (Vec<String>, [Vec<StreamRecord>; 2], Option<Pid>);

    /// TextEdit is in front of Finder, and its window is ordered out and in again.
    fn minimize_and_restore(by_dock: bool) -> [Effects; 2] {
        let mut server = server();
        let presenting = render_server(&mut server);
        let apps = [(FINDER, 0x2002), (TEXTEDIT, 0x3003)].map(|(pid, low)| {
            let (client, window) = shaped_client(&mut server, pid, 100, 100);
            let process = ProcessSerialNumber { high: 0, low };
            register_application(&mut server, client, pid, process);
            let _ = set_context(&mut server, client, pid, window, 7);
            flush(&mut server, presenting, window, 100, 100);
            server.mark_presented((Pid(pid), window));
            order(&mut server, client, pid, window, OrderPlace::Above);
            let to_front = SetFrontProcess {
                process,
                options: FrontOptions::empty(),
                window: WindowId::NONE,
            };
            assert_eq!(status(&mut server, client, pid, &to_front), 0);
            (client, pid, window)
        });
        let [_, (textedit, _, window)] = apps;
        let dock = dock(&mut server);
        for (client, pid, _) in apps {
            let _ = fetch(&mut server, client, pid);
        }
        let (sender, pid) = if by_dock {
            (dock, DOCK)
        } else {
            (textedit, TEXTEDIT)
        };
        [OrderMode::OUT, OrderMode::ABOVE].map(|mode| {
            let request = order_to(window, mode).encode();
            let fx = send(&mut server, sender, pid, 5, PortKind::Connection, &request);
            assert!(fx.redraw);
            let sent = fx.deliveries.iter();
            let sent =
                sent.filter(|sent| !matches!(sent.message, ToClient::Relay(ToRelay::Reply { .. })));
            let sent = sent.map(|sent| format!("{sent:?}")).collect();
            let events = apps.map(|(client, pid, _)| fetch(&mut server, client, pid));
            let shown = server
                .find_window(window)
                .is_some_and(Window::is_ordered_in);
            assert_eq!(shown, mode != OrderMode::OUT);
            (sent, events, server.active_pid())
        })
    }
    let itself = minimize_and_restore(false);
    // Finder comes to the front, and both apps are told.
    let (sent, events, front) = &itself[0];
    assert_eq!(*front, Some(Pid(FINDER)));
    assert!(!sent.is_empty() && events.iter().all(|events| !events.is_empty()));
    assert_eq!(minimize_and_restore(true), itself);
}

/// Requests that change a window, and the status of each for a client that may not. A status of 0 is that of a request which says
/// nothing of it.
///
/// Before them `sheet` and `menu` are attached to the window, and it has the surface `surface`.
fn changes(
    window: WindowId,
    [sheet, menu]: [WindowId; 2],
    surface: SurfaceId,
) -> Vec<(Vec<u8>, i32)> {
    let tags = |clear| SetWindowListTags {
        windows: vec![window],
        tags: WindowTags::from_bits_retain(4),
        clear,
    };
    let list = OrderWindowList {
        windows: vec![WindowOrder {
            window,
            mode: OrderMode::OUT,
            against: WindowId::NONE,
        }],
    };
    let property = SetWindowProperty {
        window,
        key: "DockProxyPSNLoHack".into(),
        value: PropertyValue::Bool(true),
    };
    let constraints = PackagesSetWindowConstraints {
        window,
        min: size2(1.0, 1.0),
        max: size2(2.0, 3.0),
        size: size2(4.0, 5.0),
    };
    let level = Operation::SetLevel {
        window,
        level: WindowLevel::FLOATING,
    };
    let transaction = TransactionCommitAsync {
        list: OperationList::write(&[level]),
    };
    let own_level = SetWindowLevel {
        window,
        level: WindowLevel::NORMAL,
    };
    let place = MoveWindowOnMatchingDisplayChangedSeed {
        window,
        origin: DesktopPoint::new(118, 54),
        seed: DisplayChangedSeed(4),
    };
    let alpha = SetWindowListAlpha {
        window,
        opacity: 0.25,
        duration: Seconds::from_secs_f32(0.0),
    };
    let transform = SetWindowTransform {
        placement: TransformPlacement(0x800_0000),
        options: 0,
        window,
        transform: Transform2D::new(2.0, 0.0, 0.0, 2.0, -20.0, -40.0),
    };
    let order_surface = OrderSurface {
        window,
        surface,
        place: OrderMode::ABOVE,
        against: SurfaceId::NONE,
    };
    let detach = RemoveWindowFromWindowMovementGroup {
        parent: window,
        window: sheet,
    };
    assert_ne!(sheet, menu, "one is left for the next request");
    let detach_all = ClearWindowMovementGroup { window };
    vec![
        (tags(false).encode(), 1000),
        (tags(true).encode(), 1000),
        (order_to(window, OrderMode::ABOVE).encode(), 1000),
        (list.encode(), 1000),
        (property.encode(), -304),
        (constraints.encode(), -304),
        (transaction.encode(), 0),
        (own_level.encode(), -304),
        (place.encode(), -304),
        (shape(window, 200, 50).encode(), -304),
        (alpha.encode(), -304),
        (transform.encode(), -304),
        (AddSurface { window }.encode(), 1000),
        (order_surface.encode(), 0),
        (RemoveSurface { window, surface }.encode(), 1000),
        (detach.encode(), 0),
        (detach_all.encode(), 0),
    ]
}

/// A request that gives a window this size.
fn shape(window: WindowId, width: i32, height: i32) -> ShapeWindow {
    ShapeWindow {
        window,
        shape: window_region(width, height),
        unknown_72: 1,
        unknown_76: 0,
        second_shape: Vec::new(),
    }
}

/// The state of a window that requests change.
fn state(server: &Server, window: WindowId) -> String {
    let window = server.find_window(window).unwrap();
    let levels = (window.level(), window.own_level());
    let drawn = (
        window.is_ordered_in(),
        window.rect(),
        window.alpha(),
        window.main_transform(),
    );
    let held = (window.tags(), window.surfaces(), window.attributes());
    format!("{levels:?} {drawn:?} {held:?}")
}

#[test]
fn only_the_universal_owner_changes_the_windows_of_other_apps() {
    /// Who sends the [`changes`].
    #[derive(Clone, Copy)]
    enum Sender {
        /// The app whose windows they are about.
        Owner,
        /// An app that is not the universal owner.
        Stranger,
        /// Dock, which is.
        Dock,
        /// A new Dock that did not ask for it, after that one is gone.
        NextDock,
        /// The same, which asked.
        NextDockThatAsked,
    }

    /// The statuses of the [`changes`] to a window of TextEdit's, and the state before them and after each.
    fn change(sender: Sender) -> (Vec<i32>, Vec<String>) {
        let mut server = server();
        let (app, window) = shaped_client(&mut server, TEXTEDIT, 100, 100);
        let attached = [(); 2].map(|()| client_window(&mut server, app, TEXTEDIT));
        for member in attached {
            let attach = AddWindowToWindowMovementGroup {
                parent: window,
                window: member,
            };
            assert_eq!(status(&mut server, app, TEXTEDIT, &attach), 0);
        }
        let added = ask(
            &mut server,
            app,
            TEXTEDIT,
            5,
            &AddSurface { window }.encode(),
        );
        let surface = SurfaceId(word(&added, 12));
        let stranger = connect(&mut server, FINDER, "com.apple.finder");
        let first_dock = dock(&mut server);
        let (client, pid) = match sender {
            Sender::Owner => (app, TEXTEDIT),
            Sender::Stranger => (stranger, FINDER),
            Sender::Dock => (first_dock, DOCK),
            Sender::NextDock => {
                let _ = server.disconnect(first_dock);
                (connect(&mut server, DOCK, "com.apple.dock"), DOCK)
            }
            Sender::NextDockThatAsked => {
                let _ = server.disconnect(first_dock);
                (dock(&mut server), DOCK)
            }
        };
        let all = |server: &Server| {
            let windows = [window, attached[0], attached[1]];
            windows.map(|window| state(server, window)).join("\n")
        };
        let mut states = vec![all(&server)];
        let mut statuses = Vec::new();
        for (request, _) in changes(window, attached, surface) {
            statuses.push(retcode(&ask(&mut server, client, pid, 5, &request)));
            states.push(all(&server));
        }
        (statuses, states)
    }

    let (statuses, states) = change(Sender::Owner);
    assert!(statuses.iter().all(|&status| status == 0), "{statuses:?}");
    for (index, pair) in states.windows(2).enumerate() {
        assert_ne!(pair[0], pair[1], "request {index} changes nothing");
    }
    // It does what the owner does. The right goes with its connection, and the next Dock has to ask for it.
    for sender in [Sender::Dock, Sender::NextDockThatAsked] {
        assert_eq!(change(sender), (statuses.clone(), states.clone()));
    }
    let any = WindowId::NONE;
    let refusals = changes(any, [any, WindowId(1)], SurfaceId::NONE);
    let refusals: Vec<i32> = refusals.iter().map(|&(_, refusal)| refusal).collect();
    for sender in [Sender::Stranger, Sender::NextDock] {
        let (statuses, after) = change(sender);
        assert_eq!(statuses, refusals);
        assert!(after.iter().all(|state| *state == states[0]));
    }
}

#[test]
fn the_universal_owner_reads_the_constraints_of_a_window() {
    let mut server = server();
    let (app, window) = shaped_client(&mut server, TEXTEDIT, 100, 100);
    let stranger = connect(&mut server, FINDER, "com.apple.finder");
    let dock = dock(&mut server);
    let set = PackagesSetWindowConstraints {
        window,
        min: size2(100.0, 70.0),
        max: size2(900.0, 800.0),
        size: size2(601.0, 491.0),
    };
    assert_eq!(status(&mut server, app, TEXTEDIT, &set), 0);
    let request = PackagesGetWindowConstraints { window }.encode();
    let mut read = |client, pid| ask(&mut server, client, pid, 5, &request);
    let owners = read(app, TEXTEDIT);
    assert_eq!(read(dock, DOCK), owners);
    assert_ne!(read(stranger, FINDER), owners);
}

#[test]
fn an_app_is_sent_the_new_memory_when_dock_resizes_its_window() {
    /// Who is told what of a memory object.
    fn memory(fx: &Outgoing) -> Vec<(ConnectionId, &ToClient)> {
        let sent = fx.deliveries.iter().map(|sent| (sent.to, &sent.message));
        sent.filter(|(_, message)| {
            matches!(
                message,
                ToClient::Relay(
                    ToRelay::MemoryCreate { .. }
                        | ToRelay::MemoryWrite { .. }
                        | ToRelay::MemoryDestroy { .. }
                )
            )
        })
        .collect()
    }
    let mut server = server();
    let (app, window) = shaped_client(&mut server, TEXTEDIT, 100, 100);
    let stranger = connect(&mut server, FINDER, "com.apple.finder");
    let dock = dock(&mut server);
    let [info, pixels] = [
        GetWindowBackingInfo { window }.encode(),
        GetWindowBackingPort { window }.encode(),
    ]
    .map(|request| {
        let answer = ask(&mut server, app, TEXTEDIT, 5, &request);
        Message::parse(&answer).unwrap().port(0).unwrap()
    });
    let request = shape(window, 200, 50).encode();
    let refused = send(
        &mut server,
        stranger,
        FINDER,
        5,
        PortKind::Connection,
        &request,
    );
    assert_eq!(retcode(&reply(&refused)), -304);
    assert!(memory(&refused).is_empty());

    let resized = send(&mut server, dock, DOCK, 5, PortKind::Connection, &request);
    assert_eq!(retcode(&reply(&resized)), 0);
    let sent = memory(&resized);
    let [
        (
            first,
            ToClient::Relay(ToRelay::MemoryWrite {
                handle: written, ..
            }),
        ),
        (second, ToClient::Relay(ToRelay::MemoryDestroy { handle: gone })),
    ] = sent[..]
    else {
        panic!("{sent:?}")
    };
    assert_eq!((first, second), (app, app));
    assert_eq!((*written, *gone), (info, pixels));
}

#[test]
fn the_universal_owner_makes_no_status_item_of_another_apps_window_and_ends_none() {
    let mut server = server();
    let (app, window) = shaped_client(&mut server, TEXTEDIT, 20, 20);
    let dock = dock(&mut server);
    let register = Operation::RegisterStatusItem {
        window,
        display: None,
        registration: StatusItemRegistration::default(),
    };
    let unregister = Operation::UnregisterStatusItem { window };
    // The status says nothing of an operation that is skipped.
    let commit = |server: &mut Server, client, pid, operation: &Operation| {
        let list = OperationList::write(std::slice::from_ref(operation));
        let request = TransactionCommitAsync { list };
        assert_eq!(status(server, client, pid, &request), 0);
        let item = server.status_item((Pid(TEXTEDIT), window));
        (item.is_some(), state(server, window))
    };
    let before = (false, state(&server, window));
    assert_eq!(commit(&mut server, dock, DOCK, &register), before);
    let item = commit(&mut server, app, TEXTEDIT, &register);
    assert!(item.0 && item != before);
    assert_eq!(commit(&mut server, dock, DOCK, &unregister), item);
    assert!(!commit(&mut server, app, TEXTEDIT, &unregister).0);
}

#[test]
fn the_universal_owner_has_no_more_rights_than_others_in_some_requests() {
    let mut server = server();
    let (app, window) = shaped_client(&mut server, TEXTEDIT, 100, 100);
    let sheet = client_window(&mut server, app, TEXTEDIT);
    let (_, docks) = shaped_client(&mut server, DOCK, 100, 100);
    let dock = dock(&mut server);
    let key = SetWindowHasKeyAppearance { window, key: true };
    let main = SetWindowHasMainAppearance { window, main: true };
    let attach = AddWindowToWindowOrderingGroup {
        window: sheet,
        place: GroupOrdering::Above,
        parent: window,
    };
    let detach = RemoveWindowFromWindowOrderingGroup { window: sheet };
    let each = |server: &mut Server, client, pid| {
        [
            status(server, client, pid, &key),
            status(server, client, pid, &main),
            status(server, client, pid, &attach),
            status(server, client, pid, &detach),
        ]
    };
    assert_eq!(each(&mut server, dock, DOCK), [-304; 4]);
    // Not even for a window of another connection of its process.
    let siblings = SetWindowHasKeyAppearance {
        window: docks,
        key: true,
    };
    assert_eq!(status(&mut server, dock, DOCK, &siblings), -304);
    assert_eq!(each(&mut server, app, TEXTEDIT), [0; 4]);
    // Nor does it release a window.
    let _ = release(&mut server, dock, DOCK, window);
    assert!(server.find_window(window).is_some());
}

#[test]
fn the_universal_owner_attaches_a_window_of_one_app_to_one_of_another() {
    let mut server = server();
    let (_, parent) = shaped_client(&mut server, TEXTEDIT, 100, 100);
    let (finder, window) = shaped_client(&mut server, FINDER, 100, 100);
    let dock = dock(&mut server);
    let attach = AddWindowToWindowMovementGroup { parent, window };
    let attached = |server: &Server| {
        let tags = server.find_window(window).unwrap().tags();
        tags.contains(WindowTags::MOVES_WITH_PARENT)
    };
    assert_eq!(status(&mut server, finder, FINDER, &attach), 0);
    assert!(!attached(&server));
    assert_eq!(status(&mut server, dock, DOCK, &attach), 0);
    assert!(attached(&server));
}

#[test]
fn a_property_that_dock_sets_counts_for_the_app_whose_window_it_is() {
    let mut server = server();
    let (app, first) = shaped_client(&mut server, TEXTEDIT, 100, 100);
    let dock = dock(&mut server);
    let property = |window, index: usize| SetWindowProperty {
        window,
        key: format!("{index}").into(),
        value: PropertyValue::Bool(true),
    };
    let mut window = first;
    for index in 0..MAX_PROPERTIES_PER_CONNECTION {
        if index > 0 && index.is_multiple_of(MAX_PROPERTIES_PER_WINDOW) {
            window = client_window(&mut server, app, TEXTEDIT);
        }
        let set = property(window, index);
        assert_eq!(status(&mut server, app, TEXTEDIT, &set), 0);
    }
    let last = client_window(&mut server, app, TEXTEDIT);
    assert_eq!(status(&mut server, dock, DOCK, &property(last, 0)), 1000);
    // One that is there already is only changed.
    assert_eq!(status(&mut server, dock, DOCK, &property(first, 0)), 0);
}
