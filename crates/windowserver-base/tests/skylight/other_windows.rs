//! What an app asks about the windows of other apps, as Dock does when it minimizes or tiles one.

use std::time::Duration;

use euclid::{Transform2D, size2};
use sugarplum_ipc::relay::ToRelay;
use sugarplum_models::{
    ConnectionId, DesktopPoint, DisplayChangedSeed, HostTime, MemoryAccess, OrderPlace, PortHandle,
    PortKind, TransformPlacement, WindowId,
};
use sugarplum_skylight_protocol::body::Text;
use sugarplum_skylight_protocol::fields::Seconds;
use sugarplum_skylight_protocol::formats::plist::{PropertyList, Value};
use sugarplum_skylight_protocol::message::Message;
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::window::{
    DeleteWindowProperty, GetScreenRectForWindow, GetWindowAlpha, GetWindowProperty,
    GetWindowShmemReference, MoveWindowOnMatchingDisplayChangedSeed, PackagesGetWindowConstraints,
    PackagesSetWindowConstraints, PropertyValue, SetWindowListAlpha, SetWindowProperty,
    SetWindowTransform, SetWindowWarp, WindowIDArrayIsDefaultScreenCapturable,
};
use sugarplum_windowserver_base::{Outgoing, ToClient, WindowServer};

use crate::support::{
    SharedMemory, ask, client_window, connect, not_utf_8, order, reply, retcode, send, server,
    shaped_client, status, word, words_reply,
};

type Server = WindowServer<SharedMemory>;

const TEXTEDIT: u32 = 1220;
const DOCK: u32 = 1225;

/// TextEdit with its window, whose frame is the recorded one.
fn textedit(server: &mut Server) -> (ConnectionId, WindowId) {
    let (client, window) = shaped_client(server, TEXTEDIT, 601, 491);
    let place = MoveWindowOnMatchingDisplayChangedSeed {
        window,
        origin: DesktopPoint::new(118, 54),
        seed: DisplayChangedSeed(4),
    };
    assert_eq!(status(server, client, TEXTEDIT, &place), 0);
    (client, window)
}

/// A window that nobody made.
const NO_WINDOW: WindowId = WindowId(9999);

#[test]
fn a_windows_place_on_the_screen_is_its_frame_through_its_transform() {
    /// Four numbers of a reply, as the bits of its words.
    fn floats(numbers: [f32; 4]) -> [u32; 4] {
        numbers.map(f32::to_bits)
    }

    let mut server = server();
    let (app, window) = textedit(&mut server);
    let dock = connect(&mut server, DOCK, "com.apple.dock");
    let place = |server: &mut Server| {
        let request = GetScreenRectForWindow { window }.encode();
        ask(server, dock, DOCK, 5, &request)
    };
    let expected = |numbers| words_reply::<GetScreenRectForWindow>(&floats(numbers)[..]);
    let frame = expected([118.0, 54.0, 601.0, 491.0]);
    assert_eq!(place(&mut server), frame);
    // What is sent is the inverse: every point of the picture shows the one twice as far from the corner, less 20 and 40.
    let mut transform = SetWindowTransform {
        placement: TransformPlacement(0x800_0000),
        options: 0,
        window,
        transform: Transform2D::new(2.0, 0.0, 0.0, 2.0, -20.0, -40.0),
    };
    assert_eq!(status(&mut server, app, TEXTEDIT, &transform), 0);
    assert_eq!(place(&mut server), expected([128.0, 74.0, 300.5, 245.5]));
    transform.transform = Transform2D::identity();
    assert_eq!(status(&mut server, app, TEXTEDIT, &transform), 0);
    assert_eq!(place(&mut server), frame);
    let missing = GetScreenRectForWindow { window: NO_WINDOW };
    assert_eq!(status(&mut server, dock, DOCK, &missing), 1000);
}

#[test]
fn a_windows_alpha_is_the_one_its_app_set_and_a_missing_window_is_no_error() {
    let mut server = server();
    let (app, window) = textedit(&mut server);
    let dock = connect(&mut server, DOCK, "com.apple.dock");
    let alpha = |server: &mut Server, window| {
        let request = GetWindowAlpha { window }.encode();
        ask(server, dock, DOCK, 5, &request)
    };
    let expected = |alpha: f32| words_reply::<GetWindowAlpha>(&[alpha.to_bits()]);
    assert_eq!(alpha(&mut server, window), expected(1.0));
    let set = SetWindowListAlpha {
        window,
        opacity: 0.25,
        duration: Seconds::from_secs_f32(0.0),
    };
    assert_eq!(status(&mut server, app, TEXTEDIT, &set), 0);
    assert_eq!(alpha(&mut server, window), expected(0.25));
    assert_eq!(alpha(&mut server, NO_WINDOW), expected(0.0));
}

#[test]
fn a_fading_windows_alpha_is_the_one_of_that_moment() {
    const START: Duration = Duration::from_secs(1);
    let mut server = server();
    let (app, window) = textedit(&mut server);
    order(&mut server, app, TEXTEDIT, window, OrderPlace::Above);
    let dock = connect(&mut server, DOCK, "com.apple.dock");
    let fade = SetWindowListAlpha {
        window,
        opacity: 0.5,
        duration: Seconds::from_secs_f32(0.2),
    };
    assert_eq!(status(&mut server, app, TEXTEDIT, &fade), 0);
    // The first tick is when it starts. Halfway in time is halfway in opacity.
    for (millis, expected) in [(0, 1.0), (100, 0.75), (300, 0.5)] {
        let _ = server.tick(HostTime::new(START + Duration::from_millis(millis)));
        let request = GetWindowAlpha { window }.encode();
        let alpha = word(&ask(&mut server, dock, DOCK, 5, &request), 12);
        let alpha = f32::from_bits(alpha);
        assert!((alpha - expected).abs() < 1e-3, "{alpha} at {millis} ms");
    }
}

#[test]
fn another_app_reads_the_properties_of_a_window() {
    fn get(window: WindowId, key: &str) -> Vec<u8> {
        let key = Text::from(key);
        GetWindowProperty { window, key }.encode()
    }
    /// The property list in the reply, and its byte count.
    fn value(reply: &[u8]) -> (Option<Value>, usize) {
        let message = Message::parse(reply).unwrap();
        let bytes = message.region(0).unwrap().to_vec();
        assert_eq!(bytes.len() as u32, word(reply, 8));
        let size = bytes.len();
        (PropertyList::from(bytes).read(), size)
    }
    let mut server = server();
    let (app, window) = textedit(&mut server);
    let dock = connect(&mut server, DOCK, "com.apple.dock");
    let read = |server: &mut Server, key| {
        let request = get(window, key);
        value(&ask(server, dock, DOCK, 5, &request))
    };
    assert_eq!(read(&mut server, "DockProxyPSNLoHack"), (None, 0));

    let set = |server: &mut Server, key: &str, value| {
        let key = key.into();
        let set = SetWindowProperty { value, window, key };
        assert_eq!(status(server, app, TEXTEDIT, &set), 0);
    };
    let title = PropertyValue::String("Untitled".into());
    set(&mut server, "kCGSWindowTitle", title);
    set(&mut server, "FadeDuration", PropertyValue::Real(0.25));
    let data = Value::Data(vec![1, 2, 3]);
    let other = PropertyValue::Other(PropertyList::write(&data));
    set(&mut server, "Other", other);
    let title = Some(Value::String("Untitled".into()));
    assert_eq!(read(&mut server, "kCGSWindowTitle").0, title);
    assert_eq!(read(&mut server, "FadeDuration").0, Some(Value::Real(0.25)));
    assert_eq!(read(&mut server, "Other").0, Some(data));
    let delete = DeleteWindowProperty {
        window,
        key: "kCGSWindowTitle".into(),
    };
    assert_eq!(status(&mut server, app, TEXTEDIT, &delete), 0);
    assert_eq!(read(&mut server, "kCGSWindowTitle"), (None, 0));

    for refused in [get(NO_WINDOW, "Other"), not_utf_8(&get(window, "Oth?r"))] {
        assert_eq!(retcode(&ask(&mut server, dock, DOCK, 5, &refused)), 1000);
    }
}

#[test]
fn constraints_are_read_as_they_were_set_and_are_zeros_where_there_are_none() {
    /// The constraints that a connection reads, as its reply.
    fn constraints(
        server: &mut Server,
        client: ConnectionId,
        pid: u32,
        window: WindowId,
    ) -> Vec<u8> {
        let request = PackagesGetWindowConstraints { window }.encode();
        ask(server, client, pid, 5, &request)
    }
    /// The reply with these six numbers.
    fn constraints_reply(numbers: [f64; 6]) -> Vec<u8> {
        let halves = |number: f64| {
            let bits = number.to_bits();
            [bits as u32, (bits >> 32) as u32]
        };
        words_reply::<PackagesGetWindowConstraints>(numbers.map(halves).as_flattened())
    }

    let mut server = server();
    let (app, window) = textedit(&mut server);
    let stranger = connect(&mut server, DOCK, "com.apple.finder");
    let none = constraints_reply([0.0; 6]);
    assert_eq!(constraints(&mut server, app, TEXTEDIT, window), none);
    let set = PackagesSetWindowConstraints {
        window,
        min: size2(100.0, 70.0),
        max: size2(100_000.0, 100_000.0),
        size: size2(601.0, 491.0),
    };
    assert_eq!(status(&mut server, app, TEXTEDIT, &set), 0);
    let expected = constraints_reply([100.0, 70.0, 100_000.0, 100_000.0, 601.0, 491.0]);
    assert_eq!(constraints(&mut server, app, TEXTEDIT, window), expected);
    assert_eq!(constraints(&mut server, app, TEXTEDIT, NO_WINDOW), none);
    // The sender has no right to it.
    assert_eq!(constraints(&mut server, stranger, DOCK, window), none);
}

#[test]
fn one_page_of_zeros_stands_for_every_window_that_a_client_asks_about() {
    /// The page in the reply, and those that the relay is told to make for it.
    fn page(fx: &Outgoing, to: ConnectionId) -> (PortHandle, Vec<(PortHandle, u32, MemoryAccess)>) {
        let made = fx.deliveries.iter().filter_map(|sent| match sent.message {
            ToClient::Relay(ToRelay::MemoryCreate {
                handle,
                size,
                access,
            }) => {
                assert_eq!(sent.to, to);
                Some((handle, size, access))
            }
            ToClient::Relay(ToRelay::MemoryWrite { .. }) => {
                panic!("something is written to the page")
            }
            _ => None,
        });
        let made = made.collect();
        let answer = reply(fx);
        (Message::parse(&answer).unwrap().port(0).unwrap(), made)
    }
    let mut server = server();
    let (app, first) = textedit(&mut server);
    let second = client_window(&mut server, app, TEXTEDIT);
    let dock = connect(&mut server, DOCK, "com.apple.dock");
    let ask_page = |server: &mut Server, client, pid, window| {
        let request = GetWindowShmemReference { window }.encode();
        send(server, client, pid, 5, PortKind::Connection, &request)
    };
    let missing = ask_page(&mut server, dock, DOCK, NO_WINDOW);
    assert_eq!(retcode(&reply(&missing)), 1000);
    assert_eq!(missing.deliveries.len(), 1, "no page is made for nothing");

    let (handle, made) = page(&ask_page(&mut server, dock, DOCK, first), dock);
    assert_eq!(made, [(handle, 0x28, MemoryAccess::ReadOnly)]);
    for window in [first, second] {
        let again = page(&ask_page(&mut server, dock, DOCK, window), dock);
        assert_eq!(again, (handle, Vec::new()));
    }
    // The handle is one of Dock's socket, so the next Dock gets a page of its own.
    let _ = server.disconnect(dock);
    let dock = connect(&mut server, DOCK, "com.apple.dock");
    let (handle, made) = page(&ask_page(&mut server, dock, DOCK, first), dock);
    assert_eq!(made, [(handle, 0x28, MemoryAccess::ReadOnly)]);
}

#[test]
fn no_window_may_be_captured_by_default() {
    let mut server = server();
    let (_, window) = textedit(&mut server);
    let dock = connect(&mut server, DOCK, "com.apple.dock");
    let request = WindowIDArrayIsDefaultScreenCapturable {
        windows: vec![window],
    };
    let sent = send(
        &mut server,
        dock,
        DOCK,
        5,
        PortKind::Session,
        &request.encode(),
    );
    let expected = words_reply::<WindowIDArrayIsDefaultScreenCapturable>(&[0]);
    assert_eq!(reply(&sent), expected);
}

#[test]
fn a_warp_is_checked_as_on_big_sur() {
    const LIMIT: f32 = 2_147_483_648.0;

    /// A warp with so many points, each of whose numbers is this one.
    fn warp(window: WindowId, [columns, rows]: [u32; 2], number: f32) -> SetWindowWarp {
        SetWindowWarp {
            points: vec![number; 4 * columns as usize * rows as usize],
            window,
            columns,
            rows,
        }
    }

    let mut server = server();
    let (app, window) = textedit(&mut server);
    let mut set = |request: &SetWindowWarp| status(&mut server, app, TEXTEDIT, request);
    // The last three take the warp away.
    for grid in [[2, 5], [2048, 2], [2, 2048], [0, 0], [0, 2048], [1, 7]] {
        for number in [LIMIT.next_down(), -LIMIT.next_down()] {
            assert_eq!(set(&warp(window, grid, number)), 0, "{grid:?}");
        }
    }
    for grid in [[2049, 2], [2, 2049], [2049, 0], [1, 2049]] {
        assert_eq!(set(&warp(window, grid, 0.0)), 1000, "{grid:?}");
    }
    for number in [LIMIT, -LIMIT, f32::INFINITY, f32::NAN] {
        assert_eq!(set(&warp(window, [2, 2], number)), 1000, "{number}");
    }
    // The dimensions say how many numbers there are.
    for count in [0, 15, 17] {
        let mut request = warp(window, [2, 2], 0.0);
        request.points.resize(count, 0.0);
        assert_eq!(set(&request), 1000, "{count} numbers");
    }
    // The grid is checked before the window is looked up, and a missing one is no error.
    assert_eq!(set(&warp(NO_WINDOW, [2, 2], 0.0)), 0);
    assert_eq!(set(&warp(NO_WINDOW, [2049, 2], 0.0)), 1000);
}
