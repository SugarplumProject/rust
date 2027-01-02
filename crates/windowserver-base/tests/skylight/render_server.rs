//! The render server: who may be it, what it is told of the windows that show layer contexts, and which frames it presents.

use euclid::{Rect, point2, size2};
use sugarplum_ipc::Hello;
use sugarplum_ipc::render_server::{FromRenderServer, ToRenderServer};
use sugarplum_models::{
    ConnectionId, ContextArea, DesktopSize, DisplayScale, FrameNumber, LayerContextId, OrderMode,
    Pid, PixelScale, PixelSize, PortKind, Rows, ShownContext, SurfaceId, WindowId, WindowLayers,
    WindowLocal,
};
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::session::SessionUser;
use sugarplum_skylight_protocol::surface::{
    AddSurface, BindSurface, OrderSurface, RemoveAllSurfaces, RemoveSurface, SetSurfaceOpacity,
    SetSurfaceResolution, ShapeSurfaceInline, SurfaceContent as Asked,
};
use sugarplum_skylight_protocol::window::{
    SetWindowLayerContext, SetWindowResolution, ShapeWindow,
};
use sugarplum_windowserver_base::{Backings, Config, Outgoing, Peer, ToClient, WindowServer};

use crate::support::{
    SharedMemory, ask, connect, present_frame, release, send, set_context, shaped_client,
    window_region, word,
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
    let fx = server.handle(socket, Hello::RenderServer);
    (socket, fx)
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
        window: wid,
        shape: window_region(width, height),
        unknown_72: 1,
        unknown_76: 0,
        second_shape: Vec::new(),
    };
    let request = request.encode();
    send(server, client, pid, 0, PortKind::Connection, &request)
}

/// What a client was sent.
fn told(fx: &Outgoing, client: ConnectionId) -> Vec<ToRenderServer> {
    let deliveries = fx.deliveries.iter();
    let to_client = deliveries.filter(|delivery| delivery.to == client);
    to_client
        .map(|delivery| match &delivery.message {
            ToClient::RenderServer(message) => message.clone(),
            other => panic!("{other:?}"),
        })
        .collect()
}

fn context_of(
    wid: WindowId,
    context: u32,
    (width, height): (u32, u32),
    scale: f64,
) -> ToRenderServer {
    layers_of(wid, vec![own(context)], (width, height), scale)
}

const fn layers_of(
    wid: WindowId,
    contexts: Vec<ShownContext>,
    (width, height): (u32, u32),
    scale: f64,
) -> ToRenderServer {
    ToRenderServer::WindowLayers(WindowLayers {
        wid,
        size: PixelSize::new(width, height),
        scale: PixelScale::new(scale),
        contexts,
    })
}

/// A window's own context.
const fn own(context: u32) -> ShownContext {
    ShownContext {
        context: LayerContextId(context),
        area: ContextArea::Window,
    }
}

/// A context in a surface.
const fn in_surface(context: u32, bounds: Rect<i32, WindowLocal>) -> ShownContext {
    ShownContext {
        context: LayerContextId(context),
        area: ContextArea::Surface(bounds),
    }
}

/// A window of a client, whose surfaces the test changes.
#[derive(Clone, Copy)]
struct Surfaced {
    client: ConnectionId,
    pid: u32,
    wid: WindowId,
}

impl Surfaced {
    fn new(server: &mut WindowServer<SharedMemory>, pid: u32, size: (i32, i32)) -> Self {
        let (client, wid) = shaped_client(server, pid, size.0, size.1);
        Self { client, pid, wid }
    }

    fn send(
        self,
        server: &mut WindowServer<SharedMemory>,
        request: &impl RequestMessage,
    ) -> Outgoing {
        let request = request.encode();
        send(
            server,
            self.client,
            self.pid,
            0,
            PortKind::Connection,
            &request,
        )
    }

    /// Send a request and return what the render server is told.
    fn changes(
        self,
        server: &mut WindowServer<SharedMemory>,
        renderer: ConnectionId,
        request: &impl RequestMessage,
    ) -> Vec<ToRenderServer> {
        told(&self.send(server, request), renderer)
    }

    fn add(self, server: &mut WindowServer<SharedMemory>) -> SurfaceId {
        let request = AddSurface { window: self.wid }.encode();
        SurfaceId(word(&ask(server, self.client, self.pid, 5, &request), 12))
    }

    const fn bind(self, surface: SurfaceId, content: Asked) -> BindSurface {
        BindSurface {
            window: self.wid,
            surface,
            content,
            unknown_44: 0,
        }
    }

    const fn order(self, surface: SurfaceId, place: OrderMode) -> OrderSurface {
        OrderSurface {
            window: self.wid,
            surface,
            place,
            against: SurfaceId::NONE,
        }
    }

    const fn shape(self, surface: SurfaceId, bounds: Rect<i32, WindowLocal>) -> ShapeSurfaceInline {
        ShapeSurfaceInline {
            window: self.wid,
            surface,
            bounds,
            shape: None,
        }
    }

    /// Add a surface over all others of the window, with this context and these bounds.
    fn show(
        self,
        server: &mut WindowServer<SharedMemory>,
        context: u32,
        bounds: Rect<i32, WindowLocal>,
    ) -> SurfaceId {
        let surface = self.add(server);
        let _ = self.send(server, &self.shape(surface, bounds));
        let content = Asked::LayerContext(LayerContextId(context));
        let _ = self.send(server, &self.bind(surface, content));
        let _ = self.send(server, &self.order(surface, OrderMode::ABOVE));
        surface
    }
}

const ALL: Rect<i32, WindowLocal> = Rect::new(point2(0, 0), size2(50, 40));
const PART: Rect<i32, WindowLocal> = Rect::new(point2(-10, 5), size2(30, 20));

const fn gone(wid: WindowId) -> ToRenderServer {
    ToRenderServer::WindowGone { wid }
}

/// Whether the last frame in `fx` was taken.
fn taken(fx: &Outgoing, client: ConnectionId) -> bool {
    matches!(
        told(fx, client).last(),
        Some(ToRenderServer::BufferReleased { taken: true, .. })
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
        Peer::Relay(Pid(800)),
    ];
    let refuse_all = |server: &mut WindowServer<SharedMemory>| {
        for peer in impostors {
            let (socket, fx) = claim(server, peer);
            assert_eq!(told(&fx, socket), [ToRenderServer::Refused]);
            assert_eq!(fx.close, Some(socket));
            assert!(!server.is_render_server(socket));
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
    assert!(server.is_render_server(renderer));
}

#[test]
fn a_session_has_one_render_server() {
    let mut server = retina_server();
    let (first, fx) = attach(&mut server);
    assert_eq!(told(&fx, first), [ToRenderServer::Attached]);
    assert!(server.is_render_server(first));
    // Neither it nor another becomes it again.
    let fx = server.handle(first, Hello::RenderServer);
    assert!(told(&fx, first).is_empty());
    assert_eq!(fx.close, Some(first));
    assert!(server.is_render_server(first));
    let (second, fx) = attach(&mut server);
    assert_eq!(told(&fx, second), [ToRenderServer::Refused]);
    assert_eq!(fx.close, Some(second));
    // Nor does an app's connection.
    let app = connect(&mut server, 1000, "com.apple.calculator");
    let fx = server.handle(app, Hello::RenderServer);
    assert!(told(&fx, app).is_empty());
    assert_eq!(fx.close, Some(app));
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
    assert_eq!(messages[0], ToRenderServer::Attached);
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
        [ToRenderServer::WindowGone { wid: early }]
    );

    // A window that goes is told, if it had a context.
    let fx = release(&mut server, client, 1000, early);
    assert!(told(&fx, renderer).is_empty());
    let fx = server.disconnect(other_client);
    assert_eq!(
        told(&fx, renderer),
        [ToRenderServer::WindowGone { wid: other }]
    );
}

#[test]
fn it_is_told_of_every_change_of_a_surface_that_shows_a_context_and_of_no_other() {
    let mut server = retina_server();
    let (renderer, _) = attach(&mut server);
    let window = Surfaced::new(&mut server, 1000, (50, 40));
    let wid = window.wid;
    let context = |context| Asked::LayerContext(LayerContextId(context));
    let shows = |contexts: &[ShownContext]| [layers_of(wid, contexts.to_vec(), (100, 80), 2.0)];
    let surface = window.add(&mut server);
    let server = &mut server;

    // Nothing is shown before the surface has a context and is ordered in.
    let (first, all) = (window.bind(surface, context(1)), window.shape(surface, ALL));
    assert_eq!(window.changes(server, renderer, &first), []);
    assert_eq!(window.changes(server, renderer, &all), []);
    let above = window.order(surface, OrderMode::ABOVE);
    let told = window.changes(server, renderer, &above);
    assert_eq!(told, shows(&[in_surface(1, ALL)]));
    let part = window.shape(surface, PART);
    let told = window.changes(server, renderer, &part);
    assert_eq!(told, shows(&[in_surface(1, PART)]));
    let second = window.bind(surface, context(2));
    let told = window.changes(server, renderer, &second);
    assert_eq!(told, shows(&[in_surface(2, PART)]));

    // The same again is nothing new, and neither is what nothing goes by.
    assert_eq!(window.changes(server, renderer, &above), []);
    assert_eq!(window.changes(server, renderer, &part), []);
    assert_eq!(window.changes(server, renderer, &second), []);
    let opacity = SetSurfaceOpacity {
        window: wid,
        surface,
        opaque: true,
    };
    assert_eq!(window.changes(server, renderer, &opacity), []);
    let resolution = SetSurfaceResolution {
        window: wid,
        surface,
        resolution: PixelScale::new(2.0),
    };
    assert_eq!(window.changes(server, renderer, &resolution), []);

    // The window's own context is below it, whichever came first, and the surface does not need it.
    let own_context = |context| SetWindowLayerContext {
        window: wid,
        context: LayerContextId(context),
    };
    let told = window.changes(server, renderer, &own_context(9));
    assert_eq!(told, shows(&[own(9), in_surface(2, PART)]));
    let told = window.changes(server, renderer, &own_context(0));
    assert_eq!(told, shows(&[in_surface(2, PART)]));

    // Each way to show nothing, and back.
    let out = window.order(surface, OrderMode::OUT);
    assert_eq!(window.changes(server, renderer, &out), [gone(wid)]);
    let told = window.changes(server, renderer, &above);
    assert_eq!(told, shows(&[in_surface(2, PART)]));
    for nothing in [context(0), Asked::Window(wid)] {
        let bind = window.bind(surface, nothing);
        assert_eq!(window.changes(server, renderer, &bind), [gone(wid)]);
        assert_eq!(window.changes(server, renderer, &out), []);
        assert_eq!(window.changes(server, renderer, &above), []);
        let told = window.changes(server, renderer, &second);
        assert_eq!(told, shows(&[in_surface(2, PART)]));
    }
    let remove = RemoveSurface {
        window: wid,
        surface,
    };
    assert_eq!(window.changes(server, renderer, &remove), [gone(wid)]);
}

#[test]
fn the_surfaces_of_a_window_are_told_with_the_lowest_first() {
    let mut server = retina_server();
    let window = Surfaced::new(&mut server, 1000, (50, 40));
    let _ = set_context(&mut server, window.client, 1000, window.wid, 9);
    let first = window.show(&mut server, 1, ALL);
    let second = window.show(&mut server, 2, PART);
    let shows =
        |contexts: &[ShownContext], size| [layers_of(window.wid, contexts.to_vec(), size, 2.0)];
    // A render server that attaches hears of them too.
    let (renderer, fx) = attach(&mut server);
    let (low, high) = (in_surface(1, ALL), in_surface(2, PART));
    let all = shows(&[own(9), low, high], (100, 80));
    assert_eq!(told(&fx, renderer)[1..], all);
    let below = window.order(second, OrderMode::BELOW);
    let told_of = window.changes(&mut server, renderer, &below);
    assert_eq!(told_of, shows(&[own(9), high, low], (100, 80)));
    let remove = RemoveSurface {
        window: window.wid,
        surface: first,
    };
    let told_of = window.changes(&mut server, renderer, &remove);
    assert_eq!(told_of, shows(&[own(9), high], (100, 80)));
    // The bounds stay as they are when the window gets another size.
    let fx = shape(&mut server, window.client, 1000, window.wid, (60, 40));
    assert_eq!(told(&fx, renderer), shows(&[own(9), high], (120, 80)));
    let remove_all = RemoveAllSurfaces { window: window.wid };
    let told_of = window.changes(&mut server, renderer, &remove_all);
    assert_eq!(told_of, shows(&[own(9)], (120, 80)));
}

#[test]
fn it_presents_a_window_that_only_has_a_surface_and_again_after_the_surface_was_away() {
    let mut server = retina_server();
    let (renderer, _) = attach(&mut server);
    let window = Surfaced::new(&mut server, 1000, (50, 40));
    let (wid, key) = (window.wid, (Pid(1000), window.wid));
    let size = PixelSize::new(100, 80);
    let refused = present_frame(&mut server, renderer, wid, size, &[1]);
    assert_eq!(told(&refused, renderer), [gone(wid)]);
    let surface = window.show(&mut server, 1, ALL);
    let fx = present_frame(&mut server, renderer, wid, size, &[1]);
    assert!(taken(&fx, renderer));

    let out = window.order(surface, OrderMode::OUT);
    let told_of = window.changes(&mut server, renderer, &out);
    assert!(matches!(
        told_of[..],
        [
            ToRenderServer::BuffersDropped { .. },
            ToRenderServer::WindowGone { .. }
        ]
    ));
    assert!(server.backings().pixels(key).is_some());
    let above = window.order(surface, OrderMode::ABOVE);
    assert_eq!(window.changes(&mut server, renderer, &above).len(), 1);
    // The server takes the whole frame, whatever the render server says is new in it.
    let request = FromRenderServer::RequestBuffers { wid, size };
    let fx = server.handle(renderer, request);
    let [ToRenderServer::WindowBuffers { buffers, .. }] = told(&fx, renderer)[..] else {
        panic!("{:?}", told(&fx, renderer));
    };
    server.backings().write(buffers[0], 0, &[3; 32_000]);
    let flush = FromRenderServer::Flush {
        wid,
        buffer: buffers[0],
        frame: FrameNumber(1),
        rows: Rows { first: 0, count: 1 },
    };
    let fx = server.handle(renderer, flush);
    assert!(taken(&fx, renderer));
    assert_eq!(server.backings().pixels(key), Some(&[3; 32_000][..]));

    // It goes with its app.
    let fx = server.disconnect(window.client);
    assert_eq!(told(&fx, renderer), [gone(wid)]);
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
    let [ToRenderServer::BuffersDropped { wid: of, .. }, message] = &told(&fx, renderer)[..] else {
        panic!("{:?}", told(&fx, renderer));
    };
    assert_eq!(*of, wid);
    assert_eq!(*message, context_of(wid, 7, (120, 80), 2.0));
    // The same size again is nothing new.
    let fx = shape(&mut server, client, 1000, wid, (60, 40));
    assert!(told(&fx, renderer).is_empty());

    let request = SetWindowResolution {
        window: wid,
        resolution: PixelScale::new(3.0),
    };
    let request = request.encode();
    let fx = send(&mut server, client, 1000, 0, PortKind::Connection, &request);
    assert_eq!(told(&fx, renderer), [context_of(wid, 7, (180, 120), 3.0)]);
}

#[test]
fn it_presents_the_windows_of_every_process_that_show_a_context_and_no_others() {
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
        assert_eq!(told(&fx, renderer), [ToRenderServer::WindowGone { wid }]);
    }
    assert_eq!(server.backings().buffers().len(), 2);

    // A window whose context goes keeps its frame, and is no longer the render server's.
    let fx = set_context(&mut server, client, 1000, with, 0);
    assert!(matches!(
        told(&fx, renderer)[..],
        [ToRenderServer::BuffersDropped { .. }, ToRenderServer::WindowGone { wid }] if wid == with
    ));
    assert!(server.backings().pixels(key).is_some());
    let fx = present_frame(&mut server, renderer, with, size, &[1]);
    assert_eq!(
        told(&fx, renderer),
        [ToRenderServer::WindowGone { wid: with }]
    );
}

#[test]
fn the_session_ends_with_the_render_server_and_with_no_other_connection() {
    let mut server = retina_server();
    let (client, _) = shaped_client(&mut server, 1000, 50, 40);
    // One that never said that it is the render server, and two that were refused.
    let silent = server.connect(Peer::RenderServer(Pid(900))).unwrap();
    let (impostor, _) = claim(&mut server, Peer::Process(Pid(901)));
    let (renderer, _) = attach(&mut server);
    let (second, _) = attach(&mut server);
    for other in [client, silent, impostor, second] {
        assert!(!server.disconnect(other).render_server_gone, "{other}");
    }
    assert!(server.disconnect(renderer).render_server_gone);
}
