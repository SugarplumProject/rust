//! The server, its clients and what they do, for the tests of every module. A client is an app of Apple's SkyLight: it sends
//! the messages such an app does, and what it is told is what it finds in its event stream.

use std::ops::{Deref, DerefMut};

use color::{AlphaColor, Rgba8};
use euclid::Box2D;
use sugarplum_ipc::Hello;
use sugarplum_ipc::relay::{FromRelay, ToRelay};
use sugarplum_ipc::render_server::{BUFFERS_PER_WINDOW, FromRenderServer, ToRenderServer};
use sugarplum_models::{
    AppType, BackingType, BufferId, ConnectionId, DesktopLength, DesktopPoint, DesktopRect,
    DesktopSize, DisplayChangedSeed, DisplayId, DisplayScale, EvdevCode, EventFlags, EventMask,
    EventType, FrontOptions, GroupOrdering, HostTime, LayerContextId, MenuBarRecord, MenuBarRect,
    MenuBarTitle, Modifiers, MouseButton, MouseButtons, OrderPlace, Pid, PixelScale, PixelSize,
    PortKind, ProcessSerialNumber, SpaceId, StatusItemRegistration, WindowId, WindowLevel,
    WindowPoint, WindowTags, XkbKeycode,
};
use sugarplum_skylight_protocol::connection::SetBackgroundEventMaskAndShape;
use sugarplum_skylight_protocol::connection::event_stream::{
    EventRecord, FieldId, FieldValue, KitEvent, ProcessNotification, StreamRecord,
};
use sugarplum_skylight_protocol::formats::region::Region;
use sugarplum_skylight_protocol::handshake::GetSessionPort;
use sugarplum_skylight_protocol::menu_bar::{MenuBar, MenuBarAttributes, SetMenuBars};
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::session::SessionUser;
use sugarplum_skylight_protocol::session::{
    AuditSessionId, CreateApplication, ProcessNotificationMask, SetFrontProcess, SetNotifications,
};
use sugarplum_skylight_protocol::transaction::{Operation, OperationList, TransactionCommitAsync};
use sugarplum_skylight_protocol::window::{
    AddWindowToWindowOrderingGroup, CreateWindow, FindWindow, FoundWindow,
    MoveWindowOnMatchingDisplayChangedSeed, OrderWindow, PropertyValue, SetWindowLayerContext,
    SetWindowLevel, SetWindowListTags, SetWindowProperty, SetWindowResolution, ShapeWindow,
    TerminateWindow,
};
use sugarplum_windowserver_base::{
    Config, Delivery, Hotkey, Input, Outgoing, Peer, Scroll, ScrollPhase, ToClient, WindowKey,
    WindowServer,
};

use crate::client;
use crate::relay::relay_socket;
use crate::shared_memory::{SharedMemory, present_frame};

/// A time that only matters by its order among a test's others: `nanos` nanoseconds on the host's clock.
pub(crate) const fn at(nanos: u64) -> HostTime {
    HostTime::from_nanos(nanos)
}

/// The server, the clients that have connected, and the render server, once an app has connected.
pub(crate) struct Server {
    inner: WindowServer<SharedMemory>,
    clients: Vec<Client>,
    render_server: Option<ConnectionId>,
}

impl Deref for Server {
    type Target = WindowServer<SharedMemory>;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl DerefMut for Server {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}

impl Server {
    pub(crate) fn new(config: Config) -> Self {
        Self {
            inner: WindowServer::new(config, SessionUser::default(), SharedMemory::default()),
            clients: Vec::new(),
            render_server: None,
        }
    }

    pub(crate) fn input(&mut self, input: Input, timestamp: HostTime) -> Outcome {
        let fx = self.inner.input(input, timestamp);
        self.outcome(fx)
    }

    pub(crate) fn disconnect(&mut self, client: ConnectionId) -> Outcome {
        self.clients.retain(|known| known.id != client);
        let fx = self.inner.disconnect(client);
        self.outcome(fx)
    }

    /// What a call led to. Every client that was woken fetches its events, in the order they were woken.
    fn outcome(&mut self, fx: Outgoing) -> Outcome {
        let mut events = Vec::new();
        for to in client::woken(&fx) {
            let pid = self.pid_of(to).expect("only an app is woken");
            let records = client::fetch(&mut self.inner, to, pid.0);
            events.extend(records.iter().map(|record| (to, Event::read(record))));
        }
        let dropped = |sent: &Delivery| match sent.message {
            ToClient::RenderServer(ToRenderServer::BuffersDropped { wid, buffers }) => {
                assert_eq!(Some(sent.to), self.render_server);
                Some((self.find_window(wid).expect("the window").key(), buffers))
            }
            _ => None,
        };
        let buffers_dropped = fx.deliveries.iter().filter_map(dropped).collect();
        let replied =
            |message: &ToClient| matches!(message, ToClient::Relay(ToRelay::Reply { .. }));
        let replied = fx.deliveries.iter().any(|sent| replied(&sent.message));
        Outcome {
            events,
            redraw: fx.redraw,
            hotkey: fx.hotkey,
            buffers_dropped,
            reply: replied.then(|| client::reply(&fx)),
        }
    }

    /// The app that a window is of, or was if it is gone.
    fn app_of(&self, (pid, wid): WindowKey) -> Client {
        match self.window((pid, wid)) {
            Some(win) => Client {
                id: win.owner(),
                pid,
            },
            None => *self
                .clients
                .iter()
                .find(|app| app.pid == pid)
                .expect("an app of the process"),
        }
    }
}

/// What a call led to: what the compositor has to do, and what the apps found in their event streams.
#[derive(Debug)]
#[must_use]
pub(crate) struct Outcome {
    /// Whom each event is for. An app has its own in order, and the apps are in the order they were woken.
    pub(crate) events: Vec<(ConnectionId, Event)>,
    pub(crate) redraw: bool,
    pub(crate) hotkey: Option<Hotkey>,
    /// The pairs that the render server was told are gone.
    pub(crate) buffers_dropped: Vec<(WindowKey, [BufferId; BUFFERS_PER_WINDOW])>,
    /// The answer to a message that has one.
    pub(crate) reply: Option<Vec<u8>>,
}

/// An event as its app reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Event {
    Input(InputEvent),
    /// The app is in front now, or not any more.
    Activation(bool),
    /// The server put the app's status item somewhere.
    ItemPlaced(WindowId),
    /// Something happened to the keys or the typing focus.
    KeyFocus {
        kind: ProcessNotification,
        /// The process that has the keys now.
        holder: Pid,
        /// Whether the typing focus goes with them.
        typing: bool,
    },
    /// One that no test looks at.
    Other,
}

/// Keyboard or pointer input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InputEvent {
    pub(crate) action: InputAction,
    pub(crate) wid: WindowId,
    pub(crate) owner: ConnectionId,
    pub(crate) position: DesktopPoint,
    pub(crate) window_position: WindowPoint,
    pub(crate) modifiers: Modifiers,
    /// The button that an event of the pointer names, if it is held.
    pub(crate) buttons: MouseButtons,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputAction {
    Entered,
    Exited,
    /// The pointer moved, with a button held or without.
    Motion,
    /// A scroll of this many whole lines vertically.
    Scroll(i32),
    Button {
        button: MouseButton,
        down: bool,
    },
    /// A key. One that is a modifier is down for as long as there are flags, so a test can only hold one of those at a time.
    Key {
        down: bool,
    },
}

impl Event {
    fn read(record: &StreamRecord) -> Self {
        let StreamRecord::Event(event) = record else {
            return Self::Other;
        };
        let int = |id| event.get_int(id).unwrap_or_default();
        match event.event_type().expect("a type") {
            EventType::PROCESS_DEACTIVATED => Self::Activation(false),
            EventType::PROCESS_NOTIFICATION => Self::KeyFocus {
                kind: ProcessNotification(int(FieldId::PROCESS_NOTIFICATION)),
                holder: Pid(int(FieldId::PROCESS_PID)),
                typing: int(FieldId::UNKNOWN_69) != 0,
            },
            EventType::KIT_DEFINED => {
                let moved = KitEvent::WindowMoved {
                    size: DesktopSize::default(),
                };
                if int(FieldId::KIT_SUBTYPE) == moved.subtype() {
                    Self::ItemPlaced(WindowId(int(FieldId::WINDOW)))
                } else {
                    Self::Activation(true)
                }
            }
            kind => Self::Input(InputEvent::read(event, kind)),
        }
    }
}

impl InputEvent {
    fn read(event: &EventRecord, kind: EventType) -> Self {
        let int = |id| event.get_int(id).unwrap_or_default();
        let point = |id| match event.get(id) {
            Some(FieldValue::Float(at)) => (at[0] as i32, at[1] as i32),
            other => panic!("no point: {other:?}"),
        };
        let flags = EventFlags::from_bits_retain(int(FieldId::MODIFIERS));
        let button = MouseButton::try_from(int(FieldId::MOUSE_BUTTON)).expect("a button");
        let held = int(FieldId::IS_BUTTON_HELD) != 0;
        let action = match kind {
            EventType::MOUSE_ENTERED => InputAction::Entered,
            EventType::MOUSE_EXITED => InputAction::Exited,
            EventType::KEY_DOWN => InputAction::Key { down: true },
            EventType::KEY_UP => InputAction::Key { down: false },
            EventType::FLAGS_CHANGED => InputAction::Key {
                down: !flags.is_empty(),
            },
            EventType::SCROLL_WHEEL => {
                InputAction::Scroll(int(FieldId::SCROLL_LINES).cast_signed())
            }
            kind if kind.is_pointer_motion() => InputAction::Motion,
            kind => {
                assert_eq!(kind, EventType::button(button, held));
                InputAction::Button { button, down: held }
            }
        };
        Self {
            action,
            wid: WindowId(int(FieldId::WINDOW)),
            owner: ConnectionId(int(FieldId::WINDOW_OWNER)),
            position: point(FieldId::LOCATION).into(),
            window_position: point(FieldId::LOCATION_IN_WINDOW).into(),
            modifiers: Modifiers::all()
                .iter()
                .filter(|modifier| flags.contains(modifier.event_flags()))
                .collect(),
            buttons: if held {
                button.mask()
            } else {
                MouseButtons::empty()
            },
        }
    }
}

/// Send a request of an app.
pub(crate) fn send(server: &mut Server, client: Client, request: &impl RequestMessage) -> Outcome {
    send_on(server, client, PortKind::Connection, request)
}

/// Send a request of an app on one of its ports.
pub(crate) fn send_on(
    server: &mut Server,
    client: Client,
    port: PortKind,
    request: &impl RequestMessage,
) -> Outcome {
    send_bytes(server, client, port, &request.encode())
}

/// Send the bytes of a request of an app.
pub(crate) fn send_bytes(
    server: &mut Server,
    client: Client,
    port: PortKind,
    request: &[u8],
) -> Outcome {
    let (id, pid) = (client.id, client.pid.0);
    let fx = client::send(&mut server.inner, id, pid, 1, port, request);
    server.outcome(fx)
}

/// Send a request about a window, from its app.
pub(crate) fn send_for(
    server: &mut Server,
    window: WindowKey,
    request: &impl RequestMessage,
) -> Outcome {
    let client = server.app_of(window);
    send(server, client, request)
}

/// Whether a request was carried out, by its answer.
pub(crate) fn succeeded(outcome: &Outcome) -> bool {
    client::retcode(outcome.reply.as_ref().expect("an answer")) == 0
}

/// The first window that [`hit_test`] looks at. The others are behind it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum HitStart {
    Front,
    At(WindowId),
    Below(WindowId),
}

/// `FindWindow`, which any app may ask: the window at a point, or the menu bar.
pub(crate) fn hit_test(
    server: &mut Server,
    point: DesktopPoint,
    start: HitStart,
) -> Option<FoundWindow> {
    let (start, place) = match start {
        HitStart::Front => (WindowId::NONE, OrderPlace::Above),
        HitStart::At(wid) => (wid, OrderPlace::Above),
        HitStart::Below(wid) => (wid, OrderPlace::Below),
    };
    let request = FindWindow {
        start,
        relation: place.into(),
        point,
        unknown_48: 0,
        unknown_52: 0,
    };
    let anyone = server.clients[0];
    let answer = send(server, anyone, &request).reply.expect("an answer");
    let [x, y, wid, owner] = [12, 16, 20, 24].map(|at| client::word(&answer, at));
    (wid != 0).then(|| FoundWindow {
        window: WindowId(wid),
        owner: ConnectionId(owner),
        point: WindowPoint::new(x.cast_signed(), y.cast_signed()),
    })
}

/// Commit a transaction of one operation.
pub(crate) fn commit(server: &mut Server, client: Client, operation: Operation) -> Outcome {
    let list = OperationList::write(&[operation]);
    send(server, client, &TransactionCommitAsync { list })
}

pub(crate) fn server_with_scale(width: u32, height: u32, scale: u32) -> Server {
    Server::new(Config {
        desktop: DesktopSize::new(width, height),
        scale: DisplayScale::new(scale),
        hotkeys: false,
    })
}

pub(crate) fn server_with_size(width: u32, height: u32) -> Server {
    server_with_scale(width, height, 1)
}

pub(crate) fn server() -> Server {
    server_with_size(1280, 800)
}

/// A connection and its process.
#[derive(Clone, Copy)]
pub(crate) struct Client {
    pub(crate) id: ConnectionId,
    pub(crate) pid: Pid,
}

pub(crate) fn open(server: &mut Server, pid: u32) -> Client {
    Client {
        id: relay_socket(server),
        pid: Pid(pid),
    }
}

/// Say whose a connection is, as an app's first message does. Returns whether the server took it.
pub(crate) fn register(server: &mut Server, client: Client) -> bool {
    let request = client::new_connection("com.apple.calculator");
    succeeded(&send_on(server, client, PortKind::Session, &request))
}

/// A new connection of a process. The process's first one also registers its application, and something presents its frames.
pub(crate) fn connect(server: &mut Server, pid: u32) -> Client {
    let first = !server.is_connected(Pid(pid));
    let client = open(server, pid);
    assert!(register(server, client));
    server.clients.push(client);
    if !first {
        return client;
    }
    let process = psn_of(client.pid);
    let application = CreateApplication {
        process,
        pid: client.pid,
        name: "App".into(),
        session: AuditSessionId(0),
        unknown_44: 0,
        unknown_48: 0,
        for_other: false,
        connection: ConnectionId(0),
        notifications: ProcessNotificationMask::empty(),
    };
    assert!(succeeded(&send(server, client, &application)));
    let every_change_of_the_keys = SetNotifications {
        process,
        set: [
            ProcessNotification::KEY_FOCUS_TAKEN,
            ProcessNotification::KEY_FOCUS_RETURNED,
            ProcessNotification::KEY_FOCUS_DISPLACED,
            ProcessNotification::TYPING_FOCUS_CHANGED,
        ]
        .map(ProcessNotification::interest)
        .into_iter()
        .collect(),
        clear: ProcessNotificationMask::empty(),
    };
    assert!(succeeded(&send(server, client, &every_change_of_the_keys)));
    if server.render_server.is_none() {
        let render_server = server.connect(Peer::RenderServer(Pid(900))).unwrap();
        let hello = Hello::RenderServer;
        let _ = server.inner.handle(render_server, hello);
        server.render_server = Some(render_server);
    }
    client
}

/// Have a relay say what kind of app `client` is. It leaves again, so that no activation waits for its answer.
pub(crate) fn set_app_type(server: &mut Server, client: Client, app_type: AppType) -> Outcome {
    let relay = relay_socket(server);
    let (pid, port) = (client.pid.0, PortKind::Session);
    let ask = GetSessionPort.encode();
    let _ = client::send(&mut server.inner, relay, pid, 1, port, &ask);
    let psn = psn_of(client.pid);
    let report = FromRelay::AppTypeReported { psn, app_type };
    let fx = server.inner.handle(relay, report);
    let _ = server.inner.disconnect(relay);
    server.outcome(fx)
}

/// The serial number that a test's process has. The lowest ones are reserved.
pub(crate) const fn psn_of(pid: Pid) -> ProcessSerialNumber {
    ProcessSerialNumber {
        high: 0,
        low: 0x1000 + pid.0,
    }
}

pub(crate) const fn rect(x: i32, y: i32, width: u32, height: u32) -> DesktopRect {
    DesktopRect::new(x, y, width, height)
}

/// A region of one rectangle in whatever unit a request has it.
fn region<U>(rect: DesktopRect) -> Region<U> {
    let (x, y) = rect.origin.to_tuple();
    let (width, height) = rect.size.to_i32().to_tuple();
    Region::from_box(Box2D::from_origin_and_size(
        euclid::point2(x, y),
        euclid::size2(width, height),
    ))
}

pub(crate) fn create(server: &mut Server, client: Client, width: u32, height: u32) -> WindowKey {
    let request = CreateWindow {
        backing: BackingType::BUFFERED,
        shape: region(rect(0, 0, width, height)),
        flags: 0,
        tags: WindowTags::empty(),
        unknown_72: 0,
    };
    let created = send(server, client, &request).reply.expect("an answer");
    let window = (client.pid, WindowId(client::word(&created, 8)));
    let _ = set_context(server, window, LayerContextId(7));
    window
}

/// Say which layer context fills a window. Every new window has one, so the render server draws it.
pub(crate) fn set_context(
    server: &mut Server,
    window: WindowKey,
    context: LayerContextId,
) -> Outcome {
    let wid = window.1;
    send_for(
        server,
        window,
        &SetWindowLayerContext {
            window: wid,
            context,
        },
    )
}

pub(crate) fn create_at(server: &mut Server, client: Client, bounds: DesktopRect) -> WindowKey {
    let window = create(server, client, bounds.size.width, bounds.size.height);
    let _ = move_to(server, window, bounds.origin.x, bounds.origin.y);
    window
}

/// Send a message of the render server.
pub(crate) fn tell_from_render_server(server: &mut Server, message: FromRenderServer) -> Outgoing {
    let render_server = server.render_server.expect("the render server");
    let fx = server.inner.handle(render_server, message);
    assert!(fx.deliveries.iter().all(|sent| sent.to == render_server));
    fx
}

/// Present a new frame, which is transparent. Returns whether the screen changed.
pub(crate) fn flush(server: &mut Server, window: WindowKey, width: u32, height: u32) -> bool {
    flush_pixels(server, window, PixelSize::new(width, height), &[])
}

/// Present a new frame of which these are the first pixels. Returns whether the screen changed.
pub(crate) fn flush_pixels(
    server: &mut Server,
    (_, wid): WindowKey,
    size: PixelSize,
    pixels: &[u8],
) -> bool {
    let render_server = server.render_server.expect("the render server");
    let fx = present_frame(&mut server.inner, render_server, wid, size, pixels);
    fx.redraw
}

pub(crate) fn register_item(
    server: &mut Server,
    client: Client,
    item: WindowKey,
    registration: StatusItemRegistration,
) -> Outcome {
    let operation = Operation::RegisterStatusItem {
        window: item.1,
        display: None,
        registration,
    };
    commit(server, client, operation)
}

/// Register a status item that asks for nothing special.
pub(crate) fn status_item(server: &mut Server, client: Client, item: WindowKey) -> Outcome {
    register_item(server, client, item, StatusItemRegistration::default())
}

pub(crate) fn move_to(server: &mut Server, window: WindowKey, x: i32, y: i32) -> Outcome {
    let request = MoveWindowOnMatchingDisplayChangedSeed {
        window: window.1,
        origin: DesktopPoint::new(x, y),
        seed: DisplayChangedSeed(4),
    };
    send_for(server, window, &request)
}

pub(crate) fn resize(server: &mut Server, window: WindowKey, width: u32, height: u32) -> Outcome {
    let request = ShapeWindow {
        window: window.1,
        shape: region(rect(0, 0, width, height)),
        unknown_72: 1,
        unknown_76: 0,
        second_shape: Vec::new(),
    };
    send_for(server, window, &request)
}

pub(crate) fn set_resolution(server: &mut Server, window: WindowKey, resolution: f64) -> Outcome {
    let request = SetWindowResolution {
        window: window.1,
        resolution: PixelScale::new(resolution),
    };
    send_for(server, window, &request)
}

pub(crate) fn set_property(
    server: &mut Server,
    window: WindowKey,
    key: &str,
    value: PropertyValue,
) -> Outcome {
    let request = SetWindowProperty {
        window: window.1,
        key: key.into(),
        value,
    };
    send_for(server, window, &request)
}

pub(crate) fn set_title(server: &mut Server, window: WindowKey, title: &str) -> Outcome {
    let title = PropertyValue::String(title.into());
    set_property(server, window, "kCGSWindowTitle", title)
}

pub(crate) fn set_tags(server: &mut Server, window: WindowKey, tags: WindowTags) {
    let request = SetWindowListTags {
        windows: vec![window.1],
        tags,
        clear: false,
    };
    let _ = send_for(server, window, &request);
}

pub(crate) fn set_level(server: &mut Server, window: WindowKey, level: WindowLevel) -> Outcome {
    let request = SetWindowLevel {
        window: window.1,
        level,
    };
    send_for(server, window, &request)
}

pub(crate) fn release(server: &mut Server, window: WindowKey) -> Outcome {
    let request = TerminateWindow { window: window.1 };
    send_for(server, window, &request)
}

/// Open a presented window on top, as an app does, and the app's first one asks to be the front
/// app, as its LaunchServices check-in does (`SLPSSetFrontProcess` with its own PSN). Nothing
/// else activates an app.
pub(crate) fn add_window(
    server: &mut Server,
    client: Client,
    title: &str,
    level: WindowLevel,
    bounds: DesktopRect,
) -> WindowKey {
    let first = server.front_window_for(client.pid).is_none();
    let key = add_window_quietly(server, client, title, level, bounds);
    if first && i32::from(level) < i32::from(WindowLevel::DOCK) {
        let _ = request_front(server, client, client.pid, FrontOptions::empty());
    }
    key
}

pub(crate) fn request_front(
    server: &mut Server,
    client: Client,
    target: Pid,
    options: FrontOptions,
) -> Outcome {
    let request = SetFrontProcess {
        process: psn_of(target),
        options,
        window: WindowId::NONE,
    };
    send(server, client, &request)
}

/// Open a presented window on top without asking for anything else.
pub(crate) fn add_window_quietly(
    server: &mut Server,
    client: Client,
    title: &str,
    level: WindowLevel,
    bounds: DesktopRect,
) -> WindowKey {
    let DesktopSize { width, height, .. } = bounds.size;
    let window = create(server, client, width, height);
    let _ = move_to(server, window, bounds.origin.x, bounds.origin.y);
    let _ = set_title(server, window, title);
    let _ = set_level(server, window, level);
    let scale = server.display().scale_factor();
    flush(server, window, width * scale, height * scale);
    server.mark_presented(window);
    let _ = order(server, window, OrderPlace::Above);
    window
}

/// The input events in `fx` with their recipients.
pub(crate) fn inputs(fx: &Outcome) -> Vec<(ConnectionId, InputEvent)> {
    fx.events
        .iter()
        .filter_map(|&(to, event)| match event {
            Event::Input(event) => Some((to, event)),
            _ => None,
        })
        .collect()
}

/// Set an app's background mask without a shape, as HIToolbox does when menu tracking starts.
pub(crate) fn set_background_mask(server: &mut Server, client: Client, mask: EventMask) -> Outcome {
    set_background(server, client, mask, None)
}

/// Set an app's background events. Without a `shape` it keeps the one it has, if any.
pub(crate) fn set_background(
    server: &mut Server,
    client: Client,
    mask: EventMask,
    shape: Option<Shape>,
) -> Outcome {
    let request = SetBackgroundEventMaskAndShape {
        mask,
        sets_shape: shape.is_some(),
        shape: match shape {
            None | Some(Shape::Null) => Region::default(),
            Some(Shape::Rect(rect)) => region(rect),
        },
    };
    send(server, client, &request)
}

/// Where an app wants its background events.
#[derive(Clone, Copy)]
pub(crate) enum Shape {
    /// No shape, which is the whole screen.
    Null,
    /// A rectangle, which can be empty.
    Rect(DesktopRect),
}

pub(crate) fn move_pointer(server: &mut Server, x: i32, y: i32, time: HostTime) -> Outcome {
    server.input(Input::Motion(DesktopPoint::new(x, y)), time)
}

/// The mask HIToolbox sets while it tracks a menu: mouse downs and ups, drags and moves.
pub(crate) const TRACKING_MASK: EventMask = EventMask::from_bits_retain(0x0240_00fe);

pub(crate) fn events_to(fx: &Outcome, to: ConnectionId) -> Vec<InputEvent> {
    inputs(fx)
        .into_iter()
        .filter(|&(recipient, _)| recipient == to)
        .map(|(_, event)| event)
        .collect()
}

pub(crate) const fn left(down: bool) -> Input {
    Input::Button {
        code: MouseButton::Left.evdev(),
        down,
    }
}

/// A turn of the wheel by this many lines vertically.
pub(crate) fn scroll(lines: i32) -> Input {
    Input::Scroll(Scroll {
        lines: euclid::vec2(0, lines),
        ..Scroll::default()
    })
}

/// A part of a gesture of fingers.
pub(crate) fn gesture(phase: ScrollPhase) -> Input {
    Input::Scroll(Scroll {
        continuous: true,
        phase,
        ..Scroll::default()
    })
}

/// Who was told it gained or lost activation in `fx`: `(connection, active)`.
pub(crate) fn activations(fx: &Outcome) -> Vec<(ConnectionId, bool)> {
    fx.events
        .iter()
        .filter_map(|&(to, event)| match event {
            Event::Activation(active) => Some((to, active)),
            _ => None,
        })
        .collect()
}

pub(crate) fn order(server: &mut Server, window: WindowKey, place: OrderPlace) -> Outcome {
    order_against(server, window, place, WindowId::NONE)
}

pub(crate) fn order_against(
    server: &mut Server,
    window: WindowKey,
    place: OrderPlace,
    against: WindowId,
) -> Outcome {
    let request = OrderWindow {
        window: window.1,
        mode: place.into(),
        against,
    };
    send_for(server, window, &request)
}

pub(crate) fn order_group(
    server: &mut Server,
    window: WindowKey,
    place: OrderPlace,
    against: WindowId,
) -> Outcome {
    let operation = Operation::OrderGroup {
        window: window.1,
        mode: place.into(),
        against,
    };
    let client = server.app_of(window);
    commit(server, client, operation)
}

pub(crate) fn attach(
    server: &mut Server,
    parent: WindowKey,
    child: WindowKey,
    ordering: GroupOrdering,
) {
    let request = AddWindowToWindowOrderingGroup {
        window: child.1,
        place: ordering,
        parent: parent.1,
    };
    let _ = send_for(server, child, &request);
}

pub(crate) fn key_event(code: u32, down: bool) -> Input {
    Input::Key {
        code: XkbKeycode::from(EvdevCode(code)),
        down,
    }
}

/// What an app says of its menu bar with its image window, and a highlight at `highlight` if it has a menu open.
pub(crate) fn menu_bars(image: WindowKey, highlight: Option<f32>) -> MenuBarRecord {
    MenuBarRecord {
        image_window: image.1,
        available_space: Some(DesktopLength::new(758)),
        highlight: highlight
            .map(|x| MenuBarRect::new(euclid::point2(x, 0.0), euclid::size2(50.0, 24.0))),
        tint: Some(Rgba8::from_u8_array([0, 112, 245, 255])),
        ..MenuBarRecord::default()
    }
}

/// `SetMenuBars` with one bar, that says what `record` does.
pub(crate) fn set_menu_bar(server: &mut Server, client: Client, record: MenuBarRecord) -> Outcome {
    let null = MenuBarTitle::new(
        euclid::point2(f64::INFINITY, f64::INFINITY),
        euclid::Size2D::zero(),
    );
    let title = record.highlight.map_or(null, |at| {
        MenuBarTitle::new(
            euclid::point2(at.origin.x.into(), at.origin.y.into()),
            euclid::size2(at.size.width.into(), at.size.height.into()),
        )
    });
    let request = SetMenuBars {
        bars: vec![MenuBar {
            image_window: record.image_window,
            image_window_light: WindowId::NONE,
            image_window_dark: WindowId::NONE,
            inactive_image_window: record.inactive_image_window,
            inactive_image_window_light: WindowId::NONE,
            inactive_image_window_dark: WindowId::NONE,
            flags: record.flags,
            display: DisplayId::MAIN,
            space: SpaceId(0),
            revealed: f32::from(u8::from(record.revealed)),
            reveal_duration: 0.0,
            status_bar_space: record.available_space,
            title,
            second_title: null,
        }],
        attributes: MenuBarAttributes {
            full_screen_fill_window: WindowId::NONE,
            full_screen_apple_window: WindowId::NONE,
            filter: 0,
            active_material: None,
            inactive_material: None,
            title_material: None,
            title_tint: record
                .tint
                .map_or(AlphaColor::TRANSPARENT, AlphaColor::from),
            has_hidden_bar: false,
            right_to_left: record.rtl,
            increased_contrast: record.increased_contrast,
            reduce_transparency: record.reduce_transparency,
        },
    };
    send(server, client, &request)
}

pub(crate) fn highlight_x(server: &Server) -> Option<f32> {
    server.menu_bar().highlight.map(|rect| rect.origin.x)
}

/// Two apps with overlapping windows, B on top and active: A at (0, 100), B at (100, 100).
pub(crate) fn two_apps() -> (Server, Client, Client, WindowKey, WindowKey) {
    let mut server = server();
    let a = connect(&mut server, 10);
    let b = connect(&mut server, 20);
    let normal = WindowLevel::NORMAL;
    let a_window = add_window(&mut server, a, "A", normal, rect(0, 100, 200, 200));
    let b_window = add_window(&mut server, b, "B", normal, rect(100, 100, 200, 200));
    assert_eq!(server.active_pid(), Some(b.pid));
    (server, a, b, a_window, b_window)
}
