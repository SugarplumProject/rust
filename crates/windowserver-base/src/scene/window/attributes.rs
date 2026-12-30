//! What the server stores for a window and does not act on.

use std::collections::BTreeMap;

use euclid::{Length, Rect, Size2D, UnknownUnit};
use sugarplum_models::{ColorSpaceId, Desktop, EventMask, Pixel, WindowLocal};
use sugarplum_skylight_protocol::body::Text;
use sugarplum_skylight_protocol::formats::plist::PropertyList;
use sugarplum_skylight_protocol::formats::region::Region;
use sugarplum_skylight_protocol::window::PropertyValue;

/// What a client set on a window and the server has no other state for, stored so that a getter returns it.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowAttributes {
    /// `SetWindowOpaqueShape`, in window coordinates; nothing draws from it yet.
    pub opaque_shape: Region<WindowLocal>,
    /// `SetWindowEventShape`, in window coordinates; nothing routes events from it yet.
    pub event_shape: Region<WindowLocal>,
    /// `SetWindowEventMask`; nothing routes events by it yet.
    pub event_mask: EventMask,
    /// `SetWindowIsOneShot`.
    pub one_shot: bool,
    /// `SetWindowColorProfile`: a color space identifier.
    pub color_space: ColorSpaceId,
    /// `PackagesEnableWindowOcclusionNotifications`.
    pub occlusion_notifications: bool,
    /// `SetWindowProperty`, by key. Title and the fade keys also take effect through their own state.
    pub properties: BTreeMap<String, PropertyValue>,
    /// `SetWindowShadowParametersWithStretch`: seven words, as sent.
    pub shadow_parameters: [u32; 7],
    /// `WindowSetShadowProperties`, as sent.
    pub shadow_properties: PropertyList,
    /// `WindowSetActiveShadowLegacy`.
    pub active_shadow: bool,
    /// `SetWindowHasKeyAppearance`.
    pub key_appearance: bool,
    /// `SetWindowHasMainAppearance`.
    pub main_appearance: bool,
    /// `WindowSetTrustedForObscuring`: whether the window does not count as covering others. Nothing asks yet.
    pub trusted_for_obscuring: bool,
    /// `SetWindowCornerMask`; nothing rounds the window's corners with it yet.
    pub corner_mask: Option<CornerMask>,
    /// `SetWindowRegionInline`: named regions in window coordinates (`kPkgDragRegion`, `kPkgButtonRegion`, ...).
    pub regions: BTreeMap<Text, Region<WindowLocal>>,
    /// `PackagesSetWindowConstraints`.
    pub constraints: SizeConstraints,
}

/// The mask that rounds a window's corners, as sent.
#[derive(Clone, Debug, PartialEq)]
pub struct CornerMask {
    /// The mask's own bytes.
    pub mask: Vec<u8>,
    /// Its width.
    pub width: Length<u32, Pixel>,
    /// Its height.
    pub height: Length<u32, Pixel>,
    /// Not understood.
    pub corners: u32,
    /// The part of it that stretches, in parts of the whole.
    pub stretch: Rect<f64, UnknownUnit>,
}

/// The sizes that a client gives a window, as sent. Nothing holds the window to them yet.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SizeConstraints {
    /// The smallest.
    pub min: Size2D<f64, Desktop>,
    /// The largest.
    pub max: Size2D<f64, Desktop>,
    /// The one that it had when the client sent them.
    pub size: Size2D<f64, Desktop>,
}

/// The color space identifier of the Big Sur reference VM's default window color space: what `CreateWindow` and
/// `GetWindowColorProfile` answered in all 80 and 32 recorded replies. A recorded constant.
pub const DEFAULT_COLOR_SPACE: ColorSpaceId = ColorSpaceId(0xdf7d_28d9);

impl Default for WindowAttributes {
    fn default() -> Self {
        Self {
            opaque_shape: Region::default(),
            event_shape: Region::default(),
            event_mask: EventMask::empty(),
            one_shot: false,
            color_space: DEFAULT_COLOR_SPACE,
            occlusion_notifications: false,
            properties: BTreeMap::new(),
            shadow_parameters: [0; 7],
            shadow_properties: PropertyList::default(),
            active_shadow: false,
            key_appearance: false,
            main_appearance: false,
            trusted_for_obscuring: false,
            corner_mask: None,
            regions: BTreeMap::new(),
            constraints: SizeConstraints::default(),
        }
    }
}
