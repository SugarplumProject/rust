//! Window placement and properties.

use crate::id::newtype;

include!(concat!(env!("OUT_DIR"), "/generated/WindowLevel.rs"));

/// The levels of Apple's header that the definitions don't have, resolved for Big Sur (20G1443).
impl WindowLevel {
    /// The base of the window level range.
    pub const BASE: Self = Self(i32::MIN);
    /// The minimum level available to apps.
    pub const MINIMUM: Self = Self(i32::MIN + 5);
    /// The desktop background.
    pub const DESKTOP: Self = Self(i32::MIN + 25);
    /// The menu backstop.
    pub const BACKSTOP_MENU: Self = Self(-20);
    /// Floating windows and torn-off menus share this level.
    pub const FLOATING: Self = Self(3);
    /// Modal panels.
    pub const MODAL_PANEL: Self = Self(8);
    /// Utility windows.
    pub const UTILITY: Self = Self(19);
    /// Overlays.
    pub const OVERLAY: Self = Self(102);
    /// Help windows.
    pub const HELP: Self = Self(200);
    /// Drag feedback.
    pub const DRAGGING: Self = Self(500);
    /// Screen savers.
    pub const SCREEN_SAVER: Self = Self(1000);
    /// High-priority assistive technology windows.
    pub const ASSISTIVE_TECH_HIGH: Self = Self(1500);
    /// The maximum level available to apps.
    pub const MAXIMUM: Self = Self(i32::MAX - 16);
}

include!(concat!(env!("OUT_DIR"), "/generated/WindowRole.rs"));
include!(concat!(
    env!("OUT_DIR"),
    "/generated/StructuralRegionType.rs"
));

/// The `place` argument of `SLSOrderWindow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderPlace {
    /// Order the window out (`kCGSOrderOut`).
    Out,
    /// Above the relative window, or on top without one (`kCGSOrderAbove`).
    Above,
    /// Below the relative window, or at the bottom without one
    /// (`kCGSOrderBelow`).
    Below,
    /// On top, ignoring any relative window (`kCGSOrderIn`).
    Front,
}

impl OrderPlace {
    /// The place that a mode asks for. Big Sur 20G1443 refuses every other mode (`kCGErrorIllegalArgument`, 1001), and then
    /// nothing changes.
    #[must_use]
    pub const fn of(mode: OrderMode) -> Option<Self> {
        match mode {
            OrderMode::OUT => Some(Self::Out),
            OrderMode::ABOVE => Some(Self::Above),
            OrderMode::BELOW => Some(Self::Below),
            OrderMode::FRONT => Some(Self::Front),
            _ => None,
        }
    }
}

/// How a window attached to a parent with `SLSAddWindowToWindowOrderingGroup` sits against it: the
/// `ordering` argument. 1 is above and -1 below; the meaning of other values is not known, and they
/// count as above.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GroupOrdering {
    /// Directly above the parent.
    #[default]
    Above,
    /// Directly below the parent.
    Below,
}

impl From<i32> for GroupOrdering {
    fn from(value: i32) -> Self {
        if value == -1 {
            Self::Below
        } else {
            Self::Above
        }
    }
}

impl From<GroupOrdering> for i32 {
    fn from(ordering: GroupOrdering) -> Self {
        match ordering {
            GroupOrdering::Above => 1,
            GroupOrdering::Below => -1,
        }
    }
}

include!(concat!(env!("OUT_DIR"), "/generated/OrderMode.rs"));

impl From<OrderPlace> for OrderMode {
    fn from(place: OrderPlace) -> Self {
        match place {
            OrderPlace::Out => Self::OUT,
            OrderPlace::Above => Self::ABOVE,
            OrderPlace::Below => Self::BELOW,
            OrderPlace::Front => Self::FRONT,
        }
    }
}

include!(concat!(env!("OUT_DIR"), "/generated/BackingType.rs"));

impl BackingType {
    /// `kCGBackingStoreRetained`, which callers also pass to mean the default.
    pub const RETAINED: Self = Self(0);
}

include!(concat!(env!("OUT_DIR"), "/generated/FrontOptions.rs"));

include!(concat!(env!("OUT_DIR"), "/generated/WindowTags.rs"));

impl WindowTags {
    /// Only bit `n` set. Bits past 63 are not representable and give no tags.
    #[must_use]
    pub const fn bit(n: u8) -> Self {
        Self::from_bits_retain(match 1_u64.checked_shl(n as u32) {
            Some(bit) => bit,
            None => 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_order_mode_of_big_sur_has_its_place() {
        for mode in [-1, 0, 1, 2] {
            let place = OrderPlace::of(OrderMode(mode)).unwrap();
            assert_eq!(OrderMode::from(place), OrderMode(mode));
        }
        for mode in [3, -2, 7, i32::MIN, 256] {
            assert_eq!(OrderPlace::of(OrderMode(mode)), None);
        }
    }

    #[test]
    fn group_orderings_are_above_unless_minus_one() {
        assert_eq!(GroupOrdering::from(1), GroupOrdering::Above);
        assert_eq!(GroupOrdering::from(-1), GroupOrdering::Below);
        assert_eq!(GroupOrdering::from(0), GroupOrdering::Above);
        assert_eq!(GroupOrdering::from(5), GroupOrdering::Above);
        assert_eq!(i32::from(GroupOrdering::Below), -1);
    }

    /// The bits are from the disassembly of the `SLSSet…` functions, and not from the definitions.
    #[test]
    fn the_activation_tags_are_the_bits_of_big_surs_setters() {
        for (tag, bits) in [
            (WindowTags::AVOIDS_ACTIVATION, 0x8000),
            (WindowTags::PREVENTS_ACTIVATION, 0x1_0000),
            (WindowTags::DEFER_ORDERING, 0x8_0000),
            (WindowTags::DEFER_ACTIVATION, 0x10_0000),
            (WindowTags::IGNORE_AS_FRONT_WINDOW, 0x20_0000),
        ] {
            assert_eq!(tag.bits(), bits);
        }
    }

    #[test]
    fn a_tag_is_the_bit_of_its_number() {
        assert_eq!(WindowTags::bit(0).bits(), 1);
        assert_eq!(WindowTags::bit(63).bits(), 1 << 63);
        for n in 64..=u8::MAX {
            assert_eq!(WindowTags::bit(n), WindowTags::empty());
        }
    }
}
