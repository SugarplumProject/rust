//! What the tests do not cover, and the differences between the types and the definitions that are known.
//!
//! Everything else has to agree, and an entry that nothing needs any more fails too. A reason that starts with `DIFFERS:` is
//! for a difference that is not settled, where one side is wrong, and says what each has it from. The others are for what a
//! test can't cover, and for two ways to say the same.

use std::ops::Range;

/// One reason, and what it is for.
pub struct Exception {
    /// The kind of exception.
    pub what: What,
    /// Routines, for the kinds that are about one, vectors as `Routine.vector`, or fields as `Routine.request.field`.
    pub names: &'static [&'static str],
    /// Why.
    pub reason: &'static str,
}

/// What an exception is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// The routine has no recorded request or reply.
    NoVector,
    /// The request of the vector decodes, and Big Sur refused it.
    Refused,
    /// The vector has a request and no reply.
    NoReply,
    /// The routine's request has no layout, because it is decoded by hand.
    RequestByHand,
    /// The routine's reply has no layout, because it is encoded by hand.
    ReplyByHand,
    /// The routine is one-way, and its type has no status for a client that asks for one, as the others do.
    NoStatus,
    /// The field is another number in the type than in the definition.
    Number {
        /// The one in the type.
        ours: &'static str,
        /// The one in the definition.
        theirs: &'static str,
    },
    /// The type encodes other bytes than the recorded reply has, at exactly these offsets.
    ReplyBytes(&'static [Range<usize>]),
}

/// Every exception.
#[expect(
    clippy::single_range_in_vec_init,
    reason = "most replies differ at one range of offsets"
)]
pub const EXCEPTIONS: &[Exception] = &[
    Exception {
        what: What::NoVector,
        names: &[
            "ClearWindowMovementGroup",
            "ConnectionSetSpinning",
            "CopySessionClientDictionary",
            "EnableEventTap",
            "EventTapIsEnabled",
            "GetNextToFrontProcess",
            "PlaceTap",
            "ReleaseEventTap",
            "RemoveAllSurfaces",
            "RemoveSurface",
            "SetSurfaceResolution",
            "SetWindowListAlpha",
            "SetWindowOriginRelativeToWindow",
            "TrackingRegionSetForceConfig",
        ],
        reason: "no recording has it, so only its layout is compared",
    },
    Exception {
        what: What::Refused,
        names: &[
            "EventAppUnresponsiveStatus.unknown",
            "GetWindowOwner.no-such-window",
            "GetWindowRightHolder.closed-window",
        ],
        reason: "the request is well formed, and the server refuses it because it knows no such process or window",
    },
    Exception {
        what: What::NoReply,
        names: &[
            "AppShowHideOp.hide",
            "AppShowHideOp.show",
            "SetProcessNotifyInterests.first",
        ],
        reason: "the recorder missed the reply, as the definition says, so only the request is compared",
    },
    Exception {
        what: What::RequestByHand,
        names: &[
            "CreateWindow",
            "FlushRegion",
            "ShapeSurfaceInline",
            "ShapeWindow",
        ],
        reason: "bytes that are no region get another error than the codec for regions has; the recorded requests are \
                 compared",
    },
    Exception {
        what: What::RequestByHand,
        names: &["BindSurface", "TransactionCommitAsync"],
        reason: "one field of the type is made from two of the message; the recorded requests are compared",
    },
    Exception {
        what: What::RequestByHand,
        names: &["NewConnectionPort"],
        reason: "a string that is not UTF-8 is read as well as possible, next to a port; the recorded requests are \
                 compared",
    },
    Exception {
        what: What::RequestByHand,
        names: &["RegisterCursorImages", "SetMenuBars", "SetWindowCornerMask"],
        reason: "its memory holds structures or goes with a list, and is checked against the rest of the message; the \
                 recorded request is compared",
    },
    Exception {
        what: What::ReplyByHand,
        names: &[
            "EventAppUnresponsiveStatus",
            "FindWindow",
            "GetCursorScale",
            "GetDockRectWithReason",
            "GetRevealedMenuBarBounds",
            "GetSessionPort",
            "GetSymbolicHotKeyRepresentation",
            "GetSymbolicHotKeyValuesAndStates",
            "GetWindowListWithTags",
            "GetWindowMovementGroup",
            "GetWindowOrderingGroup",
            "GetWindowResolution",
            "GetWindowShapeBounds",
            "GetWindowSnappingRects2",
            "GetWindowTransform",
            "SetNotifications",
            "SpaceCopyName",
            "SystemStatusBarGetWindowPreferredPosition",
        ],
        reason: "the type only has an encoder; replies_by_hand.rs has the values of the recorded replies, which are \
                 compared",
    },
    Exception {
        what: What::NoStatus,
        names: &["FlushRegion"],
        reason: "our server sends nothing once it was carried out; the others send a status, which only a client that asks for \
                 one gets",
    },
    Exception {
        what: What::Number {
            ours: "u16",
            theirs: "u32",
        },
        names: &[
            "GetSymbolicHotKeyValue.reply.key.0",
            "GetSymbolicHotKeyValue.reply.key.1",
            "SetHotKey.request.key.1",
        ],
        reason: "a key code or a character is the low half of its word, which is all that the server reads or writes of it; \
                 the word is the same",
    },
    Exception {
        what: What::Number {
            ours: "u32",
            theirs: "i32",
        },
        names: &[
            "ConnectionGetPIDAndVersion.reply.pid",
            "CreateApplication.request.pid",
        ],
        reason: "the definition has the sign of Apple's `pid_t`, and `Pid` none; no recorded one is negative, so the bytes are \
                 the same",
    },
    Exception {
        what: What::Number {
            ours: "u32",
            theirs: "i32",
        },
        names: &[
            "AcceleratorForDisplayNumber.request.unit",
            "DoDeferredOrdering.request.event_number",
            "ReleaseKeyFocusWithID.request.id",
            "ServiceForDisplayNumber.request.unit",
            "StealKeyFocusReturningID.reply.id",
        ],
        reason: "the server's code does not tell whether it has a sign; no recorded one is negative, so the bytes are the same",
    },
    Exception {
        what: What::Number {
            ours: "u32",
            theirs: "i32",
        },
        names: &["SetFrontProcess.request.window"],
        reason: "the server sign-extends it, and `WindowId` has no sign; no recorded one is negative, so the bytes are the same",
    },
    Exception {
        what: What::ReplyBytes(&[37..40]),
        names: &[
            "DisplayChangedSeedCheckValidity.current",
            "DisplayIsThermallyLimited.main",
            "GetMenuBarAutohideEnabled.no",
            "GetMenuBarUsesRTLLayoutOnDisplayLegacy.main",
            "GetSystemUIHasRTLDirection.no",
            "GetWindowHasAlpha.no",
            "GetWindowHasAlpha.yes",
            "IsCursorRegistered.arrow",
            "IsCursorRegistered.unknown",
            "ManagedDisplayCurrentSpaceAllowsWindow.window",
            "PackagesEnableConnectionOcclusionNotifications.on",
            "PackagesEnableConnectionWindowModificationNotifications.on",
            "PackagesEnableWindowOcclusionNotifications.on",
            "ServerMightHaveAcceleration.no",
            "WindowIsOrderedIn.in",
        ],
        reason: UNINITIALIZED,
    },
    Exception {
        what: What::ReplyBytes(&[45..48]),
        names: &["GetKeyFocusProcess.app", "GetKeyFocusProcess.none"],
        reason: UNINITIALIZED,
    },
    Exception {
        what: What::ReplyBytes(&[57..60]),
        names: &["GetCoreGraphicsServerVersion.version"],
        reason: UNINITIALIZED,
    },
    Exception {
        what: What::ReplyBytes(&[61..64]),
        names: &["GetWindowBackingPort.bar"],
        reason: UNINITIALIZED,
    },
    Exception {
        what: What::ReplyBytes(&[36..40, 45..48]),
        names: &["SpaceCopyName.empty"],
        reason: "Apple's server leaves uninitialized memory in the word before the string's length and in the padding after its \
                 NUL, and we send zeros on purpose",
    },
    Exception {
        what: What::ReplyBytes(&[36..37]),
        names: &["GetDevices.vm"],
        reason: "the descriptor's `deallocate` only tells the sender's kernel to unmap the memory, and the receiver does not \
                 see the sender's value; we send 1 for every region",
    },
];

/// Why a reply differs after a field of one byte.
const UNINITIALIZED: &str = "Apple's server leaves uninitialized memory in the three bytes after the flag, and we send zeros \
                             on purpose";
