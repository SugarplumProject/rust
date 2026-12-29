//! The values of the recorded replies whose type only has an encoder.

use std::collections::BTreeSet;
use std::time::Duration;

use euclid::{Length, Transform2D, point2, rect};
use sugarplum_models::{
    ConnectionId, DesktopRect, DockOrientation, DockReason, EventFlags, PixelScale, ReturnCode,
    SymbolicHotKey, VirtualKeycode, WindowId,
};
use sugarplum_skylight_protocol::connection::{
    GetCursorScaleReply, GetSymbolicHotKeyRepresentationReply,
    GetSymbolicHotKeyValuesAndStatesReply, HotKeyRepresentation, HotKeyState, HotKeyTrigger,
    KeyEquivalent,
};
use sugarplum_skylight_protocol::handshake::GetSessionPortReply;
use sugarplum_skylight_protocol::menu_bar::GetRevealedMenuBarBoundsReply;
use sugarplum_skylight_protocol::routine::ReplyMessage;
use sugarplum_skylight_protocol::session::{
    DockFrame, EventAppUnresponsiveStatusReply, GetDockRectWithReasonReply,
    ProcessNotificationMask, SetNotificationsReply, UnresponsiveFlags,
};
use sugarplum_skylight_protocol::spaces::SpaceCopyNameReply;
use sugarplum_skylight_protocol::status_bar::PreferredPositionReply;
use sugarplum_skylight_protocol::window::{
    FindWindowReply, FoundWindow, GetWindowListWithTagsReply, GetWindowSnappingRects2Reply,
    MovementGroupReply, OrderingGroupReply, ResolutionReply, ShapeBoundsReply, SnappingEdges,
    SnappingRect, WindowTransformReply,
};

use crate::report::Report;

/// Encodes one reply.
type Encode = fn() -> Vec<u8>;

/// The reply of each vector.
const REPLIES: &[(&str, Encode)] = &[
    ("EventAppUnresponsiveStatus.fine", || {
        EventAppUnresponsiveStatusReply {
            unresponsive_for: Duration::ZERO,
            flags: UnresponsiveFlags::empty(),
        }
        .encode()
    }),
    ("FindWindow.window", || {
        FindWindowReply(Some(FoundWindow {
            wid: WindowId(64),
            owner: ConnectionId(0x3333),
            point: point2(116, 8),
        }))
        .encode()
    }),
    ("GetCursorScale.normal", || {
        GetCursorScaleReply { scale: 1.0 }.encode()
    }),
    ("GetDockRectWithReason.bottom", || {
        GetDockRectWithReasonReply {
            dock: DockFrame {
                frame: rect(43.0, 730.0, 1193.0, 70.0),
                reason: DockReason(5),
                orientation: DockOrientation::Bottom,
            },
        }
        .encode()
    }),
    ("GetRevealedMenuBarBounds.user", || {
        GetRevealedMenuBarBoundsReply {
            bounds: Some(DesktopRect::new(0, 0, 1280, 24)),
        }
        .encode()
    }),
    ("GetSessionPort.port", || GetSessionPortReply.encode()),
    ("GetSymbolicHotKeyRepresentation.control", || {
        GetSymbolicHotKeyRepresentationReply {
            hot_key: SymbolicHotKey(0xa4),
            representation: HotKeyRepresentation {
                trigger: HotKeyTrigger::Modifiers {
                    up: EventFlags::from_bits_retain(0xfffb_ffff),
                    down: EventFlags::from_bits_retain(0x4_0000),
                },
                flags: 8,
            },
        }
        .encode()
    }),
    ("GetSymbolicHotKeyValuesAndStates.fifteen", || {
        let hot_keys = FIFTEEN_HOT_KEYS
            .map(|key| HotKeyState { key, enabled: true })
            .to_vec();
        GetSymbolicHotKeyValuesAndStatesReply { hot_keys }.encode()
    }),
    ("GetWindowListWithTags.two", || {
        GetWindowListWithTagsReply {
            windows: vec![WindowId(73), WindowId(63)],
        }
        .encode()
    }),
    ("GetWindowMovementGroup.child", || {
        MovementGroupReply {
            windows: vec![WindowId(75)],
        }
        .encode()
    }),
    ("GetWindowMovementGroup.none", || {
        MovementGroupReply { windows: vec![] }.encode()
    }),
    ("GetWindowOrderingGroup.none", || {
        OrderingGroupReply { windows: vec![] }.encode()
    }),
    ("GetWindowOrderingGroup.three", || {
        OrderingGroupReply {
            windows: vec![WindowId(72), WindowId(71), WindowId(63)],
        }
        .encode()
    }),
    ("GetWindowResolution.one", || {
        ResolutionReply {
            resolution: PixelScale::new(1.0),
        }
        .encode()
    }),
    ("GetWindowShapeBounds.new", || {
        ShapeBoundsReply {
            rect: DesktopRect::new(0, 0, 0, 0),
        }
        .encode()
    }),
    ("GetWindowShapeBounds.window", || {
        ShapeBoundsReply {
            rect: DesktopRect::new(118, 54, 601, 491),
        }
        .encode()
    }),
    ("GetWindowSnappingRects2.two", || {
        let snapping = |rect| SnappingRect {
            rect,
            edges: SnappingEdges::all(),
        };
        GetWindowSnappingRects2Reply {
            rects: vec![
                snapping(DesktopRect::new(840, 60, 232, 321)),
                snapping(DesktopRect::new(43, 730, 1193, 70)),
            ],
            total_rects: 2,
            screens: vec![DesktopRect::new(0, 0, 1280, 800)],
            total_screens: 1,
            bounds: Some(DesktopRect::new(118, 54, 601, 491)),
        }
        .encode()
    }),
    ("GetWindowTransform.opening", || {
        let scale = 11.815763;
        WindowTransformReply::Stored {
            options: 0,
            transform: Transform2D::new(scale, 0.0, 0.0, scale, -4563.279, -3212.203),
        }
        .encode()
    }),
    ("GetWindowTransform.rest", || {
        WindowTransformReply::Main(Transform2D::translation(-118.0, -54.0)).encode()
    }),
    ("SetNotifications.clear", || SET_NOTIFICATIONS.encode()),
    ("SetNotifications.set", || SET_NOTIFICATIONS.encode()),
    ("SpaceCopyName.empty", || {
        SpaceCopyNameReply {
            name: String::new(),
        }
        .encode()
    }),
    ("SystemStatusBarGetWindowPreferredPosition.none", || {
        PreferredPositionReply { position: None }.encode()
    }),
    ("SystemStatusBarGetWindowPreferredPosition.placed", || {
        PreferredPositionReply {
            position: Some(Length::new(246.0)),
        }
        .encode()
    }),
];

const SET_NOTIFICATIONS: SetNotificationsReply = SetNotificationsReply {
    status: ReturnCode::SUCCESS,
    word: ProcessNotificationMask::from_bits_retain(0xd010),
};

/// The hot keys in the reply, all of which are on.
const FIFTEEN_HOT_KEYS: [KeyEquivalent; 15] = {
    const fn key(character: u16, key_code: u16, modifiers: u32) -> KeyEquivalent {
        KeyEquivalent {
            character,
            key_code: VirtualKeycode(key_code),
            modifiers: EventFlags::from_bits_retain(modifiers),
        }
    }
    [
        key(0xffff, 120, 0x84_0000),
        key(0xffff, 98, 0x84_0000),
        key(0xffff, 118, 0x84_0000),
        key(0xffff, 97, 0x84_0000),
        key(0xffff, 96, 0x84_0000),
        key(96, 50, 0x10_0000),
        key(39, 50, 0x18_0000),
        key(100, 2, 0x18_0000),
        key(63302, 114, 0x80_0000),
        key(47, 44, 0x12_0000),
        key(32, 49, 0x4_0000),
        key(32, 49, 0xc_0000),
        key(0xffff, 104, 0),
        key(0xffff, 102, 0),
        key(0xffff, 0, 0),
    ]
};

/// The vectors whose value something needed.
#[derive(Default)]
pub struct ByHand(BTreeSet<&'static str>);

impl ByHand {
    /// The reply of the vector `label`, if it is here.
    pub fn reply(&mut self, label: &str) -> Option<Vec<u8>> {
        let (name, reply) = REPLIES.iter().find(|(name, _)| *name == label)?;
        self.0.insert(name);
        Some(reply())
    }

    /// Report the values that no vector needed.
    pub fn finish(&self, report: &mut Report) {
        for (name, _) in REPLIES.iter().filter(|(name, _)| !self.0.contains(name)) {
            report.problem(
                name,
                "replies_by_hand.rs has it, and nothing needs that: remove it",
            );
        }
    }
}
