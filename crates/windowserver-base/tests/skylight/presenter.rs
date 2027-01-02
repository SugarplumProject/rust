//! The presenter, which is the render server: which of its frames are taken, and what it is told about the windows.

use sugarplum_ipc::Hello;
use sugarplum_ipc::relay::FromRelay;
use sugarplum_ipc::render_server::{FromRenderServer, ToRenderServer};
use sugarplum_models::{
    BackingType, BufferId, ConnectionId, DesktopPoint, DesktopSize, FrameNumber, HostTime, Pid,
    PortHandle, PortKind, Rows, Seq, WindowId, WindowTags,
};
use sugarplum_skylight_protocol::handshake::NewConnectionPort;
use sugarplum_skylight_protocol::message::Message;
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::session::SessionUser;
use sugarplum_windowserver_base::{
    Backings, Config, Outgoing, Peer, ToClient, WindowKey, WindowServer,
};

use crate::support::{
    SharedMemory, flush, present_frame, relay_socket, release, render_server, reply, retcode, send,
    server, set_context, shaped_client, window_region,
};

#[test]
fn the_presenter_is_no_app_and_its_requests_do_nothing() {
    let mut server = server();
    let (client, window) = shaped_client(&mut server, 1000, 232, 321);
    let _ = set_context(&mut server, client, 1000, window, 7);
    let presenting = render_server(&mut server);
    assert_eq!(server.pid_of(presenting), None);
    assert!(!server.is_render_server(client));
    flush(&mut server, presenting, window, 232, 321);
    let key = (Pid(1000), window);
    let size = sugarplum_models::PixelSize::new(232, 321);
    assert_eq!(server.window(key).unwrap().backing_size(), size);
    let fx = release(&mut server, presenting, 1000, window);
    assert!(fx.deliveries.is_empty());
    assert!(server.window(key).is_some(), "it cannot release windows");
    // The app can.
    let _ = release(&mut server, client, 1000, window);
    assert!(server.window(key).is_none());
}

/// What the compositor's `Scene::import_dirty` does for every dirty window: take the server's copy of its pixels, check that it
/// has the whole frame (`Window::bitmap`), and mark the window presented. Nothing is marked by hand.
fn import_dirty(server: &mut WindowServer<SharedMemory>) -> Vec<WindowKey> {
    let dirty: Vec<WindowKey> = server
        .dirty_windows()
        .map(sugarplum_windowserver_base::Window::key)
        .collect();
    let mut imported = Vec::new();
    for key in dirty {
        let (Some(win), Some(pixels)) = (server.window(key), server.backings().pixels(key)) else {
            continue;
        };
        if win.bitmap(pixels).is_none() {
            continue;
        }
        server.mark_presented(key);
        imported.push(key);
    }
    imported
}

fn presenter_deliveries(fx: &Outgoing, presenter: ConnectionId) -> Vec<&ToRenderServer> {
    fx.deliveries
        .iter()
        .filter(|delivery| delivery.to == presenter)
        .map(|delivery| match &delivery.message {
            ToClient::RenderServer(message) => message,
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn a_frame_reaches_the_screen_only_at_the_backing_size_the_server_expects() {
    use sugarplum_skylight_protocol::window::{
        MoveWindowOnMatchingDisplayChangedSeed, OrderFrontConditionally, ShapeWindow,
    };
    // A display whose scale is 2, as the Debian VM's compositor had: a window's backing is twice its size even though the
    // app's layer says 1.
    let config = Config {
        desktop: DesktopSize::new(1280, 800),
        scale: sugarplum_models::DisplayScale::new(2),
        hotkeys: false,
    };
    let mut server = WindowServer::new(config, SessionUser::default(), SharedMemory::default());
    let pid = 87;
    let call = |server: &mut WindowServer<SharedMemory>, client, token, port, payload: &[u8]| {
        let message = FromRelay::Request {
            pid: Pid(pid),
            token: Some(Seq(token)),
            port,
            msgh_id: Message::parse(payload).unwrap().header.id,
            payload: payload.to_vec(),
        };
        server.handle(client, message)
    };
    let client = relay_socket(&mut server);
    let hello = NewConnectionPort {
        event_port: PortHandle(3),
        bundle: "com.apple.calculator".into(),
        unknown_56: 0,
        unknown_60: 0,
        unknown_64: 1,
    };
    let _ = call(
        &mut server,
        client,
        1,
        PortKind::Session,
        &RequestMessage::encode(&hello),
    );
    let create = sugarplum_skylight_protocol::window::CreateWindow {
        backing: BackingType::BUFFERED,
        shape: window_region(0, 0).cast_unit(),
        flags: 0,
        tags: WindowTags::empty(),
        unknown_72: 0,
    };
    let created = reply(&call(
        &mut server,
        client,
        2,
        PortKind::Connection,
        &RequestMessage::encode(&create),
    ));
    let wid = WindowId(u32::from_le_bytes(
        Message::parse(&created).unwrap().body[8..12]
            .try_into()
            .unwrap(),
    ));
    let shape = ShapeWindow {
        window: wid,
        shape: window_region(232, 321),
        unknown_72: 5,
        unknown_76: 1,
        second_shape: Vec::new(),
    };
    let _ = call(
        &mut server,
        client,
        3,
        PortKind::Connection,
        &RequestMessage::encode(&shape),
    );
    let moved = MoveWindowOnMatchingDisplayChangedSeed {
        window: wid,
        origin: DesktopPoint::new(840, 60),
        seed: sugarplum_models::DisplayChangedSeed(4),
    };
    let _ = call(
        &mut server,
        client,
        0,
        PortKind::Connection,
        &RequestMessage::encode(&moved),
    );
    let _ = call(
        &mut server,
        client,
        4,
        PortKind::Connection,
        &RequestMessage::encode(&shape),
    );
    let order = OrderFrontConditionally {
        psn: sugarplum_models::ProcessSerialNumber { high: 0, low: 1 },
        window: wid,
        time: HostTime::default(),
    };
    let _ = call(
        &mut server,
        client,
        5,
        PortKind::Connection,
        &RequestMessage::encode(&order),
    );
    let key = (Pid(pid), wid);
    let rect = server.window(key).unwrap().rect();
    assert_eq!(
        (
            rect.origin.x,
            rect.origin.y,
            rect.size.width,
            rect.size.height
        ),
        (840, 60, 232, 321)
    );

    // The presenter's hello is answered, and that is the only thing it is sent.
    let presenting = server.connect(Peer::RenderServer(Pid(900))).unwrap();
    let fx = server.handle(presenting, Hello::RenderServer);
    assert_eq!(
        presenter_deliveries(&fx, presenting),
        [&ToRenderServer::Attached]
    );
    // It is told of the size that the server will take, which has the display's two pixels per point.
    let wanted = sugarplum_models::PixelSize::new(464, 642);
    let fx = set_context(&mut server, client, pid, wid, 7);
    let sent = presenter_deliveries(&fx, presenting);
    assert!(
        matches!(sent[..], [ToRenderServer::WindowLayers(layers)] if layers.size == wanted),
        "{sent:?}"
    );

    // The layer's own size is not the backing of a window on this display: there are no buffers for frames of it, and the window
    // stays off screen.
    let layer = sugarplum_models::PixelSize::new(232, 321);
    let fx = present_frame(&mut server, presenting, wid, layer, &[]);
    assert_eq!(
        presenter_deliveries(&fx, presenting),
        [&ToRenderServer::BuffersRefused { wid, size: layer }]
    );
    assert!(import_dirty(&mut server).is_empty());
    assert_eq!(server.window_list().0["windows"][0]["onscreen"], false);
    // At the backing size there are, the frame in one of them is taken, and the import puts it on screen.
    let fx = present_frame(&mut server, presenting, wid, wanted, &[0xff]);
    assert!(fx.redraw);
    let sent = presenter_deliveries(&fx, presenting);
    assert!(
        matches!(sent[..], [&ToRenderServer::BufferReleased { wid: of, taken: true, .. }] if of == wid),
        "{sent:?}"
    );
    assert_eq!(import_dirty(&mut server), [key]);
    let (list, _) = server.window_list();
    let main = &list["windows"][0];
    assert_eq!(
        (main["onscreen"].as_bool(), main["ordered_in"].as_bool()),
        (Some(true), Some(true))
    );
    assert_eq!(
        (main["bounds"]["x"].as_i64(), main["bounds"]["y"].as_i64()),
        (Some(840), Some(60))
    );
}

#[test]
fn a_frame_for_a_window_that_is_not_ordered_in_is_stored_and_does_not_show_it() {
    use sugarplum_skylight_protocol::window::OrderFrontConditionally;
    let mut server = server();
    let (client, wid) = shaped_client(&mut server, 1400, 100, 100);
    let _ = set_context(&mut server, client, 1400, wid, 7);
    let presenting = render_server(&mut server);
    flush(&mut server, presenting, wid, 100, 100);
    let window = server.window((Pid(1400), wid)).unwrap();
    assert_eq!(
        window.backing_size(),
        sugarplum_models::PixelSize::new(100, 100),
        "the frame is stored"
    );
    assert!(
        !window.is_ordered_in(),
        "a frame does not order a window in"
    );
    // Ordering it in shows it, with the stored frame.
    let order = OrderFrontConditionally {
        psn: sugarplum_models::ProcessSerialNumber { high: 0, low: 1 },
        window: wid,
        time: HostTime::default(),
    };
    let answered = reply(&send(
        &mut server,
        client,
        1400,
        20,
        PortKind::Connection,
        &RequestMessage::encode(&order),
    ));
    assert_eq!(retcode(&answered), 0);
    assert!(server.window((Pid(1400), wid)).unwrap().is_ordered_in());
}

/// What the presenter connection was sent in `fx`, as the window ids of its `WindowGone` messages (and a marker for any
/// other message, so an unexpected delivery fails the comparison too).
fn gone_to(fx: &Outgoing, presenter: ConnectionId) -> Vec<Result<WindowId, String>> {
    presenter_deliveries(fx, presenter)
        .into_iter()
        .map(|message| match message {
            ToRenderServer::WindowGone { wid } => Ok(*wid),
            other => Err(format!("{other:?}")),
        })
        .collect()
}

#[test]
fn a_released_window_is_told_to_its_presenter_and_its_memory_goes() {
    let mut server = server();
    let (client, wid) = shaped_client(&mut server, 1700, 100, 100);
    let (_, other) = shaped_client(&mut server, 1701, 100, 100);
    let _ = set_context(&mut server, client, 1700, wid, 7);
    let presenting = render_server(&mut server);
    flush(&mut server, presenting, wid, 100, 100);
    assert!(server.backings().pixels((Pid(1700), wid)).is_some());
    assert_eq!(server.backings().buffers().len(), 2);
    let fx = release(&mut server, client, 1700, wid);
    assert_eq!(gone_to(&fx, presenting), [Ok(wid)]);
    assert!(server.window((Pid(1700), wid)).is_none());
    assert!(server.backings().pixels((Pid(1700), wid)).is_none());
    assert!(server.backings().buffers().is_empty());
    // Releasing a window the server no longer has tells no one again.
    let fx = release(&mut server, client, 1700, wid);
    assert!(gone_to(&fx, presenting).is_empty());
    assert!(server.window((Pid(1701), other)).is_some());
}

#[test]
fn a_connection_going_away_tells_the_presenter_of_each_of_its_windows() {
    let mut server = server();
    let (first, first_window) = shaped_client(&mut server, 1710, 100, 100);
    let (second, second_window) = shaped_client(&mut server, 1710, 100, 100);
    let presenting = render_server(&mut server);
    for (client, window) in [(first, first_window), (second, second_window)] {
        let _ = set_context(&mut server, client, 1710, window, 7);
        flush(&mut server, presenting, window, 100, 100);
    }
    // The process still has a connection after the first goes: the presenter hears of that window only.
    let fx = server.disconnect(first);
    assert_eq!(gone_to(&fx, presenting), [Ok(first_window)]);
    assert_eq!(server.backings().buffers().len(), 2);
    let fx = server.disconnect(second);
    assert_eq!(gone_to(&fx, presenting), [Ok(second_window)]);
    assert!(server.is_render_server(presenting));
    assert!(server.backings().buffers().is_empty());
    for window in [first_window, second_window] {
        assert!(server.backings().pixels((Pid(1710), window)).is_none());
    }
}

#[test]
fn a_flush_for_a_window_the_server_does_not_have_is_answered_with_window_gone() {
    // Without an answer the presenter would send it for ever.
    let mut server = server();
    let (client, wid) = shaped_client(&mut server, 1720, 100, 100);
    let _ = set_context(&mut server, client, 1720, wid, 7);
    let presenting = render_server(&mut server);
    let flush_message = |wid| FromRenderServer::Flush {
        wid,
        buffer: BufferId(1),
        frame: FrameNumber(1),
        rows: Rows::NONE,
    };
    let send_flush = |server: &mut WindowServer<SharedMemory>, wid| {
        server.handle(presenting, flush_message(wid))
    };
    let unknown = WindowId(wid.0 + 90);
    assert_eq!(
        gone_to(&send_flush(&mut server, unknown), presenting),
        [Ok(unknown)]
    );
    // A window the app released is unknown from then on.
    let _ = release(&mut server, client, 1720, wid);
    assert_eq!(
        gone_to(&send_flush(&mut server, wid), presenting),
        [Ok(wid)]
    );
}
