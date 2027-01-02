//! Calculator's recorded window setup, replayed against the server, and what single requests do to a window.
//!
//! The fixture is `fixtures/calculator-windows.txt`: Calculator's window requests from the Big Sur recording
//! `goal27-mig-paired-3` in the relay's forwarded form (`harness/macos-probe/mig-fixture.py`), each with the reply
//! WindowServer built; recorded bytes only, with the requests the recording cut short listed in its header. Only the ids of
//! windows, structural regions and the connection are rewritten, from Big Sur's to the ones this server allocates.

use euclid::{Length, Rect};
use rustc_hash::FxHashMap;
use sugarplum_ipc::relay::ToRelay;
use sugarplum_models::{
    BackingType, ColorSpaceId, DesktopPoint, DisplayChangedSeed, EventMask, HostTime, MessageId,
    OrderPlace, Pid, PixelScale, PortKind, WindowId, WindowTags,
};
use sugarplum_skylight_protocol::body::Text;
use sugarplum_skylight_protocol::message::Message;
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::window::{
    DeleteWindowProperty, DeleteWindowRegion, PropertyValue, SetWindowProperty,
    SetWindowRegionInline,
};
use sugarplum_windowserver_base::{ToClient, WindowServer};

use crate::replay::{KnownDifference, Replies};
use crate::support::{
    SharedMemory, ask, client_window, client_with_window, connect, flush, not_utf_8, order,
    recorded, region_of_bands, release, render_server, reply, retcode, send, server, set_context,
    shaped_client, status, window_region, word, words_reply,
};

/// Where a routine's body keeps the window id: after the NDR record, except for `SetWindowListTags` (the number of
/// windows first) and `OrderFrontConditionally` (a process serial number first); `None` for the routines that name no
/// window.
const fn window_word(id: MessageId) -> Option<usize> {
    match id.0 {
        29247 | 29593 => Some(12),
        29369 => Some(16),
        // Connection-level routines.
        29408 | 29236 | 29238 | 29409 | 29672 | 29341 | 29343 | 29339 | 29650 | 29448 | 29329
        | 29328 | 29382 | 29381 | 29317 | 29703 | 30023 | 29645 | 29598 | 29599 | 29595 | 29594
        | 29601 | 29426 | 29253 | 29490 => None,
        _ => Some(8),
    }
}

/// Rewrite the window id of a recorded request, which is the first word after the NDR record of its body.
fn with_window(request: &[u8], from: u32, to: WindowId) -> Vec<u8> {
    let message = Message::parse(request).unwrap();
    let Some(word) = window_word(message.header.id) else {
        return request.to_vec();
    };
    let at = message.body.as_ptr() as usize - request.as_ptr() as usize + word;
    let mut bytes = request.to_vec();
    if u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) == from {
        bytes[at..at + 4].copy_from_slice(&to.0.to_le_bytes());
    }
    bytes
}

/// Where a routine's body keeps the id of a structural region, for those that name one.
const fn region_word(id: MessageId) -> Option<usize> {
    match id.0 {
        29593 => Some(36),
        29594 | 29595 | 29598 | 29599 | 29601 => Some(8),
        _ => None,
    }
}

/// Rewrite the structural region of a request, if it names one, from the range that starts at `theirs` to the one at `ours`.
fn with_region(mut request: Vec<u8>, [theirs, ours]: [u64; 2]) -> Vec<u8> {
    let message = Message::parse(&request).unwrap();
    let Some(word) = region_word(message.header.id) else {
        return request;
    };
    let at = message.body.as_ptr() as usize - request.as_ptr() as usize + word;
    let id = u64::from_le_bytes(request[at..at + 8].try_into().unwrap());
    let id = id.checked_sub(theirs).unwrap() + ours;
    request[at..at + 8].copy_from_slice(&id.to_le_bytes());
    request
}

#[test]
fn calculators_recorded_window_setup_builds_its_windows() {
    const CREATE_WINDOW: MessageId = MessageId(29463);
    const RESERVE_REGIONS: MessageId = MessageId(29645);
    const KNOWN: &[KnownDifference] = &[KnownDifference {
        id: MessageId(29246),
        at: 14,
        ours: &[0x08],
        recorded: &[0x48],
        what: "GetWindowTags has the tag 0x400000 later on, which no request of the fixture sets",
    }];
    let mut server = server();
    let pid = 4321;
    let client = connect(&mut server, pid, "com.apple.calculator");
    // Big Sur's id of each window, by our id, as CreateWindow's reply gives them in the recording.
    let mut ours: FxHashMap<u32, WindowId> = FxHashMap::default();
    let mut created = Vec::new();
    // The first structural region id of the reserved range, Big Sur's and ours.
    let mut ranges = [0; 2];
    let mut replies = Replies::new(KNOWN);
    for (token, recorded) in recorded(include_str!("../fixtures/calculator-windows.txt"))
        .iter()
        .enumerate()
    {
        let token = token as u32 + 2;
        // The window id the recorded request names (the word after the NDR record of its body).
        let message = Message::parse(&recorded.request).unwrap();
        let named = window_word(recorded.id).map_or(0, |at| {
            u32::from_le_bytes(message.body[at..at + 4].try_into().unwrap())
        });
        if recorded.id == CREATE_WINDOW {
            let theirs = word(&recorded.reply, 8);
            let fx = send(
                &mut server,
                client,
                pid,
                token,
                PortKind::Connection,
                &recorded.request,
            );
            let answer = reply(&fx);
            replies.compare(token as usize, recorded.id, &answer, &recorded.reply);
            let wid = WindowId(word(&answer, 8));
            assert_eq!(word(&answer, 12), client.0);
            // Memory was made for the window's state page.
            assert!(fx.deliveries.iter().any(|d| matches!(
                d.message,
                ToClient::Relay(ToRelay::MemoryCreate {
                    size: 0x28,
                    access: sugarplum_models::MemoryAccess::ReadWrite,
                    ..
                })
            )));
            ours.insert(theirs, wid);
            created.push(wid);
            continue;
        }
        // The recorded id maps to the window made for it; an id the recording never created is a failure, not a retarget.
        let request = if window_word(recorded.id).is_some() {
            let wid = ours.get(&named).copied().unwrap_or_else(|| {
                panic!(
                    "routine {} names recorded window {named:#x}, which no CreateWindow made",
                    recorded.id
                )
            });
            assert_ne!(wid, WindowId::NONE);
            with_window(&recorded.request, named, wid)
        } else {
            recorded.request.clone()
        };
        // The connection id of `Get`/`SetConnectionProperty` is the sender's own, which is Big Sur's number in the recording
        // and ours here.
        let request = if matches!(recorded.id.0, 29381 | 29382) {
            let message = Message::parse(&request).unwrap();
            let at = message.body.as_ptr() as usize - request.as_ptr() as usize + 8;
            let mut bytes = request.clone();
            bytes[at..at + 4].copy_from_slice(&client.0.to_le_bytes());
            bytes
        } else {
            with_region(request, ranges)
        };
        let fx = send(
            &mut server,
            client,
            pid,
            token,
            PortKind::Connection,
            &request,
        );
        let answered = reply(&fx);
        replies.compare(token as usize, recorded.id, &answered, &recorded.reply);
        if recorded.id == RESERVE_REGIONS {
            ranges = [&recorded.reply, &answered]
                .map(|reply| u64::from(word(reply, 12)) | (u64::from(word(reply, 16)) << 32));
        }
    }
    replies.finish();
    assert_eq!(
        created.len(),
        7,
        "Calculator makes seven windows in the recording"
    );
    // The windows are owned and listed, with the last shape set.
    let (list, count) = server.window_list();
    assert_eq!(count as usize, created.len());
    let owners: Vec<_> = list["windows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["connection"].as_u64().unwrap())
        .collect();
    assert!(owners.iter().all(|&owner| owner == u64::from(client.0)));
    let sizes: Vec<_> = list["windows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| {
            (
                w["bounds"]["w"].as_u64().unwrap(),
                w["bounds"]["h"].as_u64().unwrap(),
            )
        })
        .collect();
    // The main window is the 232x321 Calculator, shaped by the recording's ShapeWindow, and OrderFrontConditionally
    // ordered it in at the normal level. A window is on screen only once the renderer has imported its pixels
    // (`presented`), which comes with the backing increment: until then the list shows it as off screen.
    let find = |list: &serde_json::Value| {
        list["windows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["bounds"]["w"] == 232 && w["bounds"]["h"] == 321)
            .cloned()
    };
    let main = find(&list).unwrap_or_else(|| panic!("{sizes:?}"));
    assert_eq!(
        (
            main["ordered_in"].as_bool(),
            main["onscreen"].as_bool(),
            main["level"].as_i64()
        ),
        (Some(true), Some(false), Some(0))
    );
    // The frame is the recorded final `GetWindowShapeBounds`: the last move's point and the last shape's size.
    assert_eq!(
        [("x", 840), ("y", 60), ("w", 232), ("h", 321)]
            .map(|(field, value)| main["bounds"][field].as_i64() == Some(value)),
        [true; 4],
        "{main}"
    );
    assert_eq!(main["owner_pid"], pid);
    // The render server attaches and commits a buffer of the shaped size; the renderer imports it.
    let main_id = WindowId(main["number"].as_u64().unwrap() as u32);
    let _ = set_context(&mut server, client, pid, main_id, 7);
    let presenting = render_server(&mut server);
    flush(&mut server, presenting, main_id, 232, 321);
    assert!(
        server.dirty_windows().any(|win| win.wid() == main_id),
        "the frame is waiting for the renderer"
    );
    server.mark_presented((Pid(pid), main_id));
    let (list, _) = server.window_list();
    let main = find(&list).unwrap();
    assert_eq!(
        (main["ordered_in"].as_bool(), main["onscreen"].as_bool()),
        (Some(true), Some(true))
    );
    assert_eq!(
        list["windows"][0]["number"], main["number"],
        "the ordered-in window is the front one: {list}"
    );
    // Disconnecting takes the windows away.
    let _ = server.disconnect(client);
    assert_eq!(server.window_list().1, 0);
}

#[test]
fn the_windows_of_two_apps_stack_and_list_together() {
    use sugarplum_models::{DisplayChangedSeed, WindowLevel};
    use sugarplum_skylight_protocol::window::{
        MoveWindowOnMatchingDisplayChangedSeed, SetWindowLevel,
    };
    let mut server = server();
    let (first, below) = shaped_client(&mut server, 500, 232, 321);
    let (second, above) = shaped_client(&mut server, 600, 300, 200);
    let moved = MoveWindowOnMatchingDisplayChangedSeed {
        window: below,
        origin: DesktopPoint::new(50, 60),
        seed: DisplayChangedSeed(4),
    };
    assert_eq!(status(&mut server, first, 500, &moved), 0);
    order(&mut server, first, 500, below, OrderPlace::Above);
    order(&mut server, second, 600, above, OrderPlace::Above);
    let listed = |server: &WindowServer<SharedMemory>| {
        let (list, count) = server.window_list();
        let windows = list["windows"].as_array().unwrap().clone();
        assert_eq!(count as usize, windows.len());
        windows
    };
    let owners = |server: &WindowServer<SharedMemory>| -> Vec<_> {
        let pid = |window: &serde_json::Value| window["owner_pid"].as_u64().unwrap();
        listed(server).iter().map(pid).collect()
    };
    for (pid, wid) in [(500, below), (600, above)] {
        server.mark_presented((Pid(pid), wid));
    }
    assert_eq!(owners(&server), [600, 500]);
    let level = SetWindowLevel {
        window: below,
        level: WindowLevel::FLOATING,
    };
    assert_eq!(status(&mut server, first, 500, &level), 0);
    assert_eq!(owners(&server), [500, 600]);
    let front = &listed(&server)[0];
    assert_eq!(
        ["x", "y", "w", "h"].map(|side| front["bounds"][side].as_i64().unwrap()),
        [50, 60, 232, 321]
    );
    assert_eq!(front["level"], 3);
}

#[test]
fn a_connection_holds_a_bounded_number_of_windows() {
    use sugarplum_skylight_protocol::window::{CreateWindow, TerminateWindow};
    use sugarplum_windowserver_base::limits::MAX_WINDOWS_PER_CONNECTION;
    let mut server = server();
    let (client, window) = client_with_window(&mut server, 2400);
    let create = CreateWindow {
        backing: BackingType::BUFFERED,
        shape: window_region(1, 1).cast_unit(),
        flags: 0x94,
        tags: WindowTags::empty(),
        unknown_72: 0,
    };
    for _ in 1..MAX_WINDOWS_PER_CONNECTION {
        assert_eq!(status(&mut server, client, 2400, &create), 0);
    }
    assert_eq!(status(&mut server, client, 2400, &create), 1000);
    // Another connection of the process has windows of its own, and a window that goes makes room.
    let (sibling, _) = client_with_window(&mut server, 2400);
    assert_eq!(status(&mut server, sibling, 2400, &create), 0);
    assert_eq!(
        status(&mut server, client, 2400, &TerminateWindow { window }),
        0
    );
    assert_eq!(status(&mut server, client, 2400, &create), 0);
    assert_eq!(status(&mut server, client, 2400, &create), 1000);
}

#[test]
fn what_is_set_on_a_window_is_what_the_getters_return() {
    use sugarplum_skylight_protocol::window::*;
    let mut server = server();
    let (client, window) = client_with_window(&mut server, 700);
    let mut token = 10;
    let mut call = |server: &mut WindowServer<SharedMemory>, request: Vec<u8>| {
        token += 1;
        reply(&send(
            server,
            client,
            700,
            token,
            PortKind::Connection,
            &request,
        ))
    };
    // Tags: set two bits, clear one.
    let set = SetWindowListTags {
        windows: vec![window],
        tags: WindowTags::from_bits_retain(0x1_0000_0003),
        clear: false,
    };
    assert_eq!(retcode(&call(&mut server, set.encode())), 0);
    let clear = SetWindowListTags {
        windows: vec![window],
        tags: WindowTags::from_bits_retain(0x1),
        clear: true,
    };
    assert_eq!(retcode(&call(&mut server, clear.encode())), 0);
    let tags = call(&mut server, GetWindowTags { window }.encode());
    assert_eq!((word(&tags, 12), word(&tags, 16)), (0x2, 0x1));
    // Level, resolution, alpha, color profile, event mask, one-shot.
    assert_eq!(
        retcode(&call(
            &mut server,
            SetWindowLevel {
                window,
                level: sugarplum_models::WindowLevel::FLOATING
            }
            .encode()
        )),
        0
    );
    assert_eq!(
        word(&call(&mut server, GetWindowLevel { window }.encode()), 12),
        3
    );
    assert_eq!(
        retcode(&call(
            &mut server,
            SetWindowResolution {
                window,
                resolution: PixelScale::new(2.0)
            }
            .encode()
        )),
        0
    );
    assert_eq!(
        f32::from_bits(word(
            &call(&mut server, GetWindowResolution { window }.encode()),
            12
        )),
        2.0
    );
    assert_eq!(
        retcode(&call(
            &mut server,
            SetWindowHasAlpha {
                window,
                has_alpha: false
            }
            .encode()
        )),
        0
    );
    assert_eq!(
        word(
            &call(&mut server, GetWindowHasAlpha { window }.encode()),
            12
        ) & 0xff,
        0
    );
    assert_eq!(
        retcode(&call(
            &mut server,
            SetWindowColorProfile {
                window,
                color_space: ColorSpaceId(0x1234)
            }
            .encode()
        )),
        0
    );
    assert_eq!(
        word(
            &call(&mut server, GetWindowColorProfile { window }.encode()),
            12
        ),
        0x1234
    );
    assert_eq!(
        retcode(&call(
            &mut server,
            SetWindowEventMask {
                window,
                mask: EventMask::from_bits_retain(0xee5c_ffde)
            }
            .encode()
        )),
        0
    );
    assert_eq!(
        retcode(&call(
            &mut server,
            SetWindowIsOneShot {
                window,
                one_shot: true
            }
            .encode()
        )),
        0
    );
    let attributes = server.window((Pid(700), window)).unwrap().attributes();
    assert_eq!(
        (
            attributes.event_mask.bits(),
            attributes.one_shot,
            attributes.color_space
        ),
        (0xee5c_ffde, true, ColorSpaceId(0x1234))
    );
    // A title is a property, which the server acts on: the window is listed with it.
    let title = SetWindowProperty {
        window,
        key: "kCGSWindowTitle".into(),
        value: PropertyValue::String("Calculator".into()),
    };
    assert_eq!(retcode(&call(&mut server, title.encode())), 0);
    assert_eq!(server.window_list().0["windows"][0]["title"], "Calculator");
    assert!(
        server
            .window((Pid(700), window))
            .unwrap()
            .attributes()
            .properties
            .contains_key("kCGSWindowTitle")
    );
    let fade = SetWindowProperty {
        window,
        key: "FadeOnOrderOut".into(),
        value: PropertyValue::Bool(true),
    };
    assert_eq!(retcode(&call(&mut server, fade.encode())), 0);
    let delete = DeleteWindowProperty {
        window,
        key: "kCGSWindowTitle".into(),
    };
    assert_eq!(retcode(&call(&mut server, delete.encode())), 0);
    assert!(
        !server
            .window((Pid(700), window))
            .unwrap()
            .attributes()
            .properties
            .contains_key("kCGSWindowTitle")
    );
    // The size comes from the shape, in window coordinates.
    let shape = ShapeWindow {
        window,
        shape: window_region(232, 321),
        unknown_72: 1,
        unknown_76: 0,
        second_shape: Vec::new(),
    };
    assert_eq!(retcode(&call(&mut server, shape.encode())), 0);
    let bounds = call(&mut server, GetWindowShapeBounds { window }.encode());
    assert_eq!(
        [12, 16, 20, 24].map(|at| word(&bounds, at)),
        [0, 0, 232, 321]
    );
}

#[test]
fn a_connection_cannot_touch_another_connections_window() {
    use sugarplum_skylight_protocol::window::SetWindowLevel;
    let mut server = server();
    let (_, window) = client_with_window(&mut server, 800);
    let other = connect(&mut server, 801, "com.apple.textedit");
    let level = SetWindowLevel {
        window,
        level: sugarplum_models::WindowLevel::FLOATING,
    };
    let answered = reply(&send(
        &mut server,
        other,
        801,
        5,
        PortKind::Connection,
        &RequestMessage::encode(&level),
    ));
    assert_ne!(retcode(&answered), 0);
    assert_eq!(
        i32::from(server.window((Pid(800), window)).unwrap().level()),
        0
    );
}

#[test]
fn a_shape_after_a_move_keeps_the_windows_origin() {
    use sugarplum_skylight_protocol::window::{
        GetWindowShapeBounds, MoveWindowOnMatchingDisplayChangedSeed, ShapeWindow,
    };
    let mut server = server();
    let (client, window) = client_with_window(&mut server, 1100);
    let mut token = 10;
    let mut call = |server: &mut WindowServer<SharedMemory>, request: Vec<u8>| {
        token += 1;
        reply(&send(
            server,
            client,
            1100,
            token,
            PortKind::Connection,
            &request,
        ))
    };
    let shape = |width, height| ShapeWindow {
        window,
        shape: window_region(width, height),
        unknown_72: 5,
        unknown_76: 1,
        second_shape: Vec::new(),
    };
    assert_eq!(retcode(&call(&mut server, shape(326, 215).encode())), 0);
    let moved = MoveWindowOnMatchingDisplayChangedSeed {
        window,
        origin: DesktopPoint::new(840, 60),
        seed: sugarplum_models::DisplayChangedSeed(4),
    };
    assert_eq!(retcode(&call(&mut server, moved.encode())), 0);
    let bounds = call(&mut server, GetWindowShapeBounds { window }.encode());
    assert_eq!(
        [12, 16, 20, 24].map(|at| word(&bounds, at)),
        [840, 60, 326, 215]
    );
    // The later shape changes the size and not the position.
    assert_eq!(retcode(&call(&mut server, shape(232, 321).encode())), 0);
    let bounds = call(&mut server, GetWindowShapeBounds { window }.encode());
    assert_eq!(
        [12, 16, 20, 24].map(|at| word(&bounds, at)),
        [840, 60, 232, 321]
    );
    // A move for a seed that is not current does nothing.
    let stale = MoveWindowOnMatchingDisplayChangedSeed {
        window,
        origin: DesktopPoint::new(1, 2),
        seed: sugarplum_models::DisplayChangedSeed(99),
    };
    assert_eq!(retcode(&call(&mut server, stale.encode())), 0);
    let bounds = call(&mut server, GetWindowShapeBounds { window }.encode());
    assert_eq!(
        [12, 16, 20, 24].map(|at| word(&bounds, at)),
        [840, 60, 232, 321]
    );
    // A shape whose corner does not fit in desktop points at the window's origin is refused and changes nothing.
    let far = MoveWindowOnMatchingDisplayChangedSeed {
        window,
        origin: DesktopPoint::new(i32::MAX - 10, 0),
        seed: sugarplum_models::DisplayChangedSeed(4),
    };
    assert_eq!(retcode(&call(&mut server, far.encode())), 0);
    let refused = call(&mut server, shape(232, 321).encode());
    assert_eq!(retcode(&refused), -304);
    let bounds = call(&mut server, GetWindowShapeBounds { window }.encode());
    assert_eq!(
        [12, 16, 20, 24].map(|at| word(&bounds, at)),
        [(i32::MAX - 10) as u32, 0, 232, 321]
    );
}

#[test]
fn window_zero_and_unknown_windows_are_answered_1000_and_change_nothing() {
    use sugarplum_skylight_protocol::window::{
        GetWindowLevel, GetWindowOwner, SetWindowLevel, SetWindowListTags,
    };
    // Before batch 1 a setter naming window 0 skipped the ownership check (`!getter && window != NONE && !owns_window`) and
    // was applied, a setter naming a window nobody made was refused with MIG_BAD_ARGUMENTS (-304), and a getter on one was
    // answered with a status of 0; each of the assertions below fails on that code.
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 810);
    let unknown = WindowId(wid.0 + 50);
    let mut token = 10;
    let mut ask = |server: &mut WindowServer<SharedMemory>, request: Vec<u8>| {
        token += 1;
        reply(&send(
            server,
            client,
            810,
            token,
            PortKind::Connection,
            &request,
        ))
    };
    for named in [WindowId::NONE, unknown] {
        let set = SetWindowLevel {
            window: named,
            level: sugarplum_models::WindowLevel::FLOATING,
        };
        let answer = ask(&mut server, RequestMessage::encode(&set));
        assert_eq!(
            (answer.len(), retcode(&answer)),
            (36, 1000),
            "SetWindowLevel on {named:?}"
        );
        let get = ask(
            &mut server,
            RequestMessage::encode(&GetWindowLevel { window: named }),
        );
        assert_eq!(
            (get.len(), retcode(&get)),
            (36, 1000),
            "GetWindowLevel on {named:?}"
        );
        let owner = ask(
            &mut server,
            RequestMessage::encode(&GetWindowOwner { window: named }),
        );
        assert_eq!(
            (owner.len(), retcode(&owner)),
            (36, 1000),
            "GetWindowOwner on {named:?}"
        );
        let shape = sugarplum_skylight_protocol::window::ShapeWindow {
            window: named,
            shape: window_region(50, 40),
            unknown_72: 1,
            unknown_76: 0,
            second_shape: Vec::new(),
        };
        let answer = ask(&mut server, RequestMessage::encode(&shape));
        assert_eq!(retcode(&answer), 1000, "ShapeWindow on {named:?}");
        let tags = SetWindowListTags {
            windows: vec![named],
            tags: WindowTags::from_bits_retain(1),
            clear: false,
        };
        let answer = ask(&mut server, RequestMessage::encode(&tags));
        assert_eq!(retcode(&answer), 1000, "SetWindowListTags on {named:?}");
    }
    // Nothing was created or changed: still the one window, at level 0 and without the tag.
    assert_eq!(server.window_list().1, 1);
    let window = server.window((Pid(810), wid)).unwrap();
    assert_eq!(i32::from(window.level()), 0);
    assert!(server.window((Pid(810), WindowId::NONE)).is_none());
    assert!(server.window((Pid(810), unknown)).is_none());
}

#[test]
fn the_alpha_of_a_window_that_does_not_exist_is_answered_no_with_status_0() {
    use sugarplum_skylight_protocol::window::GetWindowHasAlpha;
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 815);
    for (token, named) in [(10, WindowId::NONE), (11, WindowId(wid.0 + 50))] {
        let request = GetWindowHasAlpha { window: named }.encode();
        let answer = ask(&mut server, client, 815, token, &request);
        assert_eq!((answer.len(), retcode(&answer)), (40, 0), "{named:?}");
        assert_eq!(answer[36], 0, "{named:?}");
    }
}

#[test]
fn a_list_of_tags_applies_to_each_owned_window_and_fails_if_it_owns_none() {
    use sugarplum_skylight_protocol::window::{GetWindowTags, SetWindowListTags};
    let mut server = server();
    let (client, first) = client_with_window(&mut server, 820);
    let create = sugarplum_skylight_protocol::window::CreateWindow {
        backing: BackingType::BUFFERED,
        shape: window_region(0, 0).cast_unit(),
        flags: 0,
        tags: WindowTags::empty(),
        unknown_72: 0,
    };
    let created = reply(&send(
        &mut server,
        client,
        820,
        3,
        PortKind::Connection,
        &RequestMessage::encode(&create),
    ));
    let second = WindowId(u32::from_le_bytes(
        Message::parse(&created).unwrap().body[8..12]
            .try_into()
            .unwrap(),
    ));
    let other = connect(&mut server, 821, "com.apple.textedit");
    let list = SetWindowListTags {
        windows: vec![first, second],
        tags: WindowTags::from_bits_retain(0x6),
        clear: false,
    };
    let answer = reply(&send(
        &mut server,
        client,
        820,
        4,
        PortKind::Connection,
        &RequestMessage::encode(&list),
    ));
    assert_eq!(retcode(&answer), 0);
    for window in [first, second] {
        let tags = reply(&send(
            &mut server,
            client,
            820,
            5,
            PortKind::Connection,
            &RequestMessage::encode(&GetWindowTags { window }),
        ));
        assert_eq!(word(&tags, 12) & 0x6, 0x6, "window {window:?}");
    }
    // Another connection owns none of them.
    let answer = reply(&send(
        &mut server,
        other,
        821,
        2,
        PortKind::Connection,
        &RequestMessage::encode(&list),
    ));
    assert_eq!(retcode(&answer), 1000);
}

#[test]
fn an_empty_list_of_tags_succeeds_and_changes_nothing() {
    use sugarplum_skylight_protocol::window::{GetWindowTags, SetWindowListTags};
    let mut server = server();
    let (client, window) = client_with_window(&mut server, 822);
    let mut ask = |request: Vec<u8>| {
        reply(&send(
            &mut server,
            client,
            822,
            3,
            PortKind::Connection,
            &request,
        ))
    };
    let before = ask(RequestMessage::encode(&GetWindowTags { window }));
    let answer = ask(RequestMessage::encode(&SetWindowListTags {
        windows: vec![],
        tags: WindowTags::from_bits_retain(0x6),
        clear: false,
    }));
    assert_eq!((answer.len(), retcode(&answer)), (36, 0));
    assert_eq!(
        ask(RequestMessage::encode(&GetWindowTags { window })),
        before
    );
}

#[test]
fn window_properties_regions_and_titles_are_bounded() {
    use sugarplum_skylight_protocol::window::{
        PropertyValue, SetWindowProperty, SetWindowRegionInline,
    };
    use sugarplum_windowserver_base::limits::{
        MAX_NAMED_REGIONS_PER_WINDOW, MAX_PROPERTIES_PER_WINDOW, MAX_PROPERTY_BYTES,
    };
    let mut server = server();
    let (client, window) = client_with_window(&mut server, 1900);
    let set = |server: &mut WindowServer<SharedMemory>, key: Text, value: PropertyValue| {
        retcode(&ask(
            server,
            client,
            1900,
            40,
            &RequestMessage::encode(&SetWindowProperty { window, key, value }),
        ))
    };
    for index in 0..MAX_PROPERTIES_PER_WINDOW {
        assert_eq!(
            set(
                &mut server,
                format!("key{index}").into(),
                PropertyValue::Bool(true)
            ),
            0
        );
    }
    assert_eq!(
        set(&mut server, "one more".into(), PropertyValue::Bool(true)),
        1000
    );
    assert_eq!(
        set(&mut server, "key0".into(), PropertyValue::Bool(false)),
        0,
        "a key that is there may change"
    );
    assert_eq!(
        set(
            &mut server,
            "key1".into(),
            PropertyValue::Other(vec![0; MAX_PROPERTY_BYTES + 1].into())
        ),
        1000
    );
    let region = |name: Text| SetWindowRegionInline {
        window,
        name,
        region: window_region(5, 5),
    };
    for index in 0..MAX_NAMED_REGIONS_PER_WINDOW {
        let answer = ask(
            &mut server,
            client,
            1900,
            41,
            &RequestMessage::encode(&region(format!("r{index}").into())),
        );
        assert_eq!(retcode(&answer), 0);
    }
    assert_eq!(
        retcode(&ask(
            &mut server,
            client,
            1900,
            42,
            &RequestMessage::encode(&region("more".into()))
        )),
        1000
    );
    // A title is a property like the others: kept whole up to the limit, and refused past it.
    let (client, window) = client_with_window(&mut server, 1901);
    let mut set_title = |title: &str| {
        let title = SetWindowProperty {
            window,
            key: "kCGSWindowTitle".into(),
            value: PropertyValue::String(title.into()),
        };
        let answer = ask(
            &mut server,
            client,
            1901,
            43,
            &RequestMessage::encode(&title),
        );
        let (list, _) = server.window_list();
        let shown = list["windows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["number"].as_u64() == Some(u64::from(window.0)))
            .unwrap()["title"]
            .clone();
        (retcode(&answer), shown)
    };
    let longest = "\u{e9}".repeat(MAX_PROPERTY_BYTES / 2);
    for title in ["Screenshot 2026-12-25 at 10.41.07.png", &longest] {
        assert_eq!(set_title(title), (0, title.into()));
    }
    let too_long = format!("{longest}a");
    assert_eq!(set_title(&too_long), (1000, longest.into()));
}

#[test]
fn ordered_state_and_property_deletion_answer_as_the_recordings_show() {
    use sugarplum_skylight_protocol::window::{
        DeleteWindowProperty, OrderFrontConditionally, PropertyValue, SetWindowProperty,
    };
    let mut server = server();
    let (client, window) = shaped_client(&mut server, 2300, 100, 100);
    let ordered = |server: &mut WindowServer<SharedMemory>| {
        let request = sugarplum_skylight_protocol::window::WindowIsOrderedIn { window };
        ask(server, client, 2300, 80, &RequestMessage::encode(&request))[36]
    };
    // A frame arrives before the app orders the window in: stored, not ordered in.
    let _ = set_context(&mut server, client, 2300, window, 7);
    let presenting = render_server(&mut server);
    flush(&mut server, presenting, window, 100, 100);
    assert_eq!(ordered(&mut server), 0);
    let order = OrderFrontConditionally {
        psn: sugarplum_models::ProcessSerialNumber { high: 0, low: 1 },
        window,
        time: HostTime::default(),
    };
    assert_eq!(
        retcode(&ask(
            &mut server,
            client,
            2300,
            81,
            &RequestMessage::encode(&order)
        )),
        0
    );
    assert_eq!(ordered(&mut server), 1);
    // Deleting a property the server acts on puts the state back: a fade set up and deleted does not fade the order-out.
    let set = |server: &mut WindowServer<SharedMemory>, key: &str, value| {
        let request = SetWindowProperty {
            window,
            key: key.into(),
            value,
        };
        assert_eq!(
            retcode(&ask(
                server,
                client,
                2300,
                83,
                &RequestMessage::encode(&request)
            )),
            0
        );
    };
    set(&mut server, "FadeOnOrderOut", PropertyValue::Bool(true));
    set(&mut server, "FadeDuration", PropertyValue::Real(0.236));
    set(
        &mut server,
        "kCGSWindowTitle",
        PropertyValue::String("Calculator".into()),
    );
    for key in ["FadeOnOrderOut", "FadeDuration", "kCGSWindowTitle"] {
        let delete = DeleteWindowProperty {
            window,
            key: key.into(),
        };
        assert_eq!(
            retcode(&ask(
                &mut server,
                client,
                2300,
                84,
                &RequestMessage::encode(&delete)
            )),
            0
        );
    }
    crate::support::order(&mut server, client, 2300, window, OrderPlace::Out);
    assert!(
        !server.fading(),
        "the fade properties are back to their defaults"
    );
    let (list, _) = server.window_list();
    assert!(
        list["windows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|w| w["title"].as_str() != Some("Calculator"))
    );
}

#[test]
fn shapes_shadow_properties_and_corner_masks_are_bounded() {
    use sugarplum_skylight_protocol::window::{
        SetWindowCornerMask, SetWindowEventShape, SetWindowOpaqueShape, WindowSetShadowProperties,
    };
    use sugarplum_windowserver_base::limits::MAX_BLOB_BYTES;
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 2400);
    let mut token = 100;
    let mut status = |server: &mut WindowServer<SharedMemory>, request: Vec<u8>| {
        token += 1;
        retcode(&ask(server, client, 2400, token, &request))
    };
    let mask = SetWindowCornerMask {
        window: wid,
        mask: Vec::new(),
        width: Length::new(0),
        height: Length::new(0),
        corners: 0,
        stretch: Rect::zero(),
    };
    let big = region_of_bands(5000);
    assert!(big.encode().len() > MAX_BLOB_BYTES);
    let small = region_of_bands(100);
    for (label, over, under) in [
        (
            "opaque shape",
            RequestMessage::encode(&SetWindowOpaqueShape {
                window: wid,
                shape: big.clone(),
            }),
            RequestMessage::encode(&SetWindowOpaqueShape {
                window: wid,
                shape: small.clone(),
            }),
        ),
        (
            "event shape",
            RequestMessage::encode(&SetWindowEventShape {
                window: wid,
                shape: big.clone(),
            }),
            RequestMessage::encode(&SetWindowEventShape {
                window: wid,
                shape: small.clone(),
            }),
        ),
        (
            "shadow properties",
            RequestMessage::encode(&WindowSetShadowProperties {
                window: wid,
                properties: vec![1; MAX_BLOB_BYTES + 1].into(),
            }),
            RequestMessage::encode(&WindowSetShadowProperties {
                window: wid,
                properties: vec![1; MAX_BLOB_BYTES].into(),
            }),
        ),
        (
            "corner mask",
            RequestMessage::encode(&SetWindowCornerMask {
                mask: vec![0; MAX_BLOB_BYTES],
                ..mask.clone()
            }),
            RequestMessage::encode(&SetWindowCornerMask {
                mask: vec![0; MAX_BLOB_BYTES - 44],
                ..mask
            }),
        ),
    ] {
        assert_eq!(status(&mut server, over), 1000, "{label} over the limit");
        assert_eq!(status(&mut server, under), 0, "{label} under the limit");
    }
    // What was refused was not stored.
    let window = server.window((Pid(2400), wid)).unwrap();
    assert!(window.attributes().opaque_shape.encode().len() <= MAX_BLOB_BYTES);
}

#[test]
fn a_new_windows_alpha_follows_the_creation_flags_the_recordings_show() {
    use sugarplum_skylight_protocol::window::{CreateWindow, GetWindowHasAlpha};
    // 0x94: alpha in 40 of 40 recorded windows; 0x20d: none in 8 of 8; 0 (and anything else): none, the default.
    let mut server = server();
    let client = connect(&mut server, 2600, "com.apple.calculator");
    let mut token = 1;
    for (flags, has_alpha) in [(0x94, 1), (0x20d, 0), (0, 0), (0x1234, 0)] {
        token += 1;
        let create = CreateWindow {
            backing: BackingType::BUFFERED,
            shape: window_region(0, 0).cast_unit(),
            flags,
            tags: WindowTags::empty(),
            unknown_72: 0,
        };
        let created = ask(
            &mut server,
            client,
            2600,
            token,
            &RequestMessage::encode(&create),
        );
        let window = WindowId(u32::from_le_bytes(
            Message::parse(&created).unwrap().body[8..12]
                .try_into()
                .unwrap(),
        ));
        token += 1;
        let answer = ask(
            &mut server,
            client,
            2600,
            token,
            &RequestMessage::encode(&GetWindowHasAlpha { window }),
        );
        assert_eq!(answer[36], has_alpha, "flags {flags:#x}");
    }
}

#[test]
fn an_ordering_group_is_answered_as_recorded() {
    use sugarplum_models::GroupOrdering;
    use sugarplum_skylight_protocol::window::{
        AddWindowToWindowOrderingGroup, GetWindowOrderingGroup, RemoveWindowFromWindowOrderingGroup,
    };
    let mut server = server();
    // The recorded parent 3f with 47 and 48, and then 49 with 4b on it.
    let (client, parent) = client_with_window(&mut server, 1200);
    let mut window = || client_window(&mut server, client, 1200);
    let [first, second, sheet, menu] = [window(), window(), window(), window()];
    let attach = |wid, parent| AddWindowToWindowOrderingGroup {
        window: wid,
        place: GroupOrdering::Above,
        parent,
    };
    let detach = |wid| RemoveWindowFromWindowOrderingGroup { window: wid };
    let group = |server: &mut WindowServer<SharedMemory>, client, pid, wid| -> Vec<WindowId> {
        let request = GetWindowOrderingGroup { window: wid }.encode();
        let answer = ask(server, client, pid, 5, &request);
        let message = Message::parse(&answer).unwrap();
        let words = message.region(0).unwrap().as_chunks().0.iter();
        words.map(|&id| WindowId(u32::from_le_bytes(id))).collect()
    };
    assert_eq!(group(&mut server, client, 1200, parent), []);
    for wid in [first, second] {
        assert_eq!(status(&mut server, client, 1200, &attach(wid, parent)), 0);
    }
    for wid in [parent, first, second] {
        assert_eq!(
            group(&mut server, client, 1200, wid),
            [second, first, parent]
        );
    }
    for wid in [first, second] {
        assert_eq!(status(&mut server, client, 1200, &detach(wid)), 0);
    }
    assert_eq!(group(&mut server, client, 1200, parent), []);
    for (wid, parent) in [(sheet, parent), (menu, sheet)] {
        assert_eq!(status(&mut server, client, 1200, &attach(wid, parent)), 0);
    }
    assert_eq!(
        group(&mut server, client, 1200, menu),
        [menu, sheet, parent]
    );

    // Any client may ask, but only the owner changes a group, and only with windows of its own.
    let (other, foreign) = client_with_window(&mut server, 1300);
    assert_eq!(group(&mut server, other, 1300, menu), [menu, sheet, parent]);
    assert_ne!(status(&mut server, other, 1300, &detach(menu)), 0);
    assert_ne!(status(&mut server, other, 1300, &attach(menu, foreign)), 0);
    let _ = status(&mut server, client, 1200, &attach(menu, foreign));
    assert_eq!(
        group(&mut server, client, 1200, menu),
        [menu, sheet, parent]
    );
    assert_eq!(group(&mut server, client, 1200, foreign), []);
    let unknown = GetWindowOrderingGroup {
        window: WindowId(999),
    };
    assert_eq!(status(&mut server, client, 1200, &unknown), 1000);
}

#[test]
fn a_movement_group_is_answered_as_recorded_and_changed_only_by_its_owner() {
    use sugarplum_skylight_protocol::window::{
        AddWindowToWindowMovementGroup, ClearWindowMovementGroup, GetWindowMovementGroup,
        GetWindowTags, RemoveWindowFromWindowMovementGroup,
    };
    const PID: u32 = 1200;
    let mut server = server();
    // The recorded parent 3f with 47, 48 and 49, and 4b on 49.
    let (client, parent) = client_with_window(&mut server, PID);
    let mut window = || client_window(&mut server, client, PID);
    let [first, second, sheet, menu] = [window(), window(), window(), window()];
    let (other, foreign) = client_with_window(&mut server, 1300);
    let add = |parent, wid| AddWindowToWindowMovementGroup {
        parent,
        window: wid,
    };
    let remove = |parent, wid| RemoveWindowFromWindowMovementGroup {
        parent,
        window: wid,
    };
    let group = |server: &mut WindowServer<SharedMemory>, wid| -> Vec<WindowId> {
        // Any client may ask.
        let request = GetWindowMovementGroup { window: wid }.encode();
        let answer = ask(server, other, 1300, 5, &request);
        let message = Message::parse(&answer).unwrap();
        assert_eq!(message.header.size, 56);
        let words = message.region(0).unwrap().as_chunks().0.iter();
        words.map(|&id| WindowId(u32::from_le_bytes(id))).collect()
    };
    let tags = |server: &mut WindowServer<SharedMemory>, wid| {
        let request = GetWindowTags { window: wid }.encode();
        word(&ask(server, client, PID, 6, &request), 12)
    };
    assert_eq!(group(&mut server, parent), []);
    for (wid, member) in [
        (parent, first),
        (parent, second),
        (parent, sheet),
        (sheet, menu),
    ] {
        assert_eq!(status(&mut server, client, PID, &add(wid, member)), 0);
    }
    // Only its own, in the order they were added.
    assert_eq!(group(&mut server, parent), [first, second, sheet]);
    assert_eq!(group(&mut server, sheet), [menu]);
    assert_eq!(
        (tags(&mut server, menu), tags(&mut server, parent)),
        (0x80, 0)
    );

    // The status says nothing of a window that does not exist or is another connection's: nothing happens.
    let unknown = WindowId(999);
    for (from, pid, wid, member) in [
        (client, PID, parent, foreign),
        (client, PID, foreign, parent),
        (client, PID, parent, unknown),
        (client, PID, unknown, parent),
        (other, 1300, foreign, first),
    ] {
        assert_eq!(status(&mut server, from, pid, &add(wid, member)), 0);
    }
    assert_eq!(status(&mut server, other, 1300, &remove(sheet, menu)), 0);
    let clear = ClearWindowMovementGroup { window: parent };
    assert_eq!(status(&mut server, other, 1300, &clear), 0);
    assert_eq!(group(&mut server, foreign), []);
    assert_eq!(group(&mut server, parent), [first, second, sheet]);

    // A member is removed from its own parent only.
    assert_eq!(status(&mut server, client, PID, &remove(parent, menu)), 0);
    assert_eq!(group(&mut server, sheet), [menu]);
    assert_eq!(status(&mut server, client, PID, &remove(parent, first)), 0);
    assert_eq!(group(&mut server, parent), [second, sheet]);
    // A window that goes leaves its members to its parent.
    let _ = release(&mut server, client, PID, sheet);
    assert_eq!(group(&mut server, parent), [second, menu]);
    assert_eq!(status(&mut server, client, PID, &clear), 0);
    assert_eq!(group(&mut server, parent), []);
    assert_eq!(tags(&mut server, menu), 0);
    let gone = GetWindowMovementGroup { window: sheet };
    assert_eq!(status(&mut server, client, PID, &gone), 1001);
}

#[test]
fn a_window_is_moved_relative_to_another_if_the_sender_may_change_it() {
    use sugarplum_skylight_protocol::fields::WideBool;
    use sugarplum_skylight_protocol::window::{
        GetWindowMovementGroup, MoveWindowOnMatchingDisplayChangedSeed,
        SetWindowOriginRelativeToWindow,
    };
    const PID: u32 = 1200;
    let mut server = server();
    let (client, document) = client_with_window(&mut server, PID);
    let sheet = client_window(&mut server, client, PID);
    let menu = client_window(&mut server, client, PID);
    let (other, foreign) = client_with_window(&mut server, 1300);
    let place = |server: &mut WindowServer<SharedMemory>, from, pid, wid, x, y| {
        let request = MoveWindowOnMatchingDisplayChangedSeed {
            window: wid,
            origin: DesktopPoint::new(x, y),
            seed: DisplayChangedSeed(4),
        };
        assert_eq!(status(server, from, pid, &request), 0);
    };
    place(&mut server, client, PID, document, 118, 54);
    place(&mut server, other, 1300, foreign, -20, 300);
    place(&mut server, client, PID, menu, 7, 8);
    let origin = |server: &WindowServer<SharedMemory>, wid| {
        let origin = server.find_window(wid).unwrap().rect().origin;
        (origin.x, origin.y)
    };
    assert_eq!(origin(&server, document), (118, 54));
    let relative = |reference, wid, x, y| SetWindowOriginRelativeToWindow {
        reference,
        window: wid,
        offset: euclid::point2(x, y),
        attach: WideBool(false),
    };
    let unknown = WindowId(999);
    for (request, code, expected) in [
        (relative(document, sheet, 110.0, 56.0), 0, (228, 110)),
        // Another process's window may be named.
        (relative(foreign, sheet, 10.0, 1.0), 0, (-10, 301)),
        // Without the other window it is a place on the desktop.
        (relative(unknown, sheet, 3.0, 4.0), 0, (3, 4)),
        (relative(WindowId::NONE, sheet, -5.0, 6.0), 0, (-5, 6)),
        // Relative to itself.
        (relative(sheet, sheet, 1.0, 1.0), 0, (-4, 7)),
        (relative(document, sheet, 0.4, -0.6), 0, (118, 53)),
        // Places that are no points of the desktop.
        (relative(document, sheet, f32::NAN, 1.0), 1001, (118, 53)),
        (
            relative(document, sheet, 1.0, f32::INFINITY),
            1001,
            (118, 53),
        ),
        (relative(document, sheet, -1e30, 1.0), 1001, (118, 53)),
        // Windows that the sender may not move.
        (relative(document, unknown, 1.0, 1.0), 1000, (118, 53)),
        (relative(document, foreign, 1.0, 1.0), -304, (118, 53)),
    ] {
        let answer = status(&mut server, client, PID, &request);
        assert_eq!(answer, code, "{request:?}");
        assert_eq!(origin(&server, sheet), expected, "{request:?}");
    }
    assert_eq!(origin(&server, foreign), (-20, 300));

    // The flag also attaches the window, if the sender may change both. The windows attached to it stay where they are.
    // Anything but 0 is true, also a word whose low byte is 0.
    let attached = |server: &mut WindowServer<SharedMemory>,
                    request: SetWindowOriginRelativeToWindow,
                    flag: u32| {
        let mut payload = request.encode();
        payload[48..].copy_from_slice(&flag.to_le_bytes());
        retcode(&ask(server, client, PID, 5, &payload))
    };
    let group = |server: &mut WindowServer<SharedMemory>, wid| {
        let answer = ask(
            server,
            client,
            PID,
            5,
            &GetWindowMovementGroup { window: wid }.encode(),
        );
        let message = Message::parse(&answer).unwrap();
        message.region(0).unwrap_or(&[]).to_vec()
    };
    assert!(group(&mut server, document).is_empty());
    for (request, flag) in [
        (relative(sheet, menu, 1.0, 1.0), 1),
        (relative(document, sheet, 10.0, 20.0), 0x100),
    ] {
        assert_eq!(attached(&mut server, request, flag), 0);
    }
    assert_eq!(group(&mut server, document), sheet.0.to_le_bytes());
    assert_eq!(group(&mut server, sheet), menu.0.to_le_bytes());
    assert_eq!(origin(&server, sheet), (128, 74));
    assert_eq!(origin(&server, menu), (119, 54));
    let request = relative(foreign, menu, 0.0, 0.0);
    assert_eq!(attached(&mut server, request, 1), 0);
    assert_eq!(origin(&server, menu), (-20, 300));
    assert!(group(&mut server, foreign).is_empty());

    // It is a one-way request, and nobody is told of the move.
    let request = relative(document, sheet, 0.0, 0.0).encode();
    let fx = send(&mut server, client, PID, 0, PortKind::Connection, &request);
    assert!(fx.redraw && fx.deliveries.is_empty(), "{fx:?}");
}

#[test]
fn nothing_is_left_of_a_window_that_was_released_or_whose_connection_closed() {
    use sugarplum_skylight_protocol::window::SetWindowIsOneShot;
    const PID: u32 = 2500;
    let mut server = server();
    let (client, window) = client_with_window(&mut server, PID);
    let other = connect(&mut server, PID, "com.apple.calculator");
    let key = |window| (Pid(PID), window);
    let fresh = server.window(key(window)).unwrap().attributes().clone();
    let change = |server: &mut WindowServer<SharedMemory>, client, window| {
        let one_shot = SetWindowIsOneShot {
            window,
            one_shot: true,
        };
        assert_eq!(status(server, client, PID, &one_shot), 0);
        assert!(server.window(key(window)).unwrap().attributes().one_shot);
    };

    change(&mut server, client, window);
    let _ = release(&mut server, client, PID, window);
    assert!(server.window(key(window)).is_none());

    let second = client_window(&mut server, client, PID);
    assert_eq!(server.window(key(second)).unwrap().attributes(), &fresh);
    change(&mut server, client, second);
    let _ = server.disconnect(client);
    assert!(server.window(key(second)).is_none());

    // The process is still there, on its other connection.
    let third = client_window(&mut server, other, PID);
    assert_eq!(server.window(key(third)).unwrap().attributes(), &fresh);
}

#[test]
fn what_a_window_is_asked_is_answered_with_these_whole_messages() {
    use sugarplum_models::{ConnectionId, WindowLevel};
    use sugarplum_skylight_protocol::window::{
        CopyManagedDisplayForWindow, GetWindowColorProfile, GetWindowLevel, GetWindowOwner,
        GetWindowRightHolder, GetWindowTags, SetWindowColorProfile, SetWindowLevel,
        SetWindowListTags, WindowRight,
    };
    fn whole<R: RequestMessage>(
        server: &mut WindowServer<SharedMemory>,
        client: ConnectionId,
        request: &R,
        words: &[u32],
    ) {
        let reply = ask(server, client, 1900, 5, &request.encode());
        assert_eq!(reply, words_reply::<R>(words), "{:?}", R::ID);
    }
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 1900);
    whole(&mut server, client, &GetWindowLevel { window: wid }, &[0]);
    // A level with a name, two without, and the least and the greatest number.
    for level in [i32::MIN + 25, 23, -7, i32::MIN, i32::MAX] {
        let set = SetWindowLevel {
            window: wid,
            level: WindowLevel::from(level),
        };
        assert_eq!(status(&mut server, client, 1900, &set), 0);
        let words = [level.cast_unsigned()];
        whole(&mut server, client, &GetWindowLevel { window: wid }, &words);
    }
    whole(&mut server, client, &GetWindowTags { window: wid }, &[0, 0]);
    let set = SetWindowListTags {
        windows: vec![wid],
        tags: WindowTags::from_bits_retain(0x8000_0001_0009_0401),
        clear: false,
    };
    assert_eq!(status(&mut server, client, 1900, &set), 0);
    let words = [0x0009_0401, 0x8000_0001];
    whole(&mut server, client, &GetWindowTags { window: wid }, &words);
    let default = [0xdf7d_28d9];
    whole(
        &mut server,
        client,
        &GetWindowColorProfile { window: wid },
        &default,
    );
    let set = SetWindowColorProfile {
        window: wid,
        color_space: ColorSpaceId(0x7ba0_6ee3),
    };
    assert_eq!(status(&mut server, client, 1900, &set), 0);
    let words = [0x7ba0_6ee3];
    whole(
        &mut server,
        client,
        &GetWindowColorProfile { window: wid },
        &words,
    );
    let right = WindowRight(4);
    let holder = GetWindowRightHolder { window: wid, right };
    whole(&mut server, client, &holder, &[client.0]);
    let owner = [client.0, 0x1_0000, 1];
    whole(&mut server, client, &GetWindowOwner { window: wid }, &owner);
    let display = CopyManagedDisplayForWindow { window: wid };
    whole(&mut server, client, &display, &[u32::MAX; 4]);
    // The menu bar: nobody has it until an app is in front, and WindowServer owns it.
    let wid = WindowId::MENU_BAR;
    whole(&mut server, client, &GetWindowLevel { window: wid }, &[24]);
    let holder = GetWindowRightHolder { window: wid, right };
    whole(&mut server, client, &holder, &[0]);
    let owner = [0, 0x1_0000, 1];
    whole(&mut server, client, &GetWindowOwner { window: wid }, &owner);
}

#[test]
fn a_window_has_no_property_with_a_key_that_is_not_utf_8() {
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 700);
    let set = |wid, key: &str| {
        let value = PropertyValue::Bool(true);
        let key = key.into();
        SetWindowProperty {
            window: wid,
            key,
            value,
        }
        .encode()
    };
    let delete = |wid| {
        let key = "n?me".into();
        DeleteWindowProperty { window: wid, key }.encode()
    };
    let mut ask = |request: &[u8]| retcode(&ask(&mut server, client, 700, 5, request));
    assert_eq!(ask(&set(wid, "name")), 0);
    assert_eq!(ask(&not_utf_8(&set(wid, "n?me"))), 0);
    assert_eq!(ask(&not_utf_8(&delete(wid))), 0);
    // For a window that is not the sender's or does not exist, the status is that of any other key.
    let none = WindowId(wid.0 + 100);
    assert_eq!(ask(&not_utf_8(&set(none, "n?me"))), ask(&set(none, "name")));
    assert_eq!(ask(&not_utf_8(&set(none, "n?me"))), 1000);
    assert_eq!(ask(&not_utf_8(&delete(none))), 1000);
    let window = server.window((Pid(700), wid)).unwrap();
    let keys: Vec<_> = window.attributes().properties.keys().collect();
    assert_eq!(keys, ["name"]);
}

#[test]
fn a_region_can_have_a_name_that_is_not_utf_8() {
    let mut server = server();
    let (client, wid) = client_with_window(&mut server, 700);
    let set = SetWindowRegionInline {
        window: wid,
        name: "n?me".into(),
        region: window_region(5, 5),
    };
    let delete = DeleteWindowRegion {
        window: wid,
        name: "n?me".into(),
    };
    for (request, held) in [(set.encode(), 1), (delete.encode(), 0)] {
        let reply = ask(&mut server, client, 700, 5, &not_utf_8(&request));
        assert_eq!(retcode(&reply), 0);
        let window = server.window((Pid(700), wid)).unwrap();
        assert_eq!(window.attributes().regions.len(), held);
    }
}
