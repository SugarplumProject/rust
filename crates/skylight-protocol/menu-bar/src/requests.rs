//! The requests about the menu bar.

use color::AlphaColor;
use euclid::{point2, size2};
use sugarplum_models::{MenuBarRecord, MenuBarRect, MenuBarTitle};
use sugarplum_skylight_protocol_base::message::MigError;

use super::{MenuBar, MenuBarAttributes};
use crate::_generated::doc;

pub use crate::_generated::requests::*;

#[doc = doc!(SetMenuBars)]
#[derive(Clone, Debug, PartialEq)]
pub struct SetMenuBars {
    /// The bars.
    pub bars: Vec<MenuBar>,
    /// What applies to all of them.
    pub attributes: MenuBarAttributes,
}

/// What applies to all bars is one value of ours, whose tint is a color.
impl TryFrom<SetMenuBarsWire> for SetMenuBars {
    type Error = MigError;

    fn try_from(wire: SetMenuBarsWire) -> Result<Self, MigError> {
        Ok(Self {
            attributes: MenuBarAttributes {
                full_screen_fill_window: wire.full_screen_fill_window,
                full_screen_apple_window: wire.full_screen_apple_window,
                filter: wire.filter,
                active_material: wire.active_material,
                inactive_material: wire.inactive_material,
                title_material: wire.title_material,
                title_tint: AlphaColor::new(wire.title_tint),
                has_hidden_bar: wire.has_hidden_bar,
                right_to_left: wire.right_to_left,
                increased_contrast: wire.increased_contrast,
                reduce_transparency: wire.reduce_transparency,
            },
            bars: wire.bars,
        })
    }
}

impl From<&SetMenuBars> for SetMenuBarsWire {
    fn from(SetMenuBars { bars, attributes }: &SetMenuBars) -> Self {
        let &MenuBarAttributes {
            full_screen_fill_window,
            full_screen_apple_window,
            filter,
            active_material,
            inactive_material,
            title_material,
            title_tint,
            has_hidden_bar,
            right_to_left,
            increased_contrast,
            reduce_transparency,
        } = attributes;
        Self {
            bars: bars.clone(),
            full_screen_fill_window,
            full_screen_apple_window,
            filter,
            active_material,
            inactive_material,
            title_material,
            title_tint: title_tint.components,
            has_hidden_bar,
            right_to_left,
            increased_contrast,
            reduce_transparency,
        }
    }
}

impl SetMenuBars {
    /// The bar as the server keeps it: the first one, as there is one display, and the attributes.
    ///
    /// Nothing uses the light and dark windows, the full screen windows, the materials, the filter, the display, the Space,
    /// the reveal duration, the second title or the hidden bar flag yet.
    #[must_use]
    pub fn record(&self) -> MenuBarRecord {
        // All 0 is no color.
        let title_tint = self.attributes.title_tint;
        let tint = (title_tint.components != [0.0; 4]).then(|| title_tint.to_rgba8());
        let attributes = MenuBarRecord {
            tint,
            reduce_transparency: self.attributes.reduce_transparency,
            increased_contrast: self.attributes.increased_contrast,
            rtl: self.attributes.right_to_left,
            ..MenuBarRecord::default()
        };
        let Some(bar) = self.bars.first() else {
            return attributes;
        };
        let MenuBarTitle { origin, size } = bar.title;
        let [x, y, width, height] =
            [origin.x, origin.y, size.width, size.height].map(|value| value as f32);
        // `CGRectNull` has an infinite origin. Checked as `f32`, which a large `f64` overflows.
        let highlight = [x, y, width, height]
            .iter()
            .all(|value| value.is_finite())
            .then_some(MenuBarRect::new(point2(x, y), size2(width, height)));
        MenuBarRecord {
            image_window: bar.image_window,
            inactive_image_window: bar.inactive_image_window,
            available_space: bar.status_bar_space.filter(|space| space.get() >= 0),
            flags: bar.flags,
            revealed: bar.revealed != 0.0,
            highlight,
            ..attributes
        }
    }
}
