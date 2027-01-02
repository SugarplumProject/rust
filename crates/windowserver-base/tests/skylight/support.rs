//! The server, its clients and their requests, for the tests of every module.

use sugarplum_ipc::Hello;
use sugarplum_models::{
    BackingType, ConnectionId, DesktopSize, LayerContextId, MessageId, OrderPlace, Pid, PixelSize,
    PortKind, ProcessSerialNumber, StructuralRegionId, StructuralRegionType, WindowId, WindowTags,
};
use sugarplum_skylight_protocol::connection::AddStructuralRegionOfType;
use sugarplum_skylight_protocol::connection::event_stream::{NotificationRecord, StreamRecord};
use sugarplum_skylight_protocol::message::Message;
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::session::SessionUser;
use sugarplum_skylight_protocol::window::{OrderWindow, SetWindowLayerContext, TerminateWindow};
use sugarplum_windowserver_base::{Config, Outgoing, Peer, WindowServer};

use crate::client::new_connection;
pub(crate) use crate::client::{ask, fetch, reply, retcode, send, woken, word};
pub(crate) use crate::relay::relay_socket;
pub(crate) use crate::shared_memory::{SharedMemory, present_frame};

pub(crate) fn server() -> WindowServer<SharedMemory> {
    let config = Config {
        desktop: DesktopSize::new(1280, 800),
        scale: sugarplum_models::DisplayScale::new(1),
        hotkeys: false,
    };
    WindowServer::new(config, SessionUser::default(), SharedMemory::default())
}

pub(crate) fn connect(
    server: &mut WindowServer<SharedMemory>,
    pid: u32,
    bundle: &str,
) -> ConnectionId {
    let client = relay_socket(server);
    let fx = send(
        server,
        client,
        pid,
        1,
        PortKind::Session,
        &new_connection(bundle).encode(),
    );
    // `NewConnectionPort`'s reply carries the connection id.
    let answered = reply(&fx);
    assert_eq!(
        Message::parse(&answered).unwrap().body[8..12],
        client.0.to_le_bytes(),
        "the connection is registered under the socket's id"
    );
    client
}

/// Register an application for a client, with the process serial number `0:low`.
pub(crate) fn application(
    server: &mut WindowServer<SharedMemory>,
    client: ConnectionId,
    pid: u32,
    low: u32,
) {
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

/// The serial number of an app.
pub(crate) const fn psn(low: u32) -> ProcessSerialNumber {
    ProcessSerialNumber { high: 0, low }
}

/// A client with one window.
pub(crate) fn client_with_window(
    server: &mut WindowServer<SharedMemory>,
    pid: u32,
) -> (ConnectionId, WindowId) {
    let client = connect(server, pid, "com.apple.calculator");
    (client, client_window(server, client, pid))
}

/// The bytes of a request with 0xff, which UTF-8 never has, for each `?` in them.
pub(crate) fn not_utf_8(request: &[u8]) -> Vec<u8> {
    let bytes = request.iter();
    bytes
        .map(|&byte| if byte == b'?' { 0xff } else { byte })
        .collect()
}

/// A new window of a client.
pub(crate) fn client_window(
    server: &mut WindowServer<SharedMemory>,
    client: ConnectionId,
    pid: u32,
) -> WindowId {
    use sugarplum_skylight_protocol::window::CreateWindow;
    let create = CreateWindow {
        backing: BackingType::BUFFERED,
        shape: window_region(0, 0).cast_unit(),
        flags: 0,
        tags: WindowTags::empty(),
        unknown_72: 0,
    };
    let created = reply(&send(
        server,
        client,
        pid,
        2,
        PortKind::Connection,
        &RequestMessage::encode(&create),
    ));
    WindowId(word(&created, 8))
}

/// The render server, attached.
pub(crate) fn render_server(server: &mut WindowServer<SharedMemory>) -> ConnectionId {
    let socket = server.connect(Peer::RenderServer(Pid(900))).unwrap();
    let _ = server.handle(socket, Hello::RenderServer);
    socket
}

/// Say which layer context fills a window. The message has no reply.
pub(crate) fn set_context(
    server: &mut WindowServer<SharedMemory>,
    client: ConnectionId,
    pid: u32,
    wid: WindowId,
    context: u32,
) -> Outgoing {
    let request = SetWindowLayerContext {
        window: wid,
        context: LayerContextId(context),
    };
    let request = request.encode();
    send(server, client, pid, 0, PortKind::Connection, &request)
}

/// Present a transparent frame.
pub(crate) fn flush(
    server: &mut WindowServer<SharedMemory>,
    from: ConnectionId,
    wid: WindowId,
    width: u32,
    height: u32,
) {
    let _ = present_frame(server, from, wid, PixelSize::new(width, height), &[]);
}

/// Release a window, without asking for the reply.
pub(crate) fn release(
    server: &mut WindowServer<SharedMemory>,
    client: ConnectionId,
    pid: u32,
    window: WindowId,
) -> Outgoing {
    let request = TerminateWindow { window }.encode();
    send(server, client, pid, 0, PortKind::Connection, &request)
}

/// Order a window with no other to place it against, without asking for the reply.
pub(crate) fn order(
    server: &mut WindowServer<SharedMemory>,
    client: ConnectionId,
    pid: u32,
    window: WindowId,
    place: OrderPlace,
) {
    let request = OrderWindow {
        window,
        mode: place.into(),
        against: WindowId::NONE,
    };
    let _ = send(
        server,
        client,
        pid,
        0,
        PortKind::Connection,
        &request.encode(),
    );
}

/// A region of a window of `width` by `height` points, in the window's own coordinates.
pub(crate) fn window_region(
    width: i32,
    height: i32,
) -> sugarplum_skylight_protocol::formats::region::Region<sugarplum_models::WindowLocal> {
    sugarplum_skylight_protocol::formats::region::Region::from_box(
        sugarplum_models::WindowBox::new(euclid::point2(0, 0), euclid::point2(width, height)),
    )
}

/// A client of `pid` with a window shaped to `width` x `height`.
pub(crate) fn shaped_client(
    server: &mut WindowServer<SharedMemory>,
    pid: u32,
    width: i32,
    height: i32,
) -> (ConnectionId, WindowId) {
    let (client, wid) = client_with_window(server, pid);
    shape_window(server, client, pid, wid, (width, height));
    (client, wid)
}

pub(crate) fn shape_window(
    server: &mut WindowServer<SharedMemory>,
    client: ConnectionId,
    pid: u32,
    window: WindowId,
    (width, height): (i32, i32),
) {
    let shape = sugarplum_skylight_protocol::window::ShapeWindow {
        window,
        shape: window_region(width, height),
        unknown_72: 1,
        unknown_76: 0,
        second_shape: Vec::new(),
    };
    let answered = reply(&send(
        server,
        client,
        pid,
        9,
        PortKind::Connection,
        &RequestMessage::encode(&shape),
    ));
    assert_eq!(retcode(&answered), 0);
}

/// A request as one fixture line gives it.
pub(crate) struct Recorded {
    pub(crate) id: MessageId,
    /// In the relay's forwarded form.
    pub(crate) request: Vec<u8>,
    pub(crate) reply: Vec<u8>,
    /// The position of the connection it came on in the fixture's header, 0 where the fixture has one connection.
    pub(crate) connection: usize,
}

/// The requests of a fixture that `mig-fixture.py` wrote.
pub(crate) fn recorded(fixture: &str) -> Vec<Recorded> {
    let hex = |text: &str| -> Vec<u8> {
        (0..text.len() / 2)
            .map(|at| u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).unwrap())
            .collect()
    };
    fixture
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let mut fields = line.split(' ');
            Recorded {
                id: MessageId(fields.next().unwrap().parse().unwrap()),
                request: hex(fields.next().unwrap()),
                reply: hex(fields.next().unwrap_or("")),
                connection: fields.next().map_or(0, |field| field.parse().unwrap()),
            }
        })
        .collect()
}

/// The notifications that a connection finds in its event stream.
pub(crate) fn notifications(
    server: &mut WindowServer<SharedMemory>,
    client: ConnectionId,
    pid: u32,
) -> Vec<NotificationRecord> {
    let records = fetch(server, client, pid).into_iter();
    let notifications = records.filter_map(|record| match record {
        StreamRecord::Notification(notification) => Some(notification),
        StreamRecord::Event(_) => None,
    });
    notifications.collect()
}

pub(crate) fn status(
    server: &mut WindowServer<SharedMemory>,
    client: ConnectionId,
    pid: u32,
    request: &impl RequestMessage,
) -> i32 {
    retcode(&ask(server, client, pid, 5, &request.encode()))
}

/// The bytes of a whole reply without descriptors: a status of 0 and these words.
pub(crate) fn words_reply<R: RequestMessage>(words: &[u32]) -> Vec<u8> {
    let size = 36 + 4 * words.len() as u32;
    let id = R::ID.0.cast_unsigned() + 100;
    let mut whole = vec![0, size, 0, 0, 0, id, 0, 1, 0];
    whole.extend(words);
    whole.into_iter().flat_map(u32::to_le_bytes).collect()
}

/// A region of so many bands of one span each: 16 bytes for each band.
pub(crate) fn region_of_bands(
    bands: i32,
) -> sugarplum_skylight_protocol::formats::region::Region<sugarplum_models::WindowLocal> {
    // INT_MIN, an empty first band, then one band of one span per row.
    let mut words: Vec<i32> = vec![i32::MIN, 2, 0];
    for row in 0..bands {
        words.extend([4, 0, 10, row + 1]);
    }
    words.extend([2, i32::MAX]);
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    sugarplum_skylight_protocol::formats::region::Region::decode(&bytes).unwrap()
}

/// Reserve so many structural region ids.
pub(crate) fn reserve(
    server: &mut WindowServer<SharedMemory>,
    client: ConnectionId,
    pid: u32,
    count: u32,
) -> Vec<u8> {
    use sugarplum_skylight_protocol::connection::ReserveStructuralRegionIDRange;
    ask(
        server,
        client,
        pid,
        30,
        &RequestMessage::encode(&ReserveStructuralRegionIDRange {
            count,
            unknown_36: 0,
        }),
    )
}

/// The request to add a tracking region.
pub(crate) const fn region(
    id: u64,
    window: WindowId,
    shape: sugarplum_skylight_protocol::formats::region::Region<sugarplum_models::WindowLocal>,
) -> AddStructuralRegionOfType {
    AddStructuralRegionOfType {
        kind: StructuralRegionType::TRACKING,
        window,
        shape,
        parent: StructuralRegionId::NONE,
        layer_context: LayerContextId::NONE,
        y_points_up: false,
        region: StructuralRegionId(id),
    }
}

/// Register an application of the process with this number.
pub(crate) fn register_application(
    server: &mut WindowServer<SharedMemory>,
    client: ConnectionId,
    pid: u32,
    process: sugarplum_models::ProcessSerialNumber,
) {
    use sugarplum_skylight_protocol::session::{
        AuditSessionId, CreateApplication, ProcessNotificationMask,
    };
    let create = CreateApplication {
        process,
        pid: Pid(pid),
        name: "TextEdit".into(),
        session: AuditSessionId(0),
        unknown_44: 0,
        unknown_48: 0,
        for_other: false,
        connection: ConnectionId(0),
        notifications: ProcessNotificationMask::empty(),
    };
    assert_eq!(status(server, client, pid, &create), 0);
}
