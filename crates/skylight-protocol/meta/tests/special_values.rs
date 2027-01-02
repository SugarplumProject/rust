//! The whole bytes of the messages in which a value means something of its own, such as "none", and the errors for requests
//! that hold what their routine refuses.
//!
//! The bytes are written out here, so they show whether a type sends the same after it changed.

use std::time::Duration;

use euclid::{Length, Transform2D, point2, rect, size2};
use sugarplum_models::{
    BackingType, ConnectionId, DesktopRect, DisplayId, EventFlags, HostTime, HotKeyId,
    LayerContextId, PixelScale, PortHandle, ReturnCode, SpaceId, SurfaceId, VirtualKeycode,
    WindowId, WindowPoint, WindowTags,
};
use sugarplum_skylight_protocol::backing::FlushRegion;
use sugarplum_skylight_protocol::connection::*;
use sugarplum_skylight_protocol::displays::*;
use sugarplum_skylight_protocol::fields::{Seconds, WideBool};
use sugarplum_skylight_protocol::formats::plist::PropertyList;
use sugarplum_skylight_protocol::formats::region::Region;
use sugarplum_skylight_protocol::handshake::*;
use sugarplum_skylight_protocol::menu_bar::*;
use sugarplum_skylight_protocol::message::{Message, MigError, status_reply};
use sugarplum_skylight_protocol::replies::NoReply;
use sugarplum_skylight_protocol::routine::{Reply, ReplyMessage, RequestMessage};
use sugarplum_skylight_protocol::session::*;
use sugarplum_skylight_protocol::spaces::*;
use sugarplum_skylight_protocol::status_bar::*;
use sugarplum_skylight_protocol::surface::*;
use sugarplum_skylight_protocol::transaction::{TransactionCommitAsync, TransactionCommitSync};
use sugarplum_skylight_protocol::window::*;

/// The bits of a message with descriptors.
const COMPLEX: u32 = 0x8000_0000;
/// The bits of an `f32` and the high word of an `f64` that are 1.
const ONE: u32 = 0x3f80_0000;
/// The words of an empty region, and of the one box from 1 2 to 3 4.
const EMPTY_REGION: [u32; 3] = [COMPLEX, 2, 0x7fff_ffff];
const BOX_REGION: [u32; 9] = [COMPLEX, 2, 2, 4, 1, 3, 4, 2, 0x7fff_ffff];

fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

/// A message without descriptors: these words after the NDR record.
fn simple(id: i32, words: &[u32]) -> Vec<u8> {
    let size = 32 + 4 * words.len() as u32;
    let header = [0, size, 0, 0, 0, id.cast_unsigned(), 0, 1];
    bytes(&[&header, words].concat())
}

/// A reply without descriptors: a status of 0 and these words.
fn answer(id: i32, words: &[u32]) -> Vec<u8> {
    simple(id, &[&[0], words].concat())
}

/// A message with this memory out of line, and these words after the NDR record.
fn with_memory(id: i32, memory: &[&[u8]], words: &[u32]) -> Vec<u8> {
    let count = memory.len() as u32;
    let size = 36 + 16 * count + 4 * words.len() as u32;
    let mut message = vec![COMPLEX, size, 0, 0, 0, id.cast_unsigned(), count];
    let mut offset = 0;
    for region in memory {
        message.extend([offset, 0, 0x0100_0101, region.len() as u32]);
        offset += region.len() as u32;
    }
    message.extend([0, 1]);
    message.extend(words);
    [bytes(&message), memory.concat()].concat()
}

/// Check the bytes of a request, and that they are read as it.
#[track_caller]
fn assert_request<R: RequestMessage + PartialEq + std::fmt::Debug>(request: &R, wanted: &[u8]) {
    assert_eq!(request.encode(), wanted);
    let message = Message::parse(wanted).unwrap();
    assert_eq!(R::decode(&message).as_ref(), Ok(request));
}

fn refused<R: RequestMessage>(payload: &[u8]) -> Option<MigError> {
    R::decode(&Message::parse(payload).unwrap()).err()
}

fn box_region<U>() -> Region<U> {
    Region::from_box(euclid::Box2D::new(point2(1, 2), point2(3, 4)))
}

#[test]
fn a_window_that_was_not_found_has_the_least_coordinates() {
    const LEAST: u32 = 0x8000_0000;
    let found = FoundWindow {
        window: WindowId(7),
        owner: ConnectionId(8),
        point: WindowPoint::new(-1, 2),
    };
    for (found, words) in [
        (Some(found), [u32::MAX, 2, 7, 8]),
        (None, [LEAST, LEAST, 0, 0]),
    ] {
        assert_eq!(FindWindowReply::from(found).encode(), answer(29314, &words));
    }
}

#[test]
fn a_menu_bar_that_is_not_there_has_the_null_rectangle() {
    let infinity = 0x7ff0_0000;
    for (bounds, words) in [
        (
            Some(DesktopRect::new(-1, 2, 1, 0)),
            [0, 0xbff0_0000, 0, 0x4000_0000, 0, 0x3ff0_0000, 0, 0],
        ),
        (None, [0, infinity, 0, infinity, 0, 0, 0, 0]),
    ] {
        let reply = GetRevealedMenuBarBoundsReply::from(bounds);
        assert_eq!(reply.encode(), answer(29668, &words));
    }
}

#[test]
fn snapping_rectangles_stop_at_the_requests_limits_and_at_the_replys() {
    let rects = [DesktopRect::new(0, 0, 1, 1), DesktopRect::new(1, 1, 1, 1)];
    let snap = |edges| {
        move |rect| SnappingRect {
            rect,
            edges: SnapEdges::from_bits_retain(edges),
        }
    };
    let request = |max_rectangles, max_displays| GetWindowSnappingRects2 {
        window: WindowId(7),
        max_rectangles,
        max_displays,
    };
    let reply = |request: &GetWindowSnappingRects2, frame| {
        let rects = rects.map(snap(5)).to_vec();
        let displays = vec![DesktopRect::new(0, 0, 1, 1); 3];
        GetWindowSnappingRects2Reply::new(request, rects, displays, frame).encode()
    };
    let unit = [0, 0, 0, 0, 0, 0x3ff0_0000, 0, 0x3ff0_0000];
    let one_of_each = [
        &[1][..],
        &unit,
        &[1, 5, 0, 2, 0, 1],
        &unit,
        &[3, 0],
        &[u32::MAX; 8],
    ]
    .concat();
    assert_eq!(reply(&request(1, 1), None), answer(29364, &one_of_each));
    let no_room = [&[0, 0, 2, 0, 0, 3, 0][..], &unit].concat();
    let frame = Some(DesktopRect::new(0, 0, 1, 1));
    assert_eq!(reply(&request(0, 0), frame), answer(29364, &no_room));

    // No more than 1024 of either, whatever the request says.
    let many = GetWindowSnappingRects2Reply::new(
        &request(u64::MAX, 1 << 32),
        vec![snap(15)(rects[0]); 1025],
        vec![rects[0]; 1026],
        None,
    )
    .encode();
    let words = many[36..].as_chunks().0.iter().copied();
    let words: Vec<_> = words.map(u32::from_le_bytes).collect();
    let edges = 1 + 1024 * 8;
    assert_eq!((words[0], words[edges], words[edges + 1]), (1024, 1024, 15));
    let after = edges + 1 + 1024 * 2;
    assert_eq!(words[after..after + 3], [1025, 0, 1024]);
    let after = after + 3 + 1024 * 8;
    assert_eq!(words[after..after + 2], [1026, 0]);
    assert_eq!(words[after + 2..], [u32::MAX; 8]);
}

#[test]
fn a_hot_keys_representation_says_what_kind_it_is() {
    let key = KeyEquivalent {
        character: 1,
        key_code: VirtualKeycode(2),
        modifiers: EventFlags::from_bits_retain(3),
    };
    let modifiers = HotKeyTrigger::Modifiers {
        up: EventFlags::from_bits_retain(1),
        down: EventFlags::from_bits_retain(2),
    };
    for (trigger, words, kind, button) in [
        (HotKeyTrigger::Key(key), [1, 2, 3], 1, 0),
        (
            HotKeyTrigger::MouseButton([0x10001, 0x10002, 3]),
            [0x10001, 0x10002, 3],
            2,
            1,
        ),
        (modifiers, [1, 2, 0], 3, 0),
    ] {
        let reply = GetSymbolicHotKeyRepresentationReply::new(
            HotKeyId(7),
            HotKeyRepresentation { trigger, flags: 8 },
        );
        let words = [&[7][..], &words, &[0; 6], &[8, kind, button]].concat();
        assert_eq!(reply.encode(), answer(29922, &words), "{trigger:?}");
    }
}

#[test]
fn hot_keys_values_and_states_are_columns() {
    let state = |character, key_code, modifiers, enabled| HotKeyState {
        key: KeyEquivalent {
            character,
            key_code: VirtualKeycode(key_code),
            modifiers: EventFlags::from_bits_retain(modifiers),
        },
        enabled,
    };
    let hot_keys = [state(1, 2, 3, true), state(4, 5, 6, false)];
    let reply = GetSymbolicHotKeyValuesAndStatesReply::from_iter(hot_keys);
    let words = [2, 1, 4, 2, 2, 5, 2, 3, 6, 2, 1, 0];
    assert_eq!(reply.encode(), answer(29915, &words));
    let none = GetSymbolicHotKeyValuesAndStatesReply::from_iter([]);
    assert_eq!(none.encode(), answer(29915, &[0; 4]));
}

#[test]
fn a_hot_key_is_set_and_told_with_the_low_halves_of_its_words() {
    let key = KeyEquivalent {
        character: 0xffff,
        key_code: VirtualKeycode(2),
        modifiers: EventFlags::from_bits_retain(u32::MAX),
    };
    let reply = GetSymbolicHotKeyValueReply::from(key);
    assert_eq!(reply.encode(), answer(29911, &[0xffff, 2, u32::MAX]));
    let set = SetHotKey {
        number: HotKeyNumber(4),
        character: key.character,
        key: key.key_code,
        modifiers: key.modifiers,
        options: HotKeyOptions::empty(),
    };
    let words = [4, 0, 0xffff, 2, u32::MAX, 0];
    assert_request(&set, &simple(SetHotKey::ID.0, &words));
    // The high halves are not read.
    let high = simple(
        SetHotKey::ID.0,
        &[4, 0, 0xaaaa_ffff, 0xaaaa_0002, u32::MAX, 0],
    );
    let message = Message::parse(&high).unwrap();
    assert_eq!(SetHotKey::decode(&message), Ok(set));
}

#[test]
fn a_main_transform_has_no_options_and_a_stored_one_has_its_own() {
    let main = GetWindowTransformReply::main(Transform2D::new(1.0, 0.0, 0.0, 1.0, -1.0, 0.0));
    let words = [0, ONE, 0, 0, ONE, 0xbf80_0000, 0];
    assert_eq!(main.encode(), answer(29334, &words));
    let stored = GetWindowTransformReply::stored(9, Transform2D::new(1.0, 0.0, 0.0, 1.0, 0.0, 1.0));
    let words = [9, ONE, 0, 0, ONE, 0, ONE];
    assert_eq!(stored.encode(), answer(29334, &words));
}

#[test]
fn a_spaces_name_is_cut_where_the_servers_buffer_ends() {
    let encode = |name: String| SpaceCopyNameReply::new(&name).encode();
    let whole = encode("n".repeat(0x3ff));
    let mut wanted = answer(29633, &[0, 0x400]);
    wanted.extend([b'n'; 0x3ff]);
    wanted.push(0);
    wanted[4..8].copy_from_slice(&(44 + 0x400_u32).to_le_bytes());
    assert_eq!(whole, wanted);
    assert_eq!(encode("n".repeat(0x400)), wanted);
    // Not inside a character: 0x3fe bytes are left of these.
    let mut cut = answer(29633, &[0, 0x3ff]);
    cut.extend("é".repeat(0x1ff).bytes());
    cut.extend([0; 2]);
    cut[4..8].copy_from_slice(&(44 + 0x400_u32).to_le_bytes());
    assert_eq!(encode("é".repeat(0x200)), cut);
}

#[test]
fn how_long_an_app_does_not_answer_is_in_seconds() {
    for (unresponsive_for, seconds) in [
        (Duration::ZERO, 0.0),
        (Duration::from_millis(100), 0.1_f32),
        (Duration::from_secs(1 << 30), 1_073_741_824.0),
    ] {
        let reply = EventAppUnresponsiveStatusReply::new(
            unresponsive_for,
            UnresponsiveFlags::from_bits_retain(4),
        );
        assert_eq!(reply.encode(), answer(29507, &[seconds.to_bits(), 4]));
    }
}

#[test]
fn setting_notifications_answers_a_word_or_only_a_status() {
    let reply = SetNotificationsReply {
        bits: ProcessNotificationMask::from_bits_retain(7),
    };
    assert_eq!(reply.encode(), answer(29419, &[7]));
    let refused = status_reply(SetNotifications::ID, ReturnCode(-600));
    assert_eq!(refused, simple(29419, &[(-600_i32).cast_unsigned()]));
}

#[test]
fn a_status_item_without_a_position_has_the_largest_one() {
    for (position, bits) in [(None, 0x7f7f_ffff), (Some(Length::new(1.0)), ONE)] {
        let reply = SystemStatusBarGetWindowPreferredPositionReply { position };
        assert_eq!(reply.encode(), answer(29374, &[bits]));
    }
}

#[test]
fn the_replies_of_a_few_numbers() {
    let shape = GetWindowShapeBoundsReply::from(DesktopRect::new(-1, 2, 3, u32::MAX));
    assert_eq!(shape.encode(), answer(29359, &[u32::MAX, 2, 3, u32::MAX]));
    let resolution = GetWindowResolutionReply {
        resolution: PixelScale::new(1.0),
    };
    assert_eq!(resolution.encode(), answer(29580, &[ONE]));
    let scale = GetCursorScaleReply { scale: 1.0 };
    assert_eq!(scale.encode(), answer(29435, &[ONE]));
    let depth = GetWindowDepthReply { depth: 4 };
    assert_eq!(depth.encode(), answer(29322, &[4]));
    let windows = GetOnScreenWindowCountReply { count: 3 };
    assert_eq!(windows.encode(), answer(29368, &[3]));
    let pending = BlockWindowOrderingReply {
        pending: WideBool(false),
    };
    assert_eq!(pending.encode(), answer(29467, &[0]));
    let enabled = IsSymbolicHotKeyEnabledReply {
        enabled: WideBool(true),
    };
    assert_eq!(enabled.encode(), answer(29913, &[1]));
    let presets = DisplayGetPresetCountReply { count: 5 };
    assert_eq!(presets.encode(), answer(29809, &[5]));
    let timing = DisplayGetRefreshTimingReply {
        last_refresh: HostTime::from_nanos(1 | 2 << 32),
        interval: Duration::from_nanos(3 | 4 << 32),
    };
    assert_eq!(timing.encode(), answer(30123, &[1, 2, 3, 4]));
    let windows = GetWindowListWithTagsReply::from(vec![WindowId(7), WindowId(8)]);
    assert_eq!(windows.encode(), answer(29366, &[2, 7, 8, 2]));
}

#[test]
fn the_count_of_an_array_is_of_bytes_or_of_items() {
    let ids: Vec<u8> = bytes(&[7, 8]);
    let windows = || vec![WindowId(7), WindowId(8)];
    let spaces: Vec<u8> = bytes(&[7, 0, 0, 1]);
    let space_ids = || vec![SpaceId(7), SpaceId(1 << 32)];
    let plist = b"bplist00";
    let list = || PropertyList::from(plist.to_vec());
    // Bytes.
    let moved = GetWindowMovementGroupReply { windows: windows() };
    let ordered = GetWindowOrderingGroupReply { windows: windows() };
    for (reply, id, memory) in [
        (moved.encode(), 29487, &ids[..]),
        (ordered.encode(), 29488, &ids),
        (
            SpaceCopyManagedShapeReply {
                shape: box_region(),
            }
            .encode(),
            29662,
            &bytes(&BOX_REGION),
        ),
        (
            GetDisplaySystemStateReply {
                state: vec![1, 2, 3],
            }
            .encode(),
            32103,
            &[1, 2, 3],
        ),
        (
            GetPortStreamOutoflineReply {
                stream: vec![1, 2, 3],
            }
            .encode(),
            29417,
            &[1, 2, 3],
        ),
        (
            CopyColorSpaceReply {
                plist: list().into(),
            }
            .encode(),
            29954,
            plist,
        ),
        (
            GetConnectionPropertyReply { value: list() }.encode(),
            29482,
            plist,
        ),
        (
            CopyActiveMenuBarDisplayIdentifierReply { display: list() }.encode(),
            29666,
            plist,
        ),
        (
            GetConnectionPropertyReply {
                value: PropertyList::default(),
            }
            .encode(),
            29482,
            &[],
        ),
    ] {
        let wanted = with_memory(id, &[memory], &[memory.len() as u32]);
        assert_eq!(reply, wanted, "{id}");
    }
    // Items.
    let listed = CopyWindowsWithOptionsAndTagsReply { windows: windows() }.encode();
    assert_eq!(listed, with_memory(29626, &[&ids], &[2]));
    let copied = CopySpacesReply {
        spaces: space_ids(),
    }
    .encode();
    assert_eq!(copied, with_memory(29624, &[&spaces], &[2]));
    let copied = CopySpacesForWindowsReply {
        spaces: space_ids(),
    }
    .encode();
    assert_eq!(copied, with_memory(29625, &[&spaces], &[2]));
}

#[test]
fn the_ports_that_our_server_always_sends() {
    let (copy, make) = (0x13_0000, 0x14_0000);
    let port = |id: u32, handle: u32, right: u32, words: &[u32]| {
        let size = 40 + 4 * words.len() as u32;
        bytes(&[&[COMPLEX, size, 0, 0, 0, id, 1, handle, 0, right], words].concat())
    };
    let (session, connection) = (PortHandle::SESSION.0, PortHandle::CONNECTION.0);
    assert_eq!(
        GetSessionPortReply {
            session: PortHandle::SESSION
        }
        .encode(),
        port(29110, session, make, &[])
    );
    assert_eq!(
        GetCoreGraphicsServerVersionReply::default().encode(),
        port(29100, session, make, &[0, 1, 600, 0, 1])
    );
    let new = NewConnectionPortReply {
        connection: PortHandle::CONNECTION,
        id: ConnectionId(7),
    };
    assert_eq!(new.encode(), port(29900, connection, make, &[0, 1, 7]));
    let accelerator = AcceleratorForDisplayNumberReply {
        accelerator: PortHandle::NULL,
        id: AcceleratorId(7),
    };
    assert_eq!(accelerator.encode(), port(32105, 0, copy, &[0, 1, 7]));
    let service = ServiceForDisplayNumberReply {
        service: PortHandle::NULL,
    };
    assert_eq!(service.encode(), port(32104, 0, copy, &[]));
}

#[test]
fn a_flush_of_no_bytes_is_of_the_whole_window() {
    let window = WindowId(7);
    let whole = FlushRegion {
        window,
        region: None,
    };
    assert_request(&whole, &with_memory(29281, &[&[]], &[7, 0]));
    let empty = FlushRegion {
        window,
        region: Some(Region::default()),
    };
    // A region without a box has no bytes either.
    assert_eq!(empty.encode(), whole.encode());
    let boxed = FlushRegion {
        window,
        region: Some(box_region()),
    };
    assert_request(
        &boxed,
        &with_memory(29281, &[&bytes(&BOX_REGION)], &[7, 36]),
    );
    // Bytes that are no region, which are looked at after the sizes. No client gets the status.
    for (payload, error) in [
        (
            with_memory(29281, &[&[1; 12]], &[7, 12]),
            MigError::CgFailure,
        ),
        (
            with_memory(29281, &[&[1; 12]], &[7, 11]),
            MigError::TypeError,
        ),
        (
            with_memory(29281, &[&[1; 12]], &[7, 12, 0]),
            MigError::BadArguments,
        ),
    ] {
        assert_eq!(refused::<FlushRegion>(&payload), Some(error));
    }
}

#[test]
fn a_new_window_is_refused_for_its_backing_and_then_for_its_shape() {
    let request = CreateWindow {
        backing: BackingType(5),
        shape: box_region(),
        flags: 1,
        tags: WindowTags::from_bits_retain(0x3_0000_0002),
        unknown_72: 4,
    };
    let shape = bytes(&BOX_REGION);
    let payload =
        |backing, shape: &[u8], size| with_memory(29463, &[shape], &[backing, size, 1, 2, 3, 4]);
    assert_request(&request, &payload(5, &shape, 36));
    for (backing, shape, size, error) in [
        // The size of the memory, then the backing, then the shape.
        (4, &[1; 12][..], 11, Some(MigError::TypeError)),
        (4, &[1; 12], 12, Some(MigError::CgIllegalArgument)),
        (0, &[], 0, Some(MigError::CgIllegalArgument)),
        (u32::MAX, &shape, 36, Some(MigError::CgIllegalArgument)),
        (2, &[], 0, Some(MigError::CgFailure)),
        (2, &[1; 12], 12, Some(MigError::CgFailure)),
        (2, &bytes(&EMPTY_REGION), 12, None),
        (3, &shape, 36, None),
    ] {
        let payload = payload(backing, shape, size);
        let label = format!("{backing} with {} bytes", shape.len());
        assert_eq!(refused::<CreateWindow>(&payload), error, "{label}");
    }
}

#[test]
fn a_shape_that_is_no_region_is_a_bad_argument_after_the_sizes() {
    let request = ShapeWindow {
        window: WindowId(7),
        shape: box_region(),
        unknown_72: 1,
        unknown_76: 2,
        second_shape: Vec::new(),
    };
    let shape = bytes(&BOX_REGION);
    let payload = |shape: &[u8], second: &[u8], sizes: [u32; 2]| {
        let [first, second_size] = sizes;
        with_memory(29442, &[shape, second], &[7, 1, 2, first, second_size])
    };
    assert_request(&request, &payload(&shape, &[], [36, 0]));
    for (shape, second, sizes, error) in [
        (&[1; 12][..], &[][..], [12, 0], Some(MigError::BadArguments)),
        (&[], &[], [0, 0], None),
        (&shape, &[], [35, 0], Some(MigError::TypeError)),
        (&shape, &[1; 5], [36, 4], Some(MigError::TypeError)),
        // Both sizes are compared before the shape is read.
        (&[1; 12], &[1; 5], [12, 4], Some(MigError::TypeError)),
        // Nothing looks at the second one.
        (&shape, &[1; 5], [36, 5], None),
    ] {
        let payload = payload(shape, second, sizes);
        assert_eq!(refused::<ShapeWindow>(&payload), error, "{sizes:?}");
    }
}

#[test]
fn a_surfaces_shape_of_no_bytes_is_all_of_it() {
    let request = |shape| ShapeSurfaceInline {
        window: WindowId(7),
        surface: SurfaceId(8),
        bounds: rect(-1, 2, 3, -4),
        shape,
    };
    let payload = |bytes: &[u32]| {
        let fields = [7, 8, u32::MAX, 2, 3, (-4_i32).cast_unsigned()];
        let size = 4 * bytes.len() as u32;
        simple(29300, &[&fields[..], &[size], bytes].concat())
    };
    assert_request(&request(None), &payload(&[]));
    assert_request(&request(Some(box_region())), &payload(&BOX_REGION));
    let garbage = payload(&[1, 1, 1]);
    assert_eq!(
        refused::<ShapeSurfaceInline>(&garbage),
        Some(MigError::CgFailure)
    );
    // The size of the message is compared first.
    let mut longer = simple(29300, &[7, 8, 0, 0, 0, 0, 12, 1, 1, 1, 0]);
    let refusal = refused::<ShapeSurfaceInline>(&longer);
    assert_eq!(refusal, Some(MigError::BadArguments));
    // More than 0x4000 bytes are too many, though they are there.
    longer = payload(&[1; 0x1001]);
    let refusal = refused::<ShapeSurfaceInline>(&longer);
    assert_eq!(refusal, Some(MigError::BadArguments));
}

#[test]
fn a_surfaces_content_is_a_kind_before_the_unknown_word_and_an_id_after_it() {
    for (content, kind) in [
        (SurfaceContent::Window(WindowId(9)), 1),
        (SurfaceContent::Display(DisplayId(9)), 2),
        (SurfaceContent::LayerContext(LayerContextId(9)), 4),
        (
            SurfaceContent::Other {
                kind: SurfaceContentKind::REFUSED,
                id: 9,
            },
            3,
        ),
    ] {
        let request = BindSurface {
            window: WindowId(7),
            surface: SurfaceId(8),
            content,
            unknown_44: 5,
        };
        assert_request(&request, &simple(29293, &[7, 8, kind, 5, 9]));
    }
}

#[test]
fn a_cursors_images_are_whole_and_lie_inside_its_pixels() {
    let image = CursorImage {
        width: 2,
        height: 1,
        first: 0,
        count: 2,
    };
    let request = RegisterCursorImages {
        name: "name".into(),
        for_session: true,
        make_current: false,
        size: size2(1.0, 0.0),
        hot_spot: point2(0.0, 1.0),
        frames: 3,
        frame_time: Seconds::from_secs_f32(1.0),
        images: vec![image],
        pixels: vec![5; 8],
    };
    let name = [0, 5, u32::from_le_bytes(*b"name"), 0];
    let payload = |images: &[u32], pixels: &[u8], count| {
        let fields = [1, 0, ONE, 0, 0, ONE, 3, ONE, images.len() as u32];
        let words = [&name[..], &fields, images, &[count]].concat();
        with_memory(29493, &[pixels], &words)
    };
    let one = [2, 1, 0, 2];
    assert_request(&request, &payload(&one, &[5; 8], 2));
    // What is left of the last pixel is kept, and is not counted.
    let odd = RegisterCursorImages {
        pixels: vec![5; 11],
        ..request.clone()
    };
    assert_request(&odd, &payload(&one, &[5; 11], 2));
    // What is left after the last whole image is not read.
    for rest in 1..4 {
        let words = [&one[..], &[9; 3][..rest]].concat();
        let bytes = payload(&words, &[5; 8], 2);
        let message = Message::parse(&bytes).unwrap();
        let decoded = RegisterCursorImages::decode(&message);
        assert_eq!(decoded.as_ref(), Ok(&request), "{rest} words");
    }
    let outside = [2, 1, 1, 2];
    for (payload, error) in [
        (payload(&outside, &[5; 8], 2), MigError::CgIllegalArgument),
        (payload(&outside, &[5; 11], 2), MigError::CgIllegalArgument),
        // The number of pixels, and before it that of the words, come first.
        (payload(&outside, &[5; 8], 3), MigError::TypeError),
        (payload(&[0; 257], &[5; 8], 3), MigError::BadArguments),
    ] {
        assert_eq!(refused::<RegisterCursorImages>(&payload), Some(error));
    }
    let most = payload(&[0; 256], &[5; 8], 2);
    assert_eq!(refused::<RegisterCursorImages>(&most), None);
}

#[test]
fn part_of_a_menu_bar_is_refused_after_the_size_of_the_message() {
    let payload = |size: usize, count, words| {
        let words = [&[count][..], &vec![0; words]].concat();
        with_memory(29490, &[&vec![0; size]], &words)
    };
    for (size, count, words, error) in [
        (116, 1, 14, None),
        (0, 0, 14, None),
        (117, 1, 14, Some(MigError::TypeError)),
        (115, 0, 14, Some(MigError::TypeError)),
        (115, 0, 15, Some(MigError::BadArguments)),
        (115, 0, 13, Some(MigError::BadArguments)),
    ] {
        let payload = payload(size, count, words);
        let label = format!("{size} bytes, {words} words");
        assert_eq!(refused::<SetMenuBars>(&payload), error, "{label}");
    }
}

/// How a request with this id has the list of a transaction in one of two places.
fn has_a_list_in_one_of_two_places<R: RequestMessage>(id: i32, request: fn(Vec<u8>) -> R) {
    let encode = |list: &[u8]| request(list.into()).encode();
    let list = |bytes: [u8; 4]| u32::from_le_bytes(bytes);
    let whole = with_memory(id, &[&[]], &[4, list([1, 2, 3, 4]), 0]);
    assert_eq!(encode(&[1, 2, 3, 4]), whole);
    // The padding is not compared: the client does not clear it, and we do.
    for len in 1..4 {
        let sent = [1, 2, 3][..len].to_vec();
        let mut padded = sent.clone();
        padded.resize(4, 0xaa);
        let padded = list(padded.try_into().unwrap());
        let wanted = with_memory(id, &[&[]], &[len as u32, padded, 0]);
        let mut encoded = encode(&sent);
        encoded[56 + len..60].fill(0xaa);
        assert_eq!(encoded, wanted);
    }
    let longest = vec![7; 0x4000];
    let words = [&[0x4000][..], &[list([7; 4]); 0x1000], &[0]].concat();
    assert_eq!(encode(&longest), with_memory(id, &[&[]], &words));
    let longer = vec![7; 0x4001];
    let wanted = with_memory(id, &[&longer], &[0, 0x4001]);
    assert_eq!(encode(&longer), wanted);
    // None is sent as it is, and refused.
    let none = with_memory(id, &[&[]], &[0, 0]);
    assert_eq!(encode(&[]), none);
    let both = with_memory(id, &[&[7]], &[4, 0, 1]);
    for (payload, error) in [
        (none, MigError::CgIllegalArgument),
        (both, MigError::CgIllegalArgument),
        (with_memory(id, &[&[7]], &[4, 0, 2]), MigError::TypeError),
        (with_memory(id, &[&[]], &[0, 0, 0]), MigError::BadArguments),
    ] {
        let refusal = refused::<R>(&payload);
        assert_eq!(refusal, Some(error));
    }
}

#[test]
fn a_transactions_list_has_one_of_two_places() {
    has_a_list_in_one_of_two_places(29629, |list| TransactionCommitAsync { list });
    has_a_list_in_one_of_two_places(29630, |list| TransactionCommitSync { list });
}

#[test]
fn a_corner_mask_keeps_every_bit() {
    let odd: Vec<u32> = [
        3,
        u32::MAX,
        15,
        0xdead_beef,
        0x7ff0_0000,
        1,
        0xfff8_0000,
        0,
        0x8000_0000,
        1,
        0,
    ]
    .into();
    let payload = with_memory(29227, &[&[1, 2, 3]], &[&[7, 3][..], &odd].concat());
    let message = Message::parse(&payload).unwrap();
    let request = SetWindowCornerMask::decode(&message).unwrap();
    assert_eq!(
        (request.window, &request.mask[..]),
        (WindowId(7), &[1, 2, 3][..])
    );
    assert_eq!(request.encode(), payload);
}

#[test]
fn a_new_connection_moves_its_port_and_keeps_its_text() {
    let request = NewConnectionPort {
        event_port: PortHandle(9),
        bundle: "name".into(),
        unknown_56: 1,
        unknown_60: 2,
        unknown_64: 3,
    };
    let name = u32::from_le_bytes(*b"name");
    #[rustfmt::skip]
    let wanted = [
        COMPLEX, 76, 0, 0, 0, 29800, 1,
        9, 0, 0x11_0000,
        0, 1, 0, 5, name, 0, 1, 2, 3,
    ];
    assert_request(&request, &bytes(&wanted));
}

/// The client does not ask for a reply.
#[test]
fn nothing_is_sent_for_a_flush() {
    type Sent = <FlushRegion as RequestMessage>::Reply;
    assert_eq!(Reply::<FlushRegion>::payload(&NoReply), None::<Vec<u8>>);
    let _: Sent = NoReply;
}
