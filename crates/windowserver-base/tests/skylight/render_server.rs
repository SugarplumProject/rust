//! The render server: who may be it, what it is told of the windows that have a layer context, and which frames it presents.

use sugarplum_ipc::{ClientMessage, ServerMessage};
use sugarplum_models::{
    ConnectionId, ContextId, DesktopSize, DisplayScale, Pid, PixelScale, PixelSize, PortKind,
    WindowId,
};
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::session::SessionUser;
use sugarplum_skylight_protocol::window::{
    SetWindowLayerContext, SetWindowResolution, ShapeWindow,
};
use sugarplum_windowserver_base::{Backings, Config, Outgoing, Peer, WindowServer};

use crate::support::{
    SharedMemory, connect, present_frame, presenter, release, send, shaped_client, window_region,
};

/// A session on a display with two pixels per point.
fn retina_server() -> WindowServer<SharedMemory> {
    let config = Config {
        desktop: DesktopSize::new(1280, 800),
        scale: DisplayScale::new(2),
        hotkeys: false,
    };
    WindowServer::new(config, SessionUser::default(), SharedMemory::default())
}

/// Say on a new connection that it is the render server, which it is.
fn attach(server: &mut WindowServer<SharedMemory>) -> (ConnectionId, Outgoing) {
    claim(server, Peer::RenderServer(Pid(900)))
}

/// Say on a new connection of this process that it is the render server.
fn claim(server: &mut WindowServer<SharedMemory>, peer: Peer) -> (ConnectionId, Outgoing) {
    let socket = server.connect(peer).unwrap();
    let fx = server.handle(socket, ClientMessage::PresentLayerContexts);
    (socket, fx)
}

/// Say which layer context fills a window. The message has no reply.
fn set_context(
    server: &mut WindowServer<SharedMemory>,
    client: ConnectionId,
    pid: u32,
    wid: WindowId,
    context: u32,
) -> Outgoing {
    let request = SetWindowLayerContext {
        wid,
        context: ContextId(context),
    };
    let request = request.encode();
    send(server, client, pid, 0, PortKind::Connection, &request)
}

/// Give a window another size, without asking for the reply.
fn shape(
    server: &mut WindowServer<SharedMemory>,
    client: ConnectionId,
    pid: u32,
    wid: WindowId,
    (width, height): (i32, i32),
) -> Outgoing {
    let request = ShapeWindow {
        wid,
        shape: window_region(width, height),
        mode: 1,
        flag: false,
    };
    let request = request.encode();
    send(server, client, pid, 0, PortKind::Connection, &request)
}

/// What a client was sent.
fn told(fx: &Outgoing, client: ConnectionId) -> Vec<ServerMessage> {
    let deliveries = fx.deliveries.iter();
    let to_client = deliveries.filter(|delivery| delivery.to == client);
    to_client.map(|delivery| delivery.message.clone()).collect()
}

const fn context_of(
    wid: WindowId,
    context: u32,
    (width, height): (u32, u32),
    scale: f64,
) -> ServerMessage {
    ServerMessage::WindowLayerContext {
        wid,
        context: ContextId(context),
        size: PixelSize::new(width, height),
        scale: PixelScale::new(scale),
    }
}

/// Whether the last frame in `fx` was taken.
fn taken(fx: &Outgoing, client: ConnectionId) -> bool {
    matches!(
        told(fx, client).last(),
        Some(ServerMessage::BufferReleased { taken: true, .. })
    )
}

#[test]
fn only_the_program_that_the_session_trusts_becomes_the_render_server() {
    let mut server = retina_server();
    let (client, wid) = shaped_client(&mut server, 1000, 50, 40);
    let _ = set_context(&mut server, client, 1000, wid, 7);
    // Neither while there is none nor beside the real one, and none of them takes its place or hears of a window.
    let impostors = [
        Peer::Unknown,
        Peer::Process(Pid(900)),
        Peer::Process(Pid(1000)),
    ];
    let refuse_all = |server: &mut WindowServer<SharedMemory>| {
        for peer in impostors {
            let (socket, fx) = claim(server, peer);
            assert_eq!(told(&fx, socket), [ServerMessage::PresenterRefused]);
            assert!(!server.is_presenter(socket));
            let fx = present_frame(server, socket, wid, PixelSize::new(100, 80), &[1]);
            assert!(told(&fx, socket).is_empty());
        }
    };
    refuse_all(&mut server);
    let (renderer, fx) = attach(&mut server);
    assert_eq!(
        told(&fx, renderer)[1..],
        [context_of(wid, 7, (100, 80), 2.0)]
    );
    refuse_all(&mut server);
    assert!(server.is_presenter(renderer));
    let _ = server.disconnect(renderer);
    refuse_all(&mut server);
    // The one that launchd starts again.
    let (next, fx) = claim(&mut server, Peer::RenderServer(Pid(901)));
    assert_eq!(told(&fx, next)[1..], [context_of(wid, 7, (100, 80), 2.0)]);
}

#[test]
fn a_session_has_one_render_server_at_a_time() {
    let mut server = retina_server();
    let (first, fx) = attach(&mut server);
    assert!(matches!(
        told(&fx, first)[..],
        [ServerMessage::PresenterAttached { display }] if display.scale_factor() == 2
    ));
    assert!(server.is_presenter(first));
    // Neither it nor another becomes it again.
    let fx = server.handle(first, ClientMessage::PresentLayerContexts);
    assert_eq!(told(&fx, first), [ServerMessage::PresenterRefused]);
    let (second, fx) = attach(&mut server);
    assert_eq!(told(&fx, second), [ServerMessage::PresenterRefused]);
    // An app's connection and an app's presenter do not either, and the render server is no app's presenter.
    let _ = server.disconnect(first);
    let app = connect(&mut server, 1000, "com.apple.calculator");
    let library = presenter(&mut server, 1000);
    for client in [app, library] {
        let fx = server.handle(client, ClientMessage::PresentLayerContexts);
        assert_eq!(told(&fx, client), [ServerMessage::PresenterRefused]);
    }
    let fx = server.handle(second, ClientMessage::PresentLayerContexts);
    assert!(matches!(
        told(&fx, second)[..],
        [ServerMessage::PresenterAttached { .. }]
    ));
    let fx = server.handle(second, ClientMessage::Present { pid: Pid(900) });
    assert_eq!(told(&fx, second), [ServerMessage::PresenterRefused]);
}

#[test]
fn it_is_told_of_each_window_with_a_context_and_of_what_changes_there() {
    let mut server = retina_server();
    let (client, early) = shaped_client(&mut server, 1000, 232, 321);
    let (other_client, other) = shaped_client(&mut server, 1001, 50, 40);
    let _ = set_context(&mut server, client, 1000, early, 7);
    // At its attach it hears of those that have one.
    let (renderer, fx) = attach(&mut server);
    let messages = told(&fx, renderer);
    assert!(matches!(
        messages[0],
        ServerMessage::PresenterAttached { .. }
    ));
    assert_eq!(messages[1..], [context_of(early, 7, (464, 642), 2.0)]);
    // Then of each that gets one, but only if something is new.
    let fx = set_context(&mut server, other_client, 1001, other, 8);
    assert_eq!(told(&fx, renderer), [context_of(other, 8, (100, 80), 2.0)]);
    let fx = set_context(&mut server, other_client, 1001, other, 8);
    assert!(told(&fx, renderer).is_empty());
    // Another app cannot say what fills a window.
    let fx = set_context(&mut server, client, 1000, other, 9);
    assert!(told(&fx, renderer).is_empty());

    // A window without an extent takes no frame.
    let fx = shape(&mut server, client, 1000, early, (0, 0));
    assert_eq!(told(&fx, renderer), [context_of(early, 7, (0, 0), 2.0)]);
    // Context 0 is none.
    let fx = set_context(&mut server, client, 1000, early, 0);
    assert_eq!(
        told(&fx, renderer),
        [ServerMessage::WindowGone { wid: early }]
    );

    // A window that goes is told, if it had a context.
    let fx = release(&mut server, client, 1000, early);
    assert!(told(&fx, renderer).is_empty());
    let fx = server.disconnect(other_client);
    assert_eq!(
        told(&fx, renderer),
        [ServerMessage::WindowGone { wid: other }]
    );
}

#[test]
fn a_new_size_or_resolution_is_told_after_the_buffers_are_dropped() {
    let mut server = retina_server();
    let (client, wid) = shaped_client(&mut server, 1000, 50, 40);
    let _ = set_context(&mut server, client, 1000, wid, 7);
    let (renderer, _) = attach(&mut server);
    let fx = present_frame(&mut server, renderer, wid, PixelSize::new(100, 80), &[1]);
    assert!(taken(&fx, renderer));

    let fx = shape(&mut server, client, 1000, wid, (60, 40));
    let [ServerMessage::BuffersDropped { wid: of, .. }, message] = &told(&fx, renderer)[..] else {
        panic!("{:?}", told(&fx, renderer));
    };
    assert_eq!(*of, wid);
    assert_eq!(*message, context_of(wid, 7, (120, 80), 2.0));
    // The same size again is nothing new.
    let fx = shape(&mut server, client, 1000, wid, (60, 40));
    assert!(told(&fx, renderer).is_empty());

    let request = SetWindowResolution {
        wid,
        resolution: PixelScale::new(3.0),
    };
    let request = request.encode();
    let fx = send(&mut server, client, 1000, 0, PortKind::Connection, &request);
    assert_eq!(told(&fx, renderer), [context_of(wid, 7, (180, 120), 3.0)]);
}

#[test]
fn it_presents_the_windows_of_every_process_that_have_a_context_and_no_others() {
    let mut server = retina_server();
    let (client, with) = shaped_client(&mut server, 1000, 50, 40);
    let (_, without) = shaped_client(&mut server, 1001, 50, 40);
    let _ = set_context(&mut server, client, 1000, with, 7);
    let (renderer, _) = attach(&mut server);
    let size = PixelSize::new(100, 80);
    let fx = present_frame(&mut server, renderer, with, size, &[1]);
    assert!(taken(&fx, renderer));
    let key = (Pid(1000), with);
    assert_eq!(server.window(key).unwrap().backing_size(), size);
    for wid in [without, WindowId(9999)] {
        let fx = present_frame(&mut server, renderer, wid, size, &[1]);
        assert_eq!(told(&fx, renderer), [ServerMessage::WindowGone { wid }]);
    }
    assert_eq!(server.backings().buffers().len(), 2);
    // The presenter of one app still draws the windows of that app only, whether they have a context or not.
    let library = presenter(&mut server, 1001);
    let fx = present_frame(&mut server, library, with, size, &[1]);
    assert_eq!(
        told(&fx, library),
        [ServerMessage::WindowGone { wid: with }]
    );
    let fx = present_frame(&mut server, library, without, size, &[1]);
    assert!(taken(&fx, library));

    // A window whose context goes keeps its frame, and is no longer the render server's.
    let fx = set_context(&mut server, client, 1000, with, 0);
    assert!(matches!(
        told(&fx, renderer)[..],
        [ServerMessage::BuffersDropped { .. }, ServerMessage::WindowGone { wid }] if wid == with
    ));
    assert!(server.backings().pixels(key).is_some());
    let fx = present_frame(&mut server, renderer, with, size, &[1]);
    assert_eq!(
        told(&fx, renderer),
        [ServerMessage::WindowGone { wid: with }]
    );
}

#[test]
fn a_window_has_the_buffers_of_the_presenter_that_asked_last() {
    let mut server = retina_server();
    let (client, wid) = shaped_client(&mut server, 1000, 50, 40);
    let _ = set_context(&mut server, client, 1000, wid, 7);
    let (renderer, _) = attach(&mut server);
    let library = presenter(&mut server, 1000);
    let size = PixelSize::new(100, 80);
    let _ = present_frame(&mut server, library, wid, size, &[1]);
    let request = ClientMessage::RequestBuffers { wid, size };
    let fx = server.handle(renderer, request);
    assert!(matches!(
        told(&fx, library)[..],
        [ServerMessage::BuffersDropped { .. }]
    ));
    assert_eq!(server.backings().buffers().len(), 2);
    // The app's presenter leaves without them.
    let _ = server.disconnect(library);
    assert_eq!(server.backings().buffers().len(), 2);
}

#[test]
fn its_windows_keep_their_last_frames_when_it_leaves() {
    let mut server = retina_server();
    let (client, wid) = shaped_client(&mut server, 1000, 50, 40);
    let _ = set_context(&mut server, client, 1000, wid, 7);
    let (_, plain) = shaped_client(&mut server, 1001, 50, 40);
    let library = presenter(&mut server, 1001);
    let size = PixelSize::new(100, 80);
    let _ = present_frame(&mut server, library, plain, size, &[1]);
    let (renderer, _) = attach(&mut server);
    let _ = present_frame(&mut server, renderer, wid, size, &[1]);
    assert_eq!(server.backings().buffers().len(), 4);
    let _ = server.disconnect(renderer);
    assert_eq!(server.backings().buffers().len(), 2);
    for key in [(Pid(1000), wid), (Pid(1001), plain)] {
        assert!(server.backings().pixels(key).is_some());
    }
    // The next one starts with new buffers.
    let (next, fx) = attach(&mut server);
    assert_eq!(told(&fx, next)[1..], [context_of(wid, 7, (100, 80), 2.0)]);
    let fx = present_frame(&mut server, next, wid, size, &[1]);
    assert!(taken(&fx, next));
}
