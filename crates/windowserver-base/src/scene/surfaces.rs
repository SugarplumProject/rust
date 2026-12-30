//! What the server knows of a window's surfaces. It only keeps them: the render server draws those that show a layer context
//! into the window's frame, and nothing draws the others.

use euclid::Rect;
use sugarplum_models::{
    ContextArea, DisplayId, LayerContextId, OrderPlace, PixelScale, ShownContext, SurfaceId,
    WindowId, WindowLocal,
};

use crate::scene::Scene;
use crate::{Window, WindowKey};

/// What the server knows of a surface besides its place.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceState {
    /// Whether it has no alpha channel. Nothing goes by it: its layers are drawn with the alpha they have.
    pub opaque: bool,
    /// How many of its pixels make a point. Nothing goes by it: its layers are drawn at the window's resolution.
    pub resolution: PixelScale,
    /// What it shows.
    pub content: SurfaceContent,
}

impl SurfaceState {
    /// The resolutions a surface can have.
    const RESOLUTIONS: std::ops::RangeInclusive<f64> = 1.0..=16.0;
}

impl Default for SurfaceState {
    fn default() -> Self {
        Self {
            opaque: false,
            resolution: PixelScale::new(1.0),
            content: SurfaceContent::None,
        }
    }
}

/// What a surface shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SurfaceContent {
    /// Nothing.
    #[default]
    None,
    /// Another window.
    Window(WindowId),
    /// A display.
    Display(DisplayId),
    /// The layers of a CoreAnimation context.
    LayerContext(LayerContextId),
}

/// One surface of a window.
#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    id: SurfaceId,
    /// Where it is, in points from the top left of the window. The size is as the app sent it, so it can be negative.
    pub bounds: Rect<i32, WindowLocal>,
    /// What else the server knows of it.
    pub state: SurfaceState,
    ordered_in: bool,
}

impl Surface {
    /// Its number, which no other surface of the session has.
    pub const fn id(&self) -> SurfaceId {
        self.id
    }

    /// Whether it is part of what the window shows.
    pub const fn is_ordered_in(&self) -> bool {
        self.ordered_in
    }
}

/// The surfaces of one window, the topmost first. One that is ordered out keeps its place, which means nothing.
#[derive(Clone, Debug, Default)]
pub(super) struct Surfaces(Vec<Surface>);

impl Surfaces {
    /// All of them, the topmost first.
    pub fn as_slice(&self) -> &[Surface] {
        &self.0
    }

    /// Add a surface that is not ordered in and has no size.
    pub fn add(&mut self, id: SurfaceId, state: SurfaceState) {
        let surface = Surface {
            id,
            bounds: Rect::default(),
            state,
            ordered_in: false,
        };
        self.0.insert(0, surface);
    }

    /// Remove a surface and return what was known of it, or `None` if there is none with this number.
    pub fn remove(&mut self, id: SurfaceId) -> Option<SurfaceState> {
        let at = self.0.iter().position(|surface| surface.id == id)?;
        Some(self.0.remove(at).state)
    }

    /// Remove all of them.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// The surface with this number.
    pub fn get_mut(&mut self, id: SurfaceId) -> Option<&mut Surface> {
        self.0.iter_mut().find(|surface| surface.id == id)
    }

    /// Order a surface in, above or below `relative` or all others ([`SurfaceId::NONE`]), or out. Returns whether it was
    /// done: as on Big Sur, nothing changes for a relative surface that is not ordered in, or for [`OrderPlace::Front`].
    pub fn order(&mut self, id: SurfaceId, place: OrderPlace, relative: SurfaceId) -> bool {
        let Some(from) = self.0.iter().position(|surface| surface.id == id) else {
            return false;
        };
        let index = match place {
            OrderPlace::Out => {
                self.0[from].ordered_in = false;
                return true;
            }
            OrderPlace::Front => return false,
            OrderPlace::Above | OrderPlace::Below if relative == id => return false,
            OrderPlace::Above if relative == SurfaceId::NONE => 0,
            OrderPlace::Below if relative == SurfaceId::NONE => self.0.len(),
            OrderPlace::Above | OrderPlace::Below => {
                let beside = |surface: &Surface| surface.id == relative && surface.ordered_in;
                let Some(at) = self.0.iter().position(beside) else {
                    return false;
                };
                at + usize::from(place == OrderPlace::Below)
            }
        };
        let mut surface = self.0.remove(from);
        surface.ordered_in = true;
        self.0.insert(index - usize::from(from < index), surface);
        true
    }
}

impl Window {
    /// The layer contexts that it shows, the lowest first: its own, then those of the surfaces that are ordered in.
    pub(crate) fn shown_contexts(&self) -> impl Iterator<Item = ShownContext> {
        let own = ShownContext {
            context: self.layer_context,
            area: ContextArea::Window,
        };
        let surfaces = self
            .surfaces
            .as_slice()
            .iter()
            .rev()
            .filter(|surface| surface.is_ordered_in())
            .filter_map(|surface| match surface.state.content {
                SurfaceContent::LayerContext(context) => Some(ShownContext {
                    context,
                    area: ContextArea::Surface(surface.bounds),
                }),
                SurfaceContent::None | SurfaceContent::Window(_) | SurfaceContent::Display(_) => {
                    None
                }
            });

        std::iter::once(own)
            .chain(surfaces)
            .filter(|shown| shown.context != LayerContextId::NONE)
    }

    /// Whether it shows a layer context, so that the render server draws it.
    pub(crate) fn shows_layers(&self) -> bool {
        self.shown_contexts().next().is_some()
    }
}

impl Scene {
    /// Add a surface to a window, which is not ordered in and shows nothing. `None` if there is no such window.
    pub fn add_surface(&mut self, key: WindowKey) -> Option<SurfaceId> {
        let window = self.windows.get_mut(key)?;
        let id = self.next_surface;
        self.next_surface = SurfaceId(id.0.checked_add(1)?);
        window.surfaces.add(id, SurfaceState::default());
        Some(id)
    }

    /// Remove a surface of a window. Returns whether the window had it.
    pub fn remove_surface(&mut self, key: WindowKey, surface: SurfaceId) -> bool {
        self.windows
            .get_mut(key)
            .is_some_and(|win| win.surfaces.remove(surface).is_some())
    }

    /// Remove every surface of a window.
    pub fn remove_surfaces(&mut self, key: WindowKey) {
        if let Some(win) = self.windows.get_mut(key) {
            win.surfaces.clear();
        }
    }

    /// Set where a surface is in its window. Returns whether the window has it.
    pub fn set_surface_bounds(
        &mut self,
        key: WindowKey,
        surface: SurfaceId,
        bounds: Rect<i32, WindowLocal>,
    ) -> bool {
        let surface = self.surface_mut(key, surface);
        surface.map(|surface| surface.bounds = bounds).is_some()
    }

    /// Set whether a surface has no alpha channel. Returns whether the window has it.
    pub fn set_surface_opaque(&mut self, key: WindowKey, surface: SurfaceId, opaque: bool) -> bool {
        let surface = self.surface_mut(key, surface);
        surface
            .map(|surface| surface.state.opaque = opaque)
            .is_some()
    }

    /// Set how many pixels of a surface make a point, where 0 is for 1. Returns whether it was done: nothing changes for a
    /// value that is not from 1 to 16.
    pub fn set_surface_resolution(
        &mut self,
        key: WindowKey,
        surface: SurfaceId,
        resolution: PixelScale,
    ) -> bool {
        let resolution = if resolution.get() == 0.0 {
            PixelScale::new(1.0)
        } else {
            resolution
        };
        if !SurfaceState::RESOLUTIONS.contains(&resolution.get()) {
            return false;
        }
        let surface = self.surface_mut(key, surface);
        surface
            .map(|surface| surface.state.resolution = resolution)
            .is_some()
    }

    /// Set what a surface shows. Returns whether the window has it.
    pub fn bind_surface(
        &mut self,
        key: WindowKey,
        surface: SurfaceId,
        content: SurfaceContent,
    ) -> bool {
        let surface = self.surface_mut(key, surface);
        surface
            .map(|surface| surface.state.content = content)
            .is_some()
    }

    /// Order a surface in above or below `relative`, or all others of its window for [`SurfaceId::NONE`], or out. Returns
    /// whether it was done: nothing changes for a relative surface that is not ordered in, or for [`OrderPlace::Front`].
    pub fn order_surface(
        &mut self,
        key: WindowKey,
        surface: SurfaceId,
        place: OrderPlace,
        relative: SurfaceId,
    ) -> bool {
        self.windows
            .get_mut(key)
            .is_some_and(|win| win.surfaces.order(surface, place, relative))
    }

    fn surface_mut(&mut self, key: WindowKey, surface: SurfaceId) -> Option<&mut Surface> {
        self.windows.get_mut(key)?.surfaces.get_mut(surface)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The surfaces that are ordered in, the topmost first.
    fn shown(surfaces: &Surfaces) -> Vec<u32> {
        let shown = surfaces.0.iter().filter(|surface| surface.ordered_in);
        shown.map(|surface| surface.id.0).collect()
    }

    #[test]
    fn a_surface_is_ordered_above_and_below_the_ones_that_are_in() {
        let mut surfaces = Surfaces::default();
        for id in 1..=4 {
            surfaces.add(SurfaceId(id), SurfaceState::default());
        }
        assert!(shown(&surfaces).is_empty());
        let mut order =
            |id, place, relative| surfaces.order(SurfaceId(id), place, SurfaceId(relative));
        use OrderPlace::{Above, Below, Front, Out};
        assert!(order(1, Above, 0));
        assert!(order(2, Above, 0));
        assert!(order(3, Below, 0));
        // 4 is not ordered in, 9 does not exist, and a surface has no place against itself or in front.
        assert!(!order(1, Above, 4));
        assert!(!order(9, Above, 0));
        assert!(!order(1, Below, 1));
        assert!(!order(1, Front, 0));
        assert_eq!(shown(&surfaces), [2, 1, 3]);

        let mut order =
            |id, place, relative| surfaces.order(SurfaceId(id), place, SurfaceId(relative));
        assert!(order(4, Below, 2));
        assert!(order(3, Above, 1));
        assert!(order(2, Out, 0));
        assert_eq!(shown(&surfaces), [4, 3, 1]);
        assert!(surfaces.order(SurfaceId(4), Below, SurfaceId(1)));
        assert_eq!(shown(&surfaces), [3, 1, 4]);
        assert!(surfaces.remove(SurfaceId(1)).is_some() && surfaces.remove(SurfaceId(1)).is_none());
        assert_eq!(shown(&surfaces), [3, 4]);
    }
}
