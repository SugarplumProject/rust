//! What Calculator on Apple's SkyLight asks for while a menu opens and closes: ordering, finding the window at a point,
//! Spaces, hot keys and closing windows. At the end is what TextEdit asks for besides, while its window opens and is resized,
//! and how Finder names its desktop window.
//!
//! `fixtures/calculator-menu.txt` has the recorded requests of the first menu of `goal27-mig-menu3`, in the same form as
//! `calculator-windows.txt`.

#[path = "support/relay.rs"]
mod relay;
#[path = "support/shared_memory.rs"]
mod shared_memory;

use rustc_hash::FxHashMap;
use sugarplum_ipc::Hello;
use sugarplum_ipc::relay::{FromRelay, ToRelay};
use sugarplum_ipc::render_server::ToRenderServer;
use sugarplum_models::{
    BackingType, ConnectionId, DesktopPoint, DesktopSize, DisplayChangedSeed, DisplayId,
    DisplayScale, DisplayUuid, EventFlags, FrontOptions, HostTime, HotKeyId, LayerContextId,
    MessageId, OrderMode, Pid, PixelSize, PortHandle, PortKind, ProcessSerialNumber, Seq, SpaceId,
    TransformPlacement, VirtualKeycode, WindowBox, WindowId, WindowLevel, WindowRole, WindowTags,
};
use sugarplum_skylight_protocol::body::Text;
use sugarplum_skylight_protocol::connection::{
    ConnectionSetSpinning, ForceWaitCursorActive, GetSymbolicHotKeyRepresentation,
    GetSymbolicHotKeyValue, GetSymbolicHotKeyValuesAndStates, HotKeyNumber, HotKeyOptions,
    IsSymbolicHotKeyEnabled, KeyEquivalent, ObscureCursor, RemoveHotKey, SetHotKey,
    SetPressureConfigurationOverride, SetSymbolicHotKeyEnabled, ShowCursor,
};
use sugarplum_skylight_protocol::displays::AcceleratorForDisplayNumber;
use sugarplum_skylight_protocol::displays::display_state::DisplayUnit;
use sugarplum_skylight_protocol::fields::{DisplayIdentifier, Seconds, WideBool};
use sugarplum_skylight_protocol::formats::plist::{PropertyList, Value};
use sugarplum_skylight_protocol::formats::region::Region;
use sugarplum_skylight_protocol::handshake::NewConnectionPort;
use sugarplum_skylight_protocol::menu_bar::{
    GetRevealedMenuBarBounds, SetActiveMenuBarDisplayIdentifier,
};
use sugarplum_skylight_protocol::message::{Descriptor, Message};
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::session::SessionUser;
use sugarplum_skylight_protocol::session::{SetFrontProcess, SetUniversalOwner};
use sugarplum_skylight_protocol::spaces::{
    CopyWindowsWithOptionsAndTags, ManagedDisplayCurrentSpaceAllowsWindow,
    ManagedDisplayGetCurrentSpace, ManagedDisplaySetRoleWindow, SpaceCopyManagedShape,
    SpaceCopyName, SpaceGetType, WindowListOptions,
};
use sugarplum_skylight_protocol::transaction::{
    Operation, OperationList, TransactionCommitAsync, TransactionCommitSync,
};
use sugarplum_skylight_protocol::window::{
    BlockWindowOrdering, CreateWindow, FindWindow, GetWindowLevel, GetWindowOwner,
    GetWindowRightHolder, GetWindowSnappingRects2, GetWindowTags, GetWindowTransform,
    MoveWindowOnMatchingDisplayChangedSeed, OrderWindow, OrderWindowList, SetMouseFocusWindow,
    SetWindowLayerContext, SetWindowLevel, SetWindowListAlpha, SetWindowListTags,
    SetWindowTransform, ShapeWindow, TerminateWindow, WindowOrder, WindowRight,
    WindowRoutingRecordsForScreenLocation,
};
use sugarplum_windowserver_base::limits::MAX_OPERATIONS;
use sugarplum_windowserver_base::limits::MAX_OWN_HOT_KEYS_PER_CONNECTION;
use sugarplum_windowserver_base::{Config, Input, Outgoing, Peer, ToClient, WindowServer};

use crate::relay::relay_socket;
use shared_memory::{SharedMemory, present_frame};

type Server = WindowServer<SharedMemory>;

fn server() -> Server {
    let config = Config {
        desktop: DesktopSize::new(1280, 800),
        scale: DisplayScale::new(1),
        hotkeys: false,
    };
    WindowServer::new(config, SessionUser::default(), SharedMemory::default())
}

/// A client's socket and process.
#[derive(Clone, Copy)]
struct Client {
    id: ConnectionId,
    pid: Pid,
}

fn send(server: &mut Server, client: Client, port: PortKind, seq: u32, payload: &[u8]) -> Outgoing {
    let message = FromRelay::Request {
        pid: client.pid,
        token: (seq != 0).then_some(Seq(seq)),
        port,
        msgh_id: Message::parse(payload).unwrap().header.id,
        payload: payload.to_vec(),
    };
    server.handle(client.id, message)
}

fn socket(server: &mut Server, pid: u32) -> Client {
    Client {
        id: relay_socket(server),
        pid: Pid(pid),
    }
}

fn connect(server: &mut Server, pid: u32) -> Client {
    let client = socket(server, pid);
    let hello = NewConnectionPort {
        event_port: PortHandle(3),
        bundle: "com.apple.calculator".into(),
        unknown_56: 0,
        unknown_60: 0,
        unknown_64: 1,
    };
    let _ = send(server, client, PortKind::Session, 1, &hello.encode());
    client
}

/// The render server, attached.
fn render_server(server: &mut Server) -> ConnectionId {
    let render_server = server.connect(Peer::RenderServer(Pid(900))).unwrap();
    let _ = server.handle(render_server, Hello::RenderServer);
    render_server
}

/// Make `client`'s process the front app.
fn activate(server: &mut Server, client: Client) {
    let front = SetFrontProcess {
        process: ProcessSerialNumber::CURRENT_PROCESS,
        options: FrontOptions::empty(),
        window: WindowId::NONE,
    };
    assert_eq!(status(&call(server, client, &front)), 0);
}

fn reply(fx: &Outgoing) -> Vec<u8> {
    let mut replies = fx
        .deliveries
        .iter()
        .filter(|delivery| matches!(delivery.message, ToClient::Relay(ToRelay::Reply { .. })));
    let (Some(delivery), None) = (replies.next(), replies.next()) else {
        panic!("expected one reply in {:?}", fx.deliveries)
    };
    let ToClient::Relay(ToRelay::Reply { payload, .. }) = &delivery.message else {
        unreachable!("only replies were kept")
    };
    payload.clone()
}

/// The reply to a request on the connection port.
fn call(server: &mut Server, client: Client, request: &impl RequestMessage) -> Vec<u8> {
    let fx = send(server, client, PortKind::Connection, 9, &request.encode());
    reply(&fx)
}

/// The words of the reply to a request on the session port, after the NDR record.
fn ask(server: &mut Server, client: Client, request: &impl RequestMessage) -> Vec<u32> {
    words(&reply(&send(
        server,
        client,
        PortKind::Session,
        9,
        &request.encode(),
    )))
}

/// The words of a reply that is not complex, from the status on.
fn words(reply: &[u8]) -> Vec<u32> {
    assert!(!Message::parse(reply).unwrap().header.complex());
    reply[32..]
        .as_chunks()
        .0
        .iter()
        .map(|&word| u32::from_le_bytes(word))
        .collect()
}

/// The status of a reply that has nothing else.
fn status(reply: &[u8]) -> u32 {
    let [status] = words(reply)[..] else {
        panic!("more than a status in {reply:02x?}")
    };
    status
}

/// The window ids of a `CopyWindowsWithOptionsAndTags` reply, or its status if it is refused.
fn listed(reply: &[u8]) -> Result<Vec<WindowId>, u32> {
    let message = Message::parse(reply).unwrap();
    if !message.header.complex() {
        return Err(status(reply));
    }
    let [Descriptor::Ool { .. }] = &message.descriptors[..] else {
        panic!("expected one list in {reply:02x?}")
    };
    // The one region is the whole blob.
    let ids: Vec<_> = message
        .blob
        .as_chunks()
        .0
        .iter()
        .map(|&id| WindowId(u32::from_le_bytes(id)))
        .collect();
    let count = u32::from_le_bytes(message.body[8..12].try_into().unwrap());
    assert_eq!(count as usize, ids.len());
    Ok(ids)
}

fn region(width: i32, height: i32) -> Region<sugarplum_models::WindowLocal> {
    Region::from_box(WindowBox::new(
        euclid::point2(0, 0),
        euclid::point2(width, height),
    ))
}

/// A new window and the page its state goes in.
fn create(server: &mut Server, client: Client) -> (WindowId, PortHandle) {
    let request = CreateWindow {
        backing: BackingType::BUFFERED,
        shape: region(0, 0).cast_unit(),
        flags: 0x94,
        tags: WindowTags::empty(),
        unknown_72: 0,
    };
    let created = call(server, client, &request);
    let message = Message::parse(&created).unwrap();
    let [Descriptor::Port { handle, .. }] = message.descriptors[..] else {
        panic!("expected one port in {created:02x?}")
    };
    // The id is the first word after the NDR record.
    let wid = u32::from_le_bytes(message.body[8..12].try_into().unwrap());
    (WindowId(wid), handle)
}

/// A window at a place, with a first frame, that is not ordered in.
fn window(
    server: &mut Server,
    client: Client,
    render_server: ConnectionId,
    (x, y): (i32, i32),
    (width, height): (i32, i32),
) -> WindowId {
    let (window, _) = create(server, client);
    let shape = ShapeWindow {
        window,
        shape: region(width, height),
        unknown_72: 1,
        unknown_76: 0,
        second_shape: Vec::new(),
    };
    assert_eq!(status(&call(server, client, &shape)), 0);
    let place = MoveWindowOnMatchingDisplayChangedSeed {
        window,
        origin: DesktopPoint::new(x, y),
        seed: DisplayChangedSeed(4),
    };
    let _ = call(server, client, &place);
    let size = PixelSize::new(width as u32, height as u32);
    draw(server, client, render_server, window, size);
    window
}

/// Show a layer context in a window, and present its first frame.
fn draw(
    server: &mut Server,
    client: Client,
    render_server: ConnectionId,
    wid: WindowId,
    size: PixelSize,
) {
    let context = SetWindowLayerContext {
        window: wid,
        context: LayerContextId(7),
    };
    assert_eq!(status(&call(server, client, &context)), 0);
    let _ = present_frame(server, render_server, wid, size, &[]);
    server.mark_presented((client.pid, wid));
}

fn order(
    server: &mut Server,
    client: Client,
    window: WindowId,
    mode: i32,
    against: WindowId,
) -> u32 {
    let request = OrderWindow {
        window,
        mode: mode.into(),
        against,
    };
    status(&call(server, client, &request))
}

fn commit(server: &mut Server, client: Client, list: Vec<u8>) {
    let answered = call(server, client, &TransactionCommitAsync { list });
    assert_eq!(status(&answered), 0);
}

/// Order several windows at once, each to a mode and against no other. The answer has one status.
fn order_list(server: &mut Server, client: Client, windows: &[(WindowId, i32)]) -> Outgoing {
    let windows = windows.iter().map(|&(window, mode)| WindowOrder {
        window,
        mode: mode.into(),
        against: WindowId::NONE,
    });
    let request = OrderWindowList {
        windows: windows.collect(),
    };
    send(server, client, PortKind::Connection, 9, &request.encode())
}

/// `FindWindow`: the point in the window, the window and its owner, after a status that is always 0.
fn find(server: &mut Server, client: Client, x: i32, y: i32, start: (WindowId, i32)) -> [u32; 4] {
    let request = FindWindow {
        start: start.0,
        relation: start.1.into(),
        point: DesktopPoint::new(x, y),
        unknown_48: 1,
        unknown_52: 0,
    };
    let [0, x, y, wid, owner] = words(&call(server, client, &request))[..] else {
        panic!("not a FindWindow reply")
    };
    [x, y, wid, owner]
}

const FRONT: (WindowId, i32) = (WindowId::NONE, 0);
/// What `FindWindow` answers when no window is at the point.
const NOTHING: [u32; 4] = [0x8000_0000, 0x8000_0000, 0, 0];

/// The windows on screen, back to front.
fn on_screen(server: &Server) -> Vec<WindowId> {
    let windows = server.visible_windows();
    windows.map(|win| win.wid()).collect()
}

/// The recorded requests with their ids.
fn recorded_menu() -> Vec<(MessageId, Vec<u8>)> {
    let hex = |text: &str| -> Vec<u8> {
        text.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u8::from_str_radix(str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    };
    include_str!("fixtures/calculator-menu.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let mut fields = line.split(' ');
            let id = MessageId(fields.next().unwrap().parse().unwrap());
            (id, hex(fields.next().unwrap()))
        })
        .collect()
}

#[test]
fn a_menu_opens_over_the_bar_and_the_app_closes_and_opens_again() {
    let mut server = server();
    let app = connect(&mut server, 100);
    let presenting = render_server(&mut server);
    let main = window(&mut server, app, presenting, (200, 0), (232, 321));
    assert_eq!(order(&mut server, app, main, 1, WindowId::NONE), 0);
    activate(&mut server, app);
    // The menu covers a part of the bar and a part of the app's window.
    let menu = window(&mut server, app, presenting, (210, 10), (150, 100));
    assert_eq!(on_screen(&server), [main]);
    let own = |x, y, wid: WindowId| [x, y, wid.0, app.id.0];
    for _ in 0..2 {
        let open = [
            Operation::SetLevel {
                window: menu,
                level: WindowLevel::POP_UP_MENU,
            },
            Operation::Order {
                window: menu,
                mode: OrderMode::ABOVE,
                against: WindowId::NONE,
            },
        ];
        commit(&mut server, app, OperationList::write(&open));
        assert_eq!(on_screen(&server), [main, menu]);
        let key = (app.pid, menu);
        let level = server.window(key).unwrap().level();
        assert_eq!(i32::from(level), 101);
        // On the bar, and under it: the menu is hit in both, then what it covers.
        assert_eq!(
            find(&mut server, app, 220, 15, FRONT),
            own(10, 5, menu),
            "over the bar"
        );
        assert_eq!(find(&mut server, app, 220, 50, FRONT), own(10, 40, menu));
        assert_eq!(
            find(&mut server, app, 220, 15, (menu, -1)),
            own(220, 15, WindowId::MENU_BAR)
        );
        assert_eq!(
            find(&mut server, app, 220, 15, (WindowId::MENU_BAR, -1)),
            own(20, 15, main)
        );

        let request = OrderWindow {
            window: menu,
            mode: OrderMode::OUT,
            against: WindowId::NONE,
        };
        let fx = send(&mut server, app, PortKind::Connection, 9, &request.encode());
        assert_eq!(status(&reply(&fx)), 0);
        assert!(fx.redraw);
        // The window lives on, so the render server is not told that it is gone.
        assert!(!fx.deliveries.iter().any(|delivery| matches!(
            delivery.message,
            ToClient::RenderServer(ToRenderServer::WindowGone { .. })
        )));
        assert_eq!(on_screen(&server), [main]);
        assert_eq!(
            server
                .drawn_windows()
                .map(|win| win.wid())
                .collect::<Vec<_>>(),
            [main]
        );
        assert_eq!(find(&mut server, app, 220, 50, FRONT), own(20, 50, main));
        assert_eq!(
            find(&mut server, app, 220, 15, FRONT),
            own(220, 15, WindowId::MENU_BAR)
        );
        // The app orders it out again a moment later.
        assert_eq!(order(&mut server, app, menu, 0, WindowId::NONE), 0);
    }
}

#[test]
fn the_menu_bar_window_has_an_owner_a_level_and_a_transform_and_nothing_else() {
    /// The word that is always 0 and the six reals, as bits: a -0 is not a 0.
    fn transform(
        server: &mut Server,
        client: Client,
        window: WindowId,
        placement: i32,
    ) -> Vec<u32> {
        let placement = TransformPlacement(placement);
        words(&call(
            server,
            client,
            &GetWindowTransform { window, placement },
        ))
    }
    let translation = |x: f32, y: f32| {
        let one = 1f32.to_bits();
        vec![0, 0, one, 0, 0, one, x.to_bits(), y.to_bits()]
    };
    const MAIN: i32 = TransformPlacement::MAIN.0;
    let bar = WindowId::MENU_BAR;
    let mut server = server();
    let app = connect(&mut server, 100);
    let presenting = render_server(&mut server);
    let other = connect(&mut server, 101);
    let main = window(&mut server, app, presenting, (200, 100), (232, 321));
    assert_eq!(order(&mut server, app, main, 1, WindowId::NONE), 0);
    // First with no app in front, so nobody owns the bar, then with the app as the bar's owner.
    for in_front in [false, true] {
        if in_front {
            activate(&mut server, app);
            assert_eq!(
                find(&mut server, app, 220, 15, FRONT),
                [220, 15, bar.0, app.id.0],
                "FindWindow names the front app"
            );
        }
        // The replies of goal27-mig-paired-3 for window 3: a status of 0, then the server's connection 0 and the two words
        // every window has, and the level.
        let owner = words(&call(&mut server, app, &GetWindowOwner { window: bar }));
        assert_eq!(owner, [0, 0, 0x1_0000, 1], "in front: {in_front}");
        let level = words(&call(&mut server, app, &GetWindowLevel { window: bar }));
        assert_eq!(level, [0, 24], "in front: {in_front}");
        assert_eq!(
            transform(&mut server, app, bar, MAIN),
            translation(0.0, 0.0),
            "in front: {in_front}"
        );
        // Another placement (0 is what `SLSGetWindowTransform` sends) names a stored transform, and none is: the identity,
        // wherever the window is.
        for (wid, placement) in [(bar, 0), (bar, 1), (main, 0), (main, 1)] {
            let answer = transform(&mut server, app, wid, placement);
            assert_eq!(answer, translation(0.0, 0.0), "{wid:?} {placement}");
        }
        // An app's window still has its own owner and level, and another process may ask.
        for asking in [app, other] {
            assert_eq!(
                transform(&mut server, asking, main, MAIN),
                translation(-200.0, -100.0)
            );
        }
        let owner = words(&call(&mut server, app, &GetWindowOwner { window: main }));
        assert_eq!(owner, [0, app.id.0, 0x1_0000, 1]);
        let level = words(&call(&mut server, app, &GetWindowLevel { window: main }));
        assert_eq!(level, [0, 0]);
        // Nothing else takes the bar for a window, and an unknown window is still none.
        let raise = SetWindowLevel {
            window: bar,
            level: WindowLevel::FLOATING,
        };
        assert_eq!(status(&call(&mut server, app, &raise)), 1000);
        let shape = ShapeWindow {
            window: bar,
            shape: region(50, 40),
            unknown_72: 1,
            unknown_76: 0,
            second_shape: Vec::new(),
        };
        assert_eq!(status(&call(&mut server, app, &shape)), 1000);
        let tags = call(&mut server, app, &GetWindowTags { window: bar });
        assert_eq!(status(&tags), 1000);
        let unknown = WindowId(main.0 + 50);
        let owner = call(&mut server, app, &GetWindowOwner { window: unknown });
        assert_eq!(status(&owner), 1000);
        let level = call(&mut server, app, &GetWindowLevel { window: unknown });
        assert_eq!(status(&level), 1000);
        for placement in [MAIN, 0] {
            assert_eq!(transform(&mut server, app, unknown, placement), [1000]);
        }
        assert_eq!(on_screen(&server), [main]);
    }
    // The transform follows the window, and a window at the desktop's edge has no -0 either.
    let place = MoveWindowOnMatchingDisplayChangedSeed {
        window: main,
        origin: DesktopPoint::new(-7, 0),
        seed: DisplayChangedSeed(4),
    };
    let _ = call(&mut server, app, &place);
    assert_eq!(
        transform(&mut server, app, main, MAIN),
        translation(7.0, 0.0)
    );
}

#[test]
fn the_recorded_menu_requests_open_and_close_the_menu() {
    const ORDER_FRONT_CONDITIONALLY: i32 = 29369;
    const COMMIT: i32 = 29629;
    const ORDER_WINDOW: i32 = 29210;
    let mut server = server();
    let app = connect(&mut server, 100);
    let presenting = render_server(&mut server);
    let main = window(&mut server, app, presenting, (840, 60), (232, 321));
    let menu = window(&mut server, app, presenting, (200, 24), (230, 200));
    // Big Sur's windows 0x44 and 0x4b are these two.
    let ours = FxHashMap::from_iter([(0x44, main), (0x4b, menu)]);
    let mut counts: FxHashMap<i32, usize> = FxHashMap::default();
    for (id, mut request) in recorded_menu() {
        // Where the window ids are, from the start of the message, and the sender's own process in one case.
        let places: &[usize] = match id.0 {
            ORDER_FRONT_CONDITIONALLY => &[40],
            29288 | ORDER_WINDOW => &[32],
            29573 => &[48],
            _ => &[],
        };
        for &at in places {
            let theirs = u32::from_le_bytes(request[at..at + 4].try_into().unwrap());
            request[at..at + 4].copy_from_slice(&ours[&theirs].0.to_le_bytes());
        }
        if id.0 == COMMIT {
            // The ids are packed in a list: write it again with ours.
            let menu_level = Operation::SetLevel {
                window: menu,
                level: WindowLevel::POP_UP_MENU,
            };
            let list = OperationList::write(&[menu_level.clone(), menu_level]);
            request = TransactionCommitAsync { list }.encode();
        }
        let count = counts.entry(id.0).or_default();
        *count += 1;
        let fx = send(&mut server, app, PortKind::Connection, 9, &request);
        assert_eq!(words(&reply(&fx))[0], 0, "routine {id}, time {count}");
        let menu_is_open = on_screen(&server).contains(&menu);
        match id.0 {
            // The level comes after the menu is ordered in.
            COMMIT => {
                assert_eq!(on_screen(&server), [main, menu]);
                let found = find(&mut server, app, 210, 30, FRONT);
                assert_eq!(found, [10, 6, menu.0, app.id.0]);
            }
            ORDER_WINDOW => assert!(!menu_is_open),
            _ => {}
        }
    }
    assert_eq!(on_screen(&server), [main]);
    assert_eq!((counts[&ORDER_WINDOW], counts[&COMMIT]), (2, 1));
}

#[test]
fn only_a_windows_owner_orders_it_and_only_in_a_mode_that_exists() {
    let mut server = server();
    let app = connect(&mut server, 100);
    let other = connect(&mut server, 200);
    let presenting = render_server(&mut server);
    let wids @ [a, b, c] = [(); 3].map(|()| {
        let wid = window(&mut server, app, presenting, (0, 100), (10, 10));
        assert_eq!(order(&mut server, app, wid, 1, WindowId::NONE), 0);
        wid
    });
    assert_eq!(on_screen(&server), wids);
    assert_eq!(order(&mut server, other, a, 0, WindowId::NONE), 1000);
    assert_eq!(order(&mut server, app, WindowId(9999), 1, a), 1000);
    for mode in [3, -2, i32::MIN] {
        assert_eq!(order(&mut server, app, a, mode, WindowId::NONE), 1001);
    }
    assert_eq!(on_screen(&server), wids);
    assert_eq!(order(&mut server, app, a, 1, b), 0);
    assert_eq!(on_screen(&server), [b, a, c]);
    assert_eq!(order(&mut server, app, c, -1, b), 0);
    assert_eq!(on_screen(&server), [c, b, a]);
    assert_eq!(order(&mut server, app, c, 2, WindowId::NONE), 0);
    assert_eq!(on_screen(&server), [b, a, c]);
}

#[test]
fn a_list_swaps_two_menus_in_one_step_and_the_app_stays_in_front() {
    let mut server = server();
    let app = connect(&mut server, 100);
    let other = connect(&mut server, 200);
    let presenting = render_server(&mut server);
    let behind = window(&mut server, other, presenting, (500, 100), (100, 100));
    let main = window(&mut server, app, presenting, (200, 100), (232, 321));
    for (client, wid) in [(other, behind), (app, main)] {
        assert_eq!(order(&mut server, client, wid, 1, WindowId::NONE), 0);
    }
    activate(&mut server, app);
    let menus @ [file, edit] = [210, 260].map(|x| {
        let menu = window(&mut server, app, presenting, (x, 24), (150, 100));
        let level = SetWindowLevel {
            window: menu,
            level: WindowLevel::POP_UP_MENU,
        };
        assert_eq!(status(&call(&mut server, app, &level)), 0);
        menu
    });
    assert_eq!(order(&mut server, app, file, 1, WindowId::NONE), 0);

    // From one menu to the other and back. Which one is named first makes no difference.
    for (list, open) in [
        ([(file, 0), (edit, 1)], edit),
        ([(file, 1), (edit, 0)], file),
    ] {
        let fx = order_list(&mut server, app, &list);
        assert_eq!(words(&reply(&fx)), [0]);
        assert!(fx.redraw);
        assert_eq!(on_screen(&server), [behind, main, open]);
        // Only the reply is sent: nobody hears that an app came to the front or left it.
        assert_eq!(fx.deliveries.len(), 1, "{:?}", fx.deliveries);
        assert_eq!(server.active_pid(), Some(app.pid));
        assert_eq!(server.front_window(), Some((app.pid, main)));
    }
    // The last of the windows that go to the top is on top.
    let both = order_list(&mut server, app, &menus.map(|menu| (menu, 1)));
    assert_eq!(words(&reply(&both)), [0]);
    assert_eq!(on_screen(&server), [behind, main, file, edit]);
}

#[test]
fn a_list_that_replaces_the_front_window_leaves_the_app_in_front() {
    let mut server = server();
    let app = connect(&mut server, 100);
    let other = connect(&mut server, 200);
    let presenting = render_server(&mut server);
    let behind = window(&mut server, other, presenting, (500, 100), (100, 100));
    let [first, second] =
        [(200, 100), (300, 100)].map(|at| window(&mut server, app, presenting, at, (100, 100)));
    for (client, wid) in [(other, behind), (app, first)] {
        assert_eq!(order(&mut server, client, wid, 1, WindowId::NONE), 0);
    }
    activate(&mut server, app);

    // The other app's window is the next one while neither is on screen, but nobody sees that.
    for (list, front) in [
        ([(first, 0), (second, 1)], second),
        ([(first, 1), (second, 0)], first),
        ([(first, 0), (first, 1)], first),
    ] {
        let fx = order_list(&mut server, app, &list);
        assert_eq!(words(&reply(&fx)), [0]);
        assert_eq!(on_screen(&server), [behind, front]);
        assert_eq!(server.active_pid(), Some(app.pid), "{list:?}");
        assert_eq!(server.front_window(), Some((app.pid, front)));
    }
    // With nothing in its place, the next app comes to the front.
    let fx = order_list(&mut server, app, &[(second, 0), (first, 0)]);
    assert_eq!(words(&reply(&fx)), [0]);
    assert_eq!(server.active_pid(), Some(other.pid));
}

#[test]
fn a_list_with_a_window_or_a_mode_that_is_refused_orders_nothing() {
    let mut server = server();
    let app = connect(&mut server, 100);
    let other = connect(&mut server, 200);
    let presenting = render_server(&mut server);
    let [shown, hidden, theirs] =
        [app, app, other].map(|client| window(&mut server, client, presenting, (0, 100), (10, 10)));
    assert_eq!(order(&mut server, app, shown, 1, WindowId::NONE), 0);
    let missing = WindowId(9999);
    let lists: [(&[_], u32); 6] = [
        (&[(shown, 0), (hidden, 1), (theirs, 1)], 1000),
        (&[(shown, 0), (hidden, 1), (missing, 1)], 1000),
        (&[(theirs, 1), (shown, 0)], 1000),
        (&[(shown, 0), (hidden, 3)], 1001),
        // The windows are looked at before the modes.
        (&[(shown, 3), (missing, 1)], 1000),
        (&[], 1000),
    ];
    for (list, refused) in lists {
        let fx = order_list(&mut server, app, list);
        assert_eq!(words(&reply(&fx)), [refused], "{list:?}");
        assert!(!fx.redraw);
        assert_eq!(on_screen(&server), [shown]);
    }
}

#[test]
fn a_transaction_skips_what_it_may_not_do_and_stops_at_what_it_cannot_read() {
    let mut server = server();
    let app = connect(&mut server, 100);
    // Another connection of the same process: its window is not the first one's.
    let sibling = connect(&mut server, 100);
    let other = connect(&mut server, 200);
    let presenting = render_server(&mut server);
    let mine = window(&mut server, app, presenting, (0, 100), (10, 10));
    let siblings = window(&mut server, sibling, presenting, (0, 100), (10, 10));
    let theirs = window(&mut server, other, presenting, (0, 100), (10, 10));
    let show = |window, mode: i32| Operation::Order {
        window,
        mode: mode.into(),
        against: WindowId::NONE,
    };
    let level = |window| Operation::SetLevel {
        window,
        level: WindowLevel::FLOATING,
    };
    let list = OperationList::write(&[
        show(theirs, 1),
        level(theirs),
        show(siblings, 1),
        level(siblings),
        show(mine, 5),
        level(WindowId(9999)),
        level(mine),
    ]);
    commit(&mut server, app, list);
    let levels = |server: &Server| {
        [(app, mine), (sibling, siblings), (other, theirs)]
            .map(|(client, window)| server.window((client.pid, window)).unwrap().level())
    };
    assert_eq!(on_screen(&server), []);
    assert_eq!(
        levels(&server),
        [
            WindowLevel::FLOATING,
            WindowLevel::NORMAL,
            WindowLevel::NORMAL
        ]
    );
    // What comes before an opcode that is not read is applied, and what comes after is not.
    let mut list = OperationList::write(&[show(mine, 1)]);
    list.pop();
    list.push(0x3d);
    list.extend(OperationList::write(&[show(mine, 0)]));
    commit(&mut server, app, list);
    assert_eq!(on_screen(&server), [mine]);
    // The universal owner may change every window.
    assert_eq!(status(&call(&mut server, app, &SetUniversalOwner)), 0);
    let list = OperationList::write(&[level(siblings), show(siblings, 1), level(theirs)]);
    commit(&mut server, app, list);
    assert_eq!(on_screen(&server), [mine, siblings]);
    assert_eq!(
        levels(&server),
        [
            WindowLevel::FLOATING,
            WindowLevel::FLOATING,
            WindowLevel::FLOATING
        ]
    );
}

#[test]
fn a_transaction_that_the_app_waits_for_orders_its_window_out_and_no_others() {
    let mut server = server();
    let app = connect(&mut server, 100);
    let other = connect(&mut server, 200);
    let presenting = render_server(&mut server);
    let [mine, theirs] = [app, other].map(|client| {
        let window = window(&mut server, client, presenting, (0, 100), (10, 10));
        assert_eq!(order(&mut server, client, window, 1, WindowId::NONE), 0);
        window
    });
    assert_eq!(on_screen(&server), [mine, theirs]);
    let out = |window| Operation::Order {
        window,
        mode: OrderMode::OUT,
        against: WindowId::NONE,
    };
    let list = OperationList::write(&[out(theirs), out(mine)]);
    let request = TransactionCommitSync { list }.encode();
    let fx = send(&mut server, app, PortKind::Connection, 9, &request);
    assert_eq!(words(&reply(&fx)), [0]);
    assert!(fx.redraw);
    assert_eq!(on_screen(&server), [theirs]);
}

#[test]
fn a_transaction_that_changes_the_screen_redraws_it_and_operations_past_the_limit_are_dropped() {
    let mut server = server();
    let app = connect(&mut server, 100);
    let presenting = render_server(&mut server);
    let window = window(&mut server, app, presenting, (0, 100), (10, 10));
    let level = |level| Operation::SetLevel { window, level };
    let mut redraws = |operations: &[Operation]| {
        let list = OperationList::write(operations);
        let request = TransactionCommitAsync { list }.encode();
        let fx = send(&mut server, app, PortKind::Connection, 9, &request);
        let win = server.window((app.pid, window)).unwrap();
        (fx.redraw, win.level())
    };
    let reset = Operation::Reset { window };
    let (normal, floating) = (WindowLevel::NORMAL, WindowLevel::FLOATING);
    assert_eq!(redraws(&[]), (false, normal));
    assert_eq!(redraws(std::slice::from_ref(&reset)), (false, normal));
    assert_eq!(redraws(&[level(floating), reset.clone()]), (true, floating));
    let mut many = vec![reset; MAX_OPERATIONS];
    many.push(level(normal));
    assert_eq!(redraws(&many), (false, floating));
    many.remove(0);
    assert_eq!(redraws(&many), (true, normal));
}

#[test]
fn a_connection_can_make_and_end_any_number_of_windows() {
    let mut server = server();
    let app = connect(&mut server, 100);
    let other = connect(&mut server, 200);
    let presenting = render_server(&mut server);
    let mut last = None;
    for round in 0..200 {
        let (window, page) = create(&mut server, app);
        assert_ne!(last.replace(window), Some(window));
        let shape = ShapeWindow {
            window,
            shape: region(10, 10),
            unknown_72: 1,
            unknown_76: 0,
            second_shape: Vec::new(),
        };
        assert_eq!(status(&call(&mut server, app, &shape)), 0, "{round}");
        draw(&mut server, app, presenting, window, PixelSize::new(10, 10));
        assert_eq!(order(&mut server, app, window, 1, WindowId::NONE), 0);
        assert_eq!(on_screen(&server), [window]);
        // Another connection's request succeeds and does nothing.
        let end = TerminateWindow { window };
        assert_eq!(status(&call(&mut server, other, &end)), 0);
        assert_eq!(on_screen(&server), [window]);

        // The app does not ask for a reply.
        let fx = send(&mut server, app, PortKind::Connection, 0, &end.encode());
        let [freed, gone] = &fx.deliveries[..] else {
            panic!("expected two messages in {:?}", fx.deliveries)
        };
        assert_eq!((freed.to, gone.to), (app.id, presenting));
        assert!(
            matches!(freed.message, ToClient::Relay(ToRelay::MemoryDestroy { handle }) if handle == page)
        );
        assert!(
            matches!(gone.message, ToClient::RenderServer(ToRenderServer::WindowGone { wid: gone }) if gone == window)
        );
        let key = (app.pid, window);
        assert!(server.window(key).is_none());
        assert_eq!(server.window_list().1, 0);
        assert_eq!(status(&call(&mut server, app, &end)), 0, "already gone");
    }
}

#[test]
fn a_point_is_answered_with_the_window_and_connection_that_get_its_events() {
    let mut server = server();
    let app = connect(&mut server, 100);
    let presenting = render_server(&mut server);
    let routes = |server: &mut Server, x, y| {
        let request = WindowRoutingRecordsForScreenLocation {
            point: DesktopPoint::new(x, y),
        };
        let answered = call(server, app, &request);
        let message = Message::parse(&answered).unwrap();
        let [Descriptor::Ool { .. }] = &message.descriptors[..] else {
            return Err(status(&answered));
        };
        assert_eq!(
            message.body[8..12],
            (message.blob.len() as u32).to_le_bytes()
        );
        let plist = PropertyList::from(message.blob.to_vec()).read().unwrap();
        let plist = plist.as_dictionary().unwrap();
        let [record] = &plist["Routing Records"].as_array().unwrap()[..] else {
            panic!("expected one record in {plist:?}")
        };
        let record = record.as_dictionary().unwrap();
        let location = record["Location"].as_dictionary().unwrap();
        let [x, y] = ["X", "Y"].map(|axis| location[axis].as_real().unwrap());
        let number = |value: &Value| value.as_unsigned_integer().unwrap();
        assert_eq!(number(&record["Context ID"]), 0);
        Ok((
            number(&plist["WindowID"]),
            number(&record["Connection ID"]),
            (x, y),
        ))
    };
    // Nobody is in front, so nobody owns the bar.
    assert_eq!(find(&mut server, app, 7, 9, FRONT), [7, 9, 3, 0]);
    assert_eq!(routes(&mut server, 7, 9), Ok((3, 0, (7.0, 9.0))));
    assert_eq!(find(&mut server, app, 105, 106, FRONT), NOTHING);
    assert_eq!(routes(&mut server, 105, 106), Err(1000));

    let wid = window(&mut server, app, presenting, (100, 100), (10, 10));
    let owner = app.id.0;
    // Not ordered in: not found, and a search from it is one from the front.
    assert_eq!(find(&mut server, app, 105, 106, FRONT), NOTHING);
    assert_eq!(find(&mut server, app, 7, 9, (wid, -1)), [7, 9, 3, 0]);
    assert_eq!(order(&mut server, app, wid, 1, WindowId::NONE), 0);
    let hit = [5, 6, wid.0, owner];
    assert_eq!(find(&mut server, app, 105, 106, FRONT), hit);
    assert_eq!(
        routes(&mut server, 105, 106),
        Ok((u64::from(wid.0), u64::from(owner), (5.0, 6.0)))
    );
    // Below the window there is nothing. With any other relation the search starts at the window itself.
    assert_eq!(find(&mut server, app, 105, 106, (wid, -1)), NOTHING);
    for relation in [0, 1, 2] {
        assert_eq!(find(&mut server, app, 105, 106, (wid, relation)), hit);
        assert_eq!(find(&mut server, app, 7, 9, (wid, relation)), NOTHING);
    }
}

#[test]
fn a_space_has_a_type_and_the_menu_bars_bounds_and_the_main_display_has_a_space() {
    let mut server = server();
    let app = connect(&mut server, 100);
    let (window, _) = create(&mut server, app);
    let unknown = SpaceId(99);
    let mut asked = |request: &[u8]| {
        let fx = send(&mut server, app, PortKind::Connection, 9, request);
        words(&reply(&fx))
    };
    let space = SpaceId::USER;
    assert_eq!(asked(&SpaceGetType { space }.encode()), [0, 0]);
    assert_eq!(asked(&SpaceCopyName { space }.encode()), [0, 0, 1, 0]);
    let space = unknown;
    assert_eq!(asked(&SpaceGetType { space }.encode()), [1010]);
    assert_eq!(asked(&SpaceCopyName { space }.encode()), [1010]);

    let ours = DisplayUuid::of(DisplayId::MAIN);
    let other = DisplayUuid::of(DisplayId(7));
    for (display, current, allows) in [
        (DisplayUuid::MAIN, &[0, 1, 0][..], &[0, 1][..]),
        (ours, &[0, 1, 0], &[0, 1]),
        (other, &[1001], &[1000]),
    ] {
        let request = ManagedDisplayGetCurrentSpace { display };
        assert_eq!(asked(&request.encode()), current, "{display}");
        let request = ManagedDisplayCurrentSpaceAllowsWindow { display, window };
        assert_eq!(asked(&request.encode()), allows, "{display}");
        let window = WindowId(9999);
        let request = ManagedDisplayCurrentSpaceAllowsWindow { display, window };
        assert_eq!(asked(&request.encode()), [1001], "{display}");
    }

    let mut bounds = |space| {
        let answered = asked(&GetRevealedMenuBarBounds { space }.encode());
        assert_eq!((answered.len(), answered[0]), (9, 0));
        let real = |at: usize| {
            f64::from_bits(u64::from(answered[at]) | (u64::from(answered[at + 1]) << 32))
        };
        [1, 3, 5, 7].map(real)
    };
    assert_eq!(bounds(SpaceId::USER), [0.0, 0.0, 1280.0, 24.0]);
    assert_eq!(bounds(unknown), [f64::INFINITY, f64::INFINITY, 0.0, 0.0]);
}

#[test]
fn the_windows_of_spaces_are_listed_front_to_back_by_owner_options_and_tags() {
    use WindowListOptions as O;
    let mut server = server();
    let app = connect(&mut server, 100);
    let other = connect(&mut server, 200);
    let bit = WindowTags::bit;
    let bits = |a: u8, b: u8| WindowTags::from_bits_retain((1 << a) | (1 << b));
    let tagged = |server: &mut Server, client, tags| {
        let (wid, _) = create(server, client);
        assert_eq!(order(server, client, wid, 1, WindowId::NONE), 0);
        let tags = SetWindowListTags {
            windows: vec![wid],
            tags,
            clear: false,
        };
        assert_eq!(status(&call(server, client, &tags)), 0);
        wid
    };
    let plain = tagged(&mut server, app, WindowTags::empty());
    let two_tags = tagged(&mut server, app, bits(1, 2));
    let sticky = tagged(&mut server, app, bit(11));
    let tag_36 = tagged(&mut server, app, bit(36));
    let tag_44 = tagged(&mut server, app, bit(44));
    let theirs = tagged(&mut server, other, bit(49));
    let icons = tagged(&mut server, app, WindowTags::empty());
    let to_icons = Operation::SetLevel {
        window: icons,
        level: WindowLevel::DESKTOP_ICON,
    };
    commit(&mut server, app, OperationList::write(&[to_icons]));
    let (hidden, _) = create(&mut server, app);

    let every = CopyWindowsWithOptionsAndTags {
        connection: ConnectionId(0),
        spaces: vec![SpaceId::USER],
        options: O::empty(),
        any_set: WindowTags::empty(),
        all_clear: WindowTags::empty(),
    };
    let mut list =
        |request: &CopyWindowsWithOptionsAndTags| listed(&call(&mut server, app, request));
    assert_eq!(list(&every), Ok(vec![theirs, two_tags, plain]));
    let mut with = |options, set, clear| {
        let request = CopyWindowsWithOptionsAndTags {
            connection: app.id,
            options,
            any_set: set,
            all_clear: clear,
            ..every.clone()
        };
        list(&request).unwrap()
    };
    let none = WindowTags::empty();
    assert_eq!(with(O::empty(), none, none), [two_tags, plain]);
    // Each option lets in one more kind of window. Bit 44 makes a window sticky too.
    assert_eq!(with(O::STICKY, none, none), [sticky, two_tags, plain]);
    assert_eq!(
        with(O::STICKY | O::TAG_44, none, none),
        [tag_44, sticky, two_tags, plain]
    );
    assert_eq!(with(O::TAG_44, none, none), [two_tags, plain]);
    assert_eq!(with(O::TAG_36, none, none), [tag_36, two_tags, plain]);
    let desktop = with(O::DESKTOP_ICONS, none, none);
    assert_eq!(desktop.len(), 3);
    assert!(desktop.contains(&icons));
    let ordered_out = with(O::NOT_ORDERED_IN, none, none);
    assert_eq!(ordered_out.len(), 3);
    assert!(ordered_out.contains(&hidden));
    assert_eq!(
        with(O::TAG_49_OF_ANYONE, none, none),
        [theirs, two_tags, plain]
    );
    // The masks take any bit, or all of them with the option.
    assert_eq!(with(O::empty(), bits(1, 3), none), [two_tags]);
    assert_eq!(with(O::ALL_SET, bits(1, 3), none), []);
    assert_eq!(with(O::ALL_SET, bits(1, 2), none), [two_tags]);
    assert_eq!(with(O::empty(), none, bits(1, 3)), [plain]);
    assert_eq!(with(O::ANY_CLEAR, none, bits(1, 3)), [two_tags, plain]);
    assert_eq!(with(O::ANY_CLEAR, none, bits(1, 2)), [plain]);

    // The recorded options, and a right instead of the owner: the same here, and nothing without a connection.
    for bits in [0x2a2, 0x282] {
        let recorded = with(O::from_bits_retain(bits), none, none);
        assert_eq!(recorded.contains(&icons), bits & 0x20 != 0);
        assert!(recorded.contains(&plain) && !recorded.contains(&theirs));
    }
    let rights_of_nobody = CopyWindowsWithOptionsAndTags {
        options: O::RIGHT_80,
        ..every.clone()
    };
    assert_eq!(list(&rights_of_nobody), Ok(vec![]));

    // An unknown Space is skipped, and refused if there is no other. No Spaces are all of them.
    let mut of_spaces = |spaces: Vec<SpaceId>| {
        list(&CopyWindowsWithOptionsAndTags {
            spaces,
            ..every.clone()
        })
    };
    let all = Ok(vec![theirs, two_tags, plain]);
    assert_eq!(of_spaces(vec![SpaceId(99), SpaceId::USER]), all);
    assert_eq!(of_spaces(vec![]), all);
    assert_eq!(of_spaces(vec![SpaceId(99)]), Err(1001));
}

#[test]
fn symbolic_hot_keys_have_the_recorded_defaults() {
    let mut server = server();
    let app = connect(&mut server, 100);
    let mut value = |hot_key| {
        let hot_key = HotKeyId(hot_key);
        ask(&mut server, app, &GetSymbolicHotKeyValue { hot_key })
    };
    assert_eq!(value(0x32), [0, 0x20, 0x31, 0x14_0000]);
    // Not pressed with a key; past the last one; and one this server has no default for.
    assert_eq!(value(0xa4), [1007]);
    assert_eq!(value(0xbe), [1007]);
    assert_eq!(value(0xbd), [1000]);

    let ids = [
        0x07, 0x0d, 0x09, 0x0b, 0x0a, 0x1b, 0x33, 0x34, 0x61, 0x62, 0x3c, 0x3d, 0x5f, 0x60, 0xa4,
    ];
    let mut values = |ids: &[u32]| {
        let hot_keys = ids.iter().copied().map(HotKeyId).collect();
        let request = GetSymbolicHotKeyValuesAndStates { hot_keys };
        ask(&mut server, app, &request)
    };
    // As recorded: characters, key codes, modifiers and states, each with their number first. The last one, 0xa4, is not
    // pressed with a key, and its parameters are read as if it were. Its character is 0xffff in the recording, where that hot
    // key had been changed; the default gives 0.
    let mut expected = vec![0];
    for list in [
        [
            0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0x60, 0x27, 0x64, 0xf746, 0x2f, 0x20, 0x20,
            0xffff, 0xffff, 0,
        ],
        [
            0x78, 0x62, 0x76, 0x61, 0x60, 0x32, 0x32, 0x02, 0x72, 0x2c, 0x31, 0x31, 0x68, 0x66, 0,
        ],
        [
            0x84_0000, 0x84_0000, 0x84_0000, 0x84_0000, 0x84_0000, 0x10_0000, 0x18_0000, 0x18_0000,
            0x80_0000, 0x12_0000, 0x4_0000, 0xc_0000, 0, 0, 0,
        ],
        [1; 15],
    ] {
        expected.push(15);
        expected.extend(list);
    }
    assert_eq!(values(&ids), expected);
    assert_eq!(values(&[]), [0, 0, 0, 0, 0]);
    assert_eq!(values(&[0x07, 0xbe]), [1001]);
    assert_eq!(values(&[0x07, 0xbd]), [1000]);
    let representation = GetSymbolicHotKeyRepresentation {
        hot_key: HotKeyId(0x32),
    };
    assert_eq!(
        ask(&mut server, app, &representation)[..5],
        [0, 0x32, 0x20, 0x31, 0x14_0000]
    );
}

#[test]
fn a_symbolic_hot_key_that_is_turned_off_is_off_for_every_client() {
    let mut server = server();
    let app = connect(&mut server, 100);
    let other = connect(&mut server, 200);
    let set = |server: &mut Server, client, hot_key, enabled| {
        let hot_key = HotKeyId(hot_key);
        let enabled = WideBool(enabled);
        let request = SetSymbolicHotKeyEnabled { hot_key, enabled };
        ask(server, client, &request)
    };
    let get = |server: &mut Server, client, hot_key| {
        let hot_key = HotKeyId(hot_key);
        ask(server, client, &IsSymbolicHotKeyEnabled { hot_key })
    };
    assert_eq!(get(&mut server, other, 0x9c), [0, 1]);
    // It comes twice in each recording, and gets a bare status of 0 both times.
    for _ in 0..2 {
        assert_eq!(set(&mut server, app, 0x9c, false), [0]);
        assert_eq!(get(&mut server, app, 0x9c), [0, 0]);
    }
    let _ = server.disconnect(app.id);
    assert_eq!(get(&mut server, other, 0x9c), [0, 0]);
    assert_eq!(get(&mut server, other, 0x9b), [0, 1]);
    assert_eq!(set(&mut server, other, 0x9c, true), [0]);
    assert_eq!(get(&mut server, other, 0x9c), [0, 1]);
    assert_eq!(set(&mut server, other, 0x0d, false), [0]);
    let hot_keys = [0x07, 0x0d].map(HotKeyId).to_vec();
    let values = ask(
        &mut server,
        other,
        &GetSymbolicHotKeyValuesAndStates { hot_keys },
    );
    assert_eq!(values[values.len() - 3..], [2, 1, 0], "{values:x?}");
    // Past the last one.
    assert_eq!(set(&mut server, other, 0xbe, false), [1007]);
}

#[test]
fn every_right_to_a_window_is_its_owners_and_the_menu_bars_are_the_front_apps() {
    let mut server = server();
    let app = connect(&mut server, 100);
    let presenting = render_server(&mut server);
    let other = connect(&mut server, 101);
    let main = window(&mut server, app, presenting, (200, 100), (232, 321));
    let holder = |server: &mut Server, client, wid, right| {
        let right = WindowRight(right);
        words(&call(
            server,
            client,
            &GetWindowRightHolder { window: wid, right },
        ))
    };
    let bar = WindowId::MENU_BAR;
    assert_eq!(holder(&mut server, app, bar, 1), [0, 0], "no app in front");
    for front in [app, other] {
        activate(&mut server, front);
        for asking in [app, other] {
            for right in [1, 2, 4] {
                assert_eq!(holder(&mut server, asking, main, right), [0, app.id.0]);
                assert_eq!(holder(&mut server, asking, bar, right), [0, front.id.0]);
            }
            for right in [0, 3, 8] {
                assert_eq!(holder(&mut server, asking, main, right), [1000]);
                assert_eq!(holder(&mut server, asking, bar, right), [1000]);
            }
        }
    }
    // As in all 8 recorded failures: the app has just closed the window it asks about.
    let closed = call(&mut server, app, &TerminateWindow { window: main });
    assert_eq!(status(&closed), 0);
    assert_eq!(holder(&mut server, app, main, 1), [1000]);
}

#[test]
fn an_apps_own_hot_keys_are_kept_by_its_number_for_them() {
    let mut server = server();
    let app = connect(&mut server, 100);
    let other = connect(&mut server, 200);
    let set = |id, modifiers| SetHotKey {
        number: HotKeyNumber(id),
        character: KeyEquivalent::ANY_CHARACTER,
        key: VirtualKeycode(0x76),
        modifiers,
        options: HotKeyOptions::empty(),
    };
    let control = EventFlags::from_bits_retain(0x4_0000);
    let mut ask = |client, request: Vec<u8>| {
        status(&reply(&send(
            &mut server,
            client,
            PortKind::Connection,
            9,
            &request,
        )))
    };
    let remove = |id| {
        RemoveHotKey {
            number: HotKeyNumber(id),
        }
        .encode()
    };
    assert_eq!(ask(app, remove(4)), 1007);
    assert_eq!(ask(app, set(4, control).encode()), 0);
    assert_eq!(ask(app, set(4, KeyEquivalent::ANY_MODIFIERS).encode()), 0);
    let bad = EventFlags::from_bits_retain(1);
    assert_eq!(ask(app, set(5, bad).encode()), 1001);
    assert_eq!(ask(app, remove(5)), 1007);
    assert_eq!(ask(other, remove(4)), 1007, "another connection's");
    assert_eq!(ask(app, remove(4)), 0);
    assert_eq!(ask(app, remove(4)), 1007);
    // They are bounded, and one that is set again takes no more room.
    for id in 0..MAX_OWN_HOT_KEYS_PER_CONNECTION as u64 {
        assert_eq!(ask(app, set(id, control).encode()), 0);
    }
    assert_eq!(ask(app, set(1 << 40, control).encode()), 1000);
    assert_eq!(ask(app, set(3, control).encode()), 0);
    assert_eq!(ask(app, remove(3)), 0);
    assert_eq!(ask(app, set(1 << 40, control).encode()), 0);
}

#[test]
fn what_nothing_is_behind_yet_is_accepted() {
    let mut server = server();
    let app = connect(&mut server, 100);
    let (window, _) = create(&mut server, app);
    let mut asked = |request: Vec<u8>| {
        let fx = send(&mut server, app, PortKind::Connection, 9, &request);
        words(&reply(&fx))
    };
    for number in [0, 7] {
        assert_eq!(asked(BlockWindowOrdering { number }.encode()), [0, 0]);
    }
    assert_eq!(asked(SetMouseFocusWindow { window }.encode()), [0]);
    let active = false;
    assert_eq!(asked(ForceWaitCursorActive { active }.encode()), [0]);
    let display = SetActiveMenuBarDisplayIdentifier {
        display: DisplayIdentifier::Uuid(DisplayUuid::MAIN),
        time: HostTime::from_nanos(5),
    };
    assert_eq!(asked(display.encode()), [0]);
    for (reserved, status) in [(0, 0), (1, 1001)] {
        let configuration = SetPressureConfigurationOverride {
            reserved,
            configuration: vec![1, 2, 3].into(),
        };
        assert_eq!(asked(configuration.encode()), [status]);
    }
}

#[test]
fn the_session_port_shows_the_cursor_and_has_no_accelerators() {
    let mut server = server();
    // Neither needs a connection.
    let client = socket(&mut server, 100);
    for connection in [ConnectionId(0), client.id, ConnectionId(9999)] {
        for force in [false, true] {
            assert_eq!(
                ask(
                    &mut server,
                    client,
                    &ShowCursor {
                        connection,
                        reset: force
                    }
                ),
                [0]
            );
        }
    }
    for (display, unit) in [(DisplayId::MAIN, 0), (DisplayId(0x3f_003d), 1)] {
        let request = AcceleratorForDisplayNumber {
            display,
            unit: DisplayUnit(unit),
        };
        let fx = send(&mut server, client, PortKind::Session, 9, &request.encode());
        let reply = reply(&fx);
        let message = Message::parse(&reply).unwrap();
        assert_eq!(reply.len(), 52);
        assert_eq!(message.port(0), Some(PortHandle::NULL));
        assert_eq!(message.body[8..], unit.to_le_bytes());
    }
}

/// The `MIG_BAD_ARGUMENTS` a request about another connection's window is answered with, as the word of its status.
const BAD_ARGUMENTS: u32 = (-304i32).cast_unsigned();

#[test]
fn a_window_is_drawn_with_the_alpha_and_transforms_its_owner_sets() {
    let mut server = server();
    let app = connect(&mut server, 100);
    let presenting = render_server(&mut server);
    let other = connect(&mut server, 101);
    let window = window(&mut server, app, presenting, (118, 54), (586, 476));
    assert_eq!(order(&mut server, app, window, 1, WindowId::NONE), 0);
    let set_alpha = |window, alpha, duration| SetWindowListAlpha {
        window,
        opacity: alpha,
        duration: Seconds::from_secs_f32(duration),
    };
    let drawn = |server: &Server| server.window((app.pid, window)).unwrap().alpha();
    let fx = send(
        &mut server,
        app,
        PortKind::Connection,
        9,
        &set_alpha(window, 0.25, 0.0).encode(),
    );
    assert!(fx.redraw && status(&reply(&fx)) == 0);
    assert_eq!(drawn(&server).to_bits(), 0.25f32.to_bits());
    // Neither a number that is not one nor another app changes it.
    for (asking, request, answer) in [
        (app, set_alpha(window, f32::NAN, 0.0), 0),
        (app, set_alpha(window, 1.0, f32::NAN), 0),
        (app, set_alpha(window, 1.0, f32::INFINITY), 0),
        (app, set_alpha(WindowId(9999), 1.0, 0.0), 1000),
        (other, set_alpha(window, 1.0, 0.0), BAD_ARGUMENTS),
    ] {
        let answered = call(&mut server, asking, &request);
        assert_eq!(status(&answered), answer, "{request:?}");
        assert_eq!(drawn(&server).to_bits(), 0.25f32.to_bits(), "{request:?}");
    }
    let answered = call(&mut server, app, &set_alpha(window, 1.0, 0.2));
    assert_eq!(status(&answered), 0);
    assert!(server.fading());

    // A step of the opening animation, as recorded: the main transform has the window's corner in it.
    let opening = TransformPlacement(0x800_0000);
    let set = |window, scale, x, y| SetWindowTransform {
        placement: opening,
        options: 0,
        window,
        transform: euclid::Transform2D::new(scale, 0.0, 0.0, scale, x, y),
    };
    let step = set(window, 11.815_763, -3_169.019, -2_574.152);
    let fx = send(&mut server, app, PortKind::Connection, 9, &step.encode());
    assert!(fx.redraw && status(&reply(&fx)) == 0);
    let get = |server: &mut Server, placement| {
        let words = words(&call(
            server,
            app,
            &GetWindowTransform { window, placement },
        ));
        assert_eq!((words.len(), words[0], words[1]), (8, 0, 0));
        let real = |at: usize| f32::from_bits(words[at]);
        [real(2), real(5), real(6), real(7)]
    };
    let near = |got: [f32; 4], want: [f32; 4]| {
        assert!(
            got.iter()
                .zip(want)
                .all(|(got, want)| (got - want).abs() < 1e-2),
            "{got:?} is not {want:?}"
        );
    };
    let stored = [11.815_763, 11.815_763, -3_169.019, -2_574.152];
    let main = [11.815_763, 11.815_763, -4_563.279, -3_212.203];
    near(get(&mut server, opening), stored);
    near(get(&mut server, TransformPlacement::MAIN), main);
    for (asking, request, answer) in [
        (app, set(window, 0.0, 1.0, 1.0), 0),
        (app, set(window, f32::NAN, 1.0, 1.0), 0),
        (app, set(WindowId(9999), 2.0, 0.0, 0.0), 1000),
        (other, set(window, 2.0, 0.0, 0.0), BAD_ARGUMENTS),
    ] {
        let answered = call(&mut server, asking, &request);
        assert_eq!(status(&answered), answer, "{request:?}");
        near(get(&mut server, opening), stored);
    }
    // The last step is the identity.
    assert_eq!(
        status(&call(&mut server, app, &set(window, 1.0, 0.0, 0.0))),
        0
    );
    near(get(&mut server, opening), [1.0, 1.0, 0.0, 0.0]);
    near(
        get(&mut server, TransformPlacement::MAIN),
        [1.0, 1.0, -118.0, -54.0],
    );
}

#[test]
fn a_resize_is_told_the_windows_and_the_screen_to_snap_to() {
    fn snapping(server: &mut Server, client: Client, window: WindowId, max: u64) -> Vec<u32> {
        let request = GetWindowSnappingRects2 {
            window,
            max_rectangles: max,
            max_displays: max,
        };
        words(&call(server, client, &request))
    }
    let mut server = server();
    let app = connect(&mut server, 100);
    let presenting = render_server(&mut server);
    let other = connect(&mut server, 101);
    let behind = window(&mut server, app, presenting, (840, 60), (232, 321));
    let front = window(&mut server, app, presenting, (118, 54), (586, 476));
    for wid in [behind, front] {
        assert_eq!(order(&mut server, app, wid, 1, WindowId::NONE), 0);
    }
    let bits = |real: f64| [real.to_bits() as u32, (real.to_bits() >> 32) as u32];
    let rect = |sides: [f64; 4]| sides.into_iter().flat_map(bits).collect::<Vec<_>>();
    let calculator = rect([840.0, 60.0, 232.0, 321.0]);
    let screen = rect([0.0, 0.0, 1280.0, 800.0]);
    let count = |answer: &[u32], words: &[u32]| {
        let found = answer.windows(words.len()).filter(|&at| at == words);
        found.count()
    };
    // Any app may ask. The frame of the window asked about is the last thing in the reply.
    for asking in [app, other] {
        let answer = snapping(&mut server, asking, front, 32);
        assert_eq!(answer[0], 0);
        assert_eq!(count(&answer, &calculator), 1);
        assert_eq!(count(&answer, &screen), 1);
        assert!(answer.ends_with(&rect([118.0, 54.0, 586.0, 476.0])));
        // With no room for either, only the counts and the frame are left.
        let none = snapping(&mut server, asking, front, 0);
        assert_eq!(none.len(), answer.len() - 8 - 2 - 8);
        assert_eq!((count(&none, &calculator), count(&none, &screen)), (0, 0));
    }
    // An unknown window succeeds too, with the screen and a frame of all ones.
    let unknown = snapping(&mut server, app, WindowId(9999), 32);
    assert_eq!((unknown[0], count(&unknown, &screen)), (0, 1));
    assert_eq!(count(&unknown, &calculator), 0);
    assert!(unknown.ends_with(&[u32::MAX; 8]));
}

#[test]
fn a_space_covers_the_display_and_an_app_can_say_that_it_does_not_respond() {
    let mut server = server();
    let app = connect(&mut server, 100);
    let shape = |space| SpaceCopyManagedShape { space };
    let answer = call(&mut server, app, &shape(SpaceId::USER));
    let message = Message::parse(&answer).unwrap();
    assert!(message.header.complex());
    assert_eq!(message.blob, region(1280, 800).encode());
    assert_eq!(status(&call(&mut server, app, &shape(SpaceId(99)))), 1010);

    let is_spinning = |server: &Server| server.app_connection(app.id).unwrap().spinning;
    assert!(!is_spinning(&server));
    for spinning in [true, false] {
        let answered = call(&mut server, app, &ConnectionSetSpinning { spinning });
        assert_eq!(status(&answered), 0);
        assert_eq!(is_spinning(&server), spinning);
    }
}

#[test]
fn the_front_app_hides_the_cursor_on_the_session_port_until_the_pointer_moves() {
    let mut server = server();
    let front = connect(&mut server, 100);
    let behind = connect(&mut server, 101);
    let presenting = render_server(&mut server);
    let wid = window(&mut server, front, presenting, (200, 100), (232, 321));
    assert_eq!(order(&mut server, front, wid, 1, WindowId::NONE), 0);
    activate(&mut server, front);
    let here = DesktopPoint::new(300, 200);
    server.place_pointer(here);
    let obscure = |connection| ObscureCursor { connection };
    for connection in [ConnectionId(0), ConnectionId(9999)] {
        assert_eq!(ask(&mut server, front, &obscure(connection)), [1001]);
    }
    // An app behind it is told it did.
    assert_eq!(ask(&mut server, behind, &obscure(behind.id)), [0]);
    assert_eq!(server.cursor_position(), Some(here));
    // Only the first of a run of key presses changes the screen.
    for redraw in [true, false] {
        let request = obscure(front.id).encode();
        let fx = send(&mut server, front, PortKind::Session, 9, &request);
        assert_eq!((fx.redraw, words(&reply(&fx))), (redraw, vec![0]));
        assert_eq!(server.cursor_position(), None);
    }
    let there = DesktopPoint::new(301, 200);
    let _ = server.input(Input::Motion(there), HostTime::from_nanos(5));
    assert_eq!(server.cursor_position(), Some(there));
}

#[test]
fn a_display_has_one_desktop_window_until_it_goes() {
    fn set(server: &mut Server, client: Client, display: &str, role: WindowRole, window: WindowId) {
        let request = ManagedDisplaySetRoleWindow {
            display: Text::from(display.to_string()).into(),
            role,
            window,
        };
        // It has no reply port, so nothing comes back, and the status is 0 if one is asked for.
        let fx = send(server, client, PortKind::Connection, 0, &request.encode());
        assert!(fx.deliveries.is_empty() && !fx.redraw);
        assert_eq!(status(&call(server, client, &request)), 0);
    }
    let role = WindowRole::DESKTOP;
    let desktop = |server: &Server| server.role_window(DisplayUuid::MAIN, role);

    let mut server = server();
    let finder = connect(&mut server, 100);
    let other = connect(&mut server, 101);
    let ours = DisplayUuid::of(DisplayId::MAIN).to_string();
    let main = DisplayUuid::MAIN.to_string();
    // Every way to name the display, and the empty text, which is the window's own.
    for display in [&ours, &main, "Main", ""] {
        let (wid, _) = create(&mut server, finder);
        set(&mut server, finder, display, role, wid);
        assert_eq!(desktop(&server), Some(wid), "{display:?}");
    }

    // Another display, a text that names none, a role there is none of and a window that does not exist change nothing.
    let kept = desktop(&server);
    let (wid, _) = create(&mut server, other);
    let elsewhere = DisplayUuid::of(DisplayId(7)).to_string();
    set(&mut server, other, &elsewhere, role, wid);
    set(&mut server, other, "Displays", role, wid);
    set(&mut server, other, &main, WindowRole(0), wid);
    set(&mut server, other, &main, WindowRole(2), wid);
    set(&mut server, other, &main, role, WindowId(9999));
    set(&mut server, other, "", role, WindowId::NONE);
    assert_eq!(desktop(&server), kept);
    let elsewhere = DisplayUuid::of(DisplayId(7));
    assert_eq!(server.role_window(elsewhere, role), None);

    // Window 0 ends the role, and as on Big Sur any client may say so or name a window of another.
    set(&mut server, other, &main, role, WindowId::NONE);
    assert_eq!(desktop(&server), None);
    set(&mut server, finder, &main, role, wid);
    assert_eq!(desktop(&server), Some(wid));

    // The role goes with the window: when it is released, and when its client leaves.
    let end = TerminateWindow { window: wid };
    assert_eq!(status(&call(&mut server, other, &end)), 0);
    assert_eq!(desktop(&server), None);
    let (wid, _) = create(&mut server, finder);
    set(&mut server, finder, &main, role, wid);
    let _ = server.disconnect(other.id);
    assert_eq!(desktop(&server), Some(wid));
    let _ = server.disconnect(finder.id);
    assert_eq!(desktop(&server), None);
}
