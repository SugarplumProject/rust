//! Plain data shared by WindowServer and its clients: IDs, desktop geometry, the
//! integer sets both sides use, and times.

#![forbid(unsafe_code)]

pub mod bitmap;
pub mod display;
pub mod geometry;
pub mod id;
pub mod input;
pub mod layers;
pub mod mach;
pub mod menu_bar;
pub mod process;
pub mod space;
pub mod status;
pub mod status_item;
pub mod surfaces;
pub mod time;
pub mod window;

/// What the build generates from the definitions of the messages.
#[doc(hidden)]
mod _generated {
    include!(concat!(env!("OUT_DIR"), "/_generated.rs"));
}

pub use bitmap::{Bitmap, Rows};
pub use display::{DisplayConfig, DisplayScale, DockOrientation, DockReason, RefreshRate};
pub use geometry::{
    Desktop, DesktopBox, DesktopBox32, DesktopLength, DesktopOffset, DesktopPoint, DesktopRect,
    DesktopSize, DesktopVector, Pixel, PixelBox, PixelMap, PixelOffset, PixelScale, PixelSize,
    RowBytes, WindowBox, WindowLocal, WindowPoint, WindowSize, window_to_desktop,
};
pub use id::{
    BufferId, ColorSpaceId, ConnectionId, DisplayChangedSeed, DisplayId, DisplayUuid, EventNumber,
    FrameNumber, GroupId, HotKeyId, LayerContextId, MessageId, Pid, PortHandle, PortName,
    ReturnCode, Seq, SessionId, SpaceId, SpaceUuid, StructuralRegionId, SurfaceId,
    TransformPlacement, UpdateSeed, UserId, WindowId,
};
pub use input::{
    EvdevCode, EventFlags, EventMask, EventType, InputSnapshot, KEYBOARD_TYPE, KeyAction,
    KeyFocusId, KeyFocusOptions, KeyboardType, Modifiers, MouseButton, MouseButtons,
    VirtualKeycode, XkbKeycode,
};
pub use layers::{ContextArea, ShownContext, WindowLayers};
pub use mach::{MemoryAccess, PortKind};
pub use menu_bar::{MENU_BAR_HEIGHT, MenuBarLocal, MenuBarRecord, MenuBarRect, MenuBarTitle};
pub use process::{ProcessSerialNumber, ShowHideOperation};
pub use space::{SpaceMask, SpaceType};
pub use status::{CgError, ScreenshotError, ScreenshotFlags};
pub use status_item::{
    AppearanceTheme, StatusItemFlags, StatusItemPriority, StatusItemRegistration,
};
pub use surfaces::{Surface, Surfaces};
pub use time::HostTime;
pub use window::{
    BackingType, FrontOptions, GroupOrdering, OrderMode, OrderPlace, StructuralRegionType,
    WindowLevel, WindowRole, WindowTags,
};
