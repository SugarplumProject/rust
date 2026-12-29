//! QuartzCore readback and the pixel storage behind each window's bitmap context.

use std::hash::Hasher;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use euclid::Rect;
use rustc_hash::FxHasher;
use sugarplum_models::display::{BYTES_PER_PIXEL, MAX_BACKING_SIDE};
use sugarplum_models::{DesktopSize, FrameNumber, PixelScale, PixelSize, WindowId, WindowLocal};
use sugarplum_sys::coregraphics::Context;
use sugarplum_sys::darwin;
use sugarplum_sys::quartzcore::{CaContext, Layer, Underlay};
use sugarplum_sys::shm::Pixels;

use crate::buffers::{Changes, Difference, Flush, WindowBuffers};

/// How much of a layer tree to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    /// Everything.
    Full,
    /// Without the shadows of the layers, which CoreGraphics blurs on the CPU and which cost more than the rest of a frame.
    Fast,
}

/// A window's bitmap context, the pixels it draws into, and the shared buffers its frames are copied to.
#[derive(Clone)]
pub struct Bitmap {
    context: Context,
    pixels: Arc<Pixels>,
    buffers: Arc<Mutex<WindowBuffers>>,
    /// The bitmap's size in backing pixels.
    pub size: PixelSize,
    /// Backing pixels per logical point.
    pub scale: PixelScale,
    /// Whether the log says already that a layer tree drawn here has holes and no panel to fill them with.
    holes_logged: Arc<AtomicBool>,
}

fn sanitize_scale(scale: PixelScale) -> PixelScale {
    if scale.get().is_finite() && scale.get() > 0.0 {
        scale
    } else {
        PixelScale::new(1.0)
    }
}

impl Bitmap {
    fn dimensions(size: DesktopSize, scale: PixelScale) -> PixelSize {
        let scale = sanitize_scale(scale).get();
        let bounded =
            |points: u32| ((f64::from(points) * scale).round() as u32).clamp(1, MAX_BACKING_SIDE);
        PixelSize::new(bounded(size.width), bounded(size.height))
    }

    /// A bitmap for logical `size` points at `scale` backing pixels per point, each side clamped to 1–`MAX_BACKING_SIDE`
    /// pixels. It has no shared buffers yet.
    pub fn new(size: DesktopSize, scale: PixelScale) -> Option<Self> {
        let scale = sanitize_scale(scale);
        let size = Self::dimensions(size, scale);
        let (width, height) = (size.width as usize, size.height as usize);
        let pixels = Arc::new(Pixels::private(width * height * BYTES_PER_PIXEL as usize));
        let context = Context::bitmap(&pixels, width, height)?;
        context.set_base_scale(scale);
        Some(Self {
            context,
            pixels,
            buffers: Arc::new(Mutex::new(WindowBuffers::new(size))),
            size,
            scale,
            holes_logged: Arc::default(),
        })
    }

    /// Whether the bitmap already has the pixel dimensions and scale `(size, scale)` asks for.
    pub fn matches(&self, size: DesktopSize, scale: PixelScale) -> bool {
        let scale = sanitize_scale(scale);
        self.size == Self::dimensions(size, scale)
            && (self.scale.get() - scale.get()).abs() < f64::EPSILON
    }

    /// The shared buffers.
    pub fn buffers(&self) -> MutexGuard<'_, WindowBuffers> {
        self.buffers.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Compare what is drawn with the newest frame.
    pub fn compare(&self) -> Difference {
        self.buffers().compare(&self.pixels, Instant::now())
    }

    /// Write what is drawn, and was compared, to a shared buffer, if there is one ([`WindowBuffers::present`]).
    pub fn present(&self, changes: Changes, frame: FrameNumber) -> Option<Flush> {
        self.buffers().present(&self.pixels, changes, frame)
    }

    /// A number that is the same for the same drawn pixels, and practically never for others.
    pub fn digest(&self) -> u64 {
        let mut hasher = FxHasher::default();
        self.pixels.hash_drawn(&mut hasher);
        hasher.finish()
    }

    /// The bytes of what is drawn.
    #[cfg(test)]
    pub(crate) fn drawn(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        self.pixels.write_to(&mut bytes).unwrap();
        bytes
    }

    /// Clear the bitmap and draw the layer tree of `context`, the context of window `id`, if there is one and it has a tree.
    /// Then draw the `surfaces` over it, the lowest first: the tree of each context, cut off at its bounds, which are in
    /// points from the top left of the window.
    ///
    /// The holes `renderInContext:` leaves in a menu's panel are filled in
    /// ([`Layer::underlay`](sugarplum_sys::quartzcore::Layer::underlay)).
    pub fn render(
        &self,
        context: Option<&CaContext>,
        surfaces: &[(Rect<i32, WindowLocal>, CaContext)],
        detail: Detail,
        id: WindowId,
    ) {
        self.pixels.clear();
        self.context.saved(|| {
            self.context.scale(self.scale);
            if let Some(layer) = context.and_then(CaContext::layer) {
                self.draw(&layer, detail, id);
            }
            for (bounds, context) in surfaces {
                if bounds.is_empty() {
                    continue;
                }
                let Some(layer) = context.layer() else {
                    continue;
                };
                let area = self.flipped(*bounds);
                self.context.clipped(area, || self.draw(&layer, detail, id));
            }
        });
        self.context.flush();
    }

    /// Draw a layer tree at the origin of the context.
    fn draw(&self, layer: &Layer, detail: Detail, id: WindowId) {
        layer.render_in(&self.context, detail == Detail::Full);
        match layer.underlay() {
            Underlay::NotNeeded => {}
            Underlay::Panel(panel) => panel.fill_behind(&self.context),
            Underlay::Missing => {
                if !self.holes_logged.swap(true, Ordering::Relaxed) {
                    tracing::debug!(
                        wid = id.0,
                        "a plusD layer has no solid panel below it: its holes stay"
                    );
                }
            }
        }
    }

    /// Bounds from the top left of the window as CoreGraphics has them, from the bottom left of the bitmap.
    fn flipped(&self, bounds: Rect<i32, WindowLocal>) -> darwin::Rect {
        let bounds = bounds.to_f64();
        let height = f64::from(self.size.height) / self.scale.get();
        darwin::Rect {
            origin: darwin::Point {
                x: bounds.min_x(),
                y: height - bounds.max_y(),
            },
            size: darwin::Size {
                width: bounds.width(),
                height: bounds.height(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use euclid::{point2, size2};

    #[test]
    fn retina_bitmap_sizes_and_matches_by_scale() {
        let bitmap = |scale| {
            let size = DesktopSize::new(100, 50);
            Bitmap::new(size, PixelScale::new(scale)).expect("bitmap")
        };
        let one_x = bitmap(1.0);
        assert_eq!(one_x.size, PixelSize::new(100, 50));
        assert!(one_x.matches(DesktopSize::new(100, 50), PixelScale::new(1.0),));
        assert!(!one_x.matches(DesktopSize::new(100, 50), PixelScale::new(2.0),));

        let two_x = bitmap(2.0);
        assert_eq!(two_x.size, PixelSize::new(200, 100));
        assert!(two_x.matches(DesktopSize::new(100, 50), PixelScale::new(2.0),));
        assert!(!two_x.matches(DesktopSize::new(100, 50), PixelScale::new(1.0),));
    }

    #[test]
    fn a_surface_is_drawn_over_the_window_and_cut_off_at_its_bounds() {
        let size = DesktopSize::new(40, 30);
        let bitmap = Bitmap::new(size, PixelScale::new(2.0)).unwrap();
        let context = |side, gray| CaContext::shadowed_square(side, gray).expect("a context");
        let (window, surface) = (context(40.0, 0.0), context(20.0, 1.0));
        // 10 by 5 points at (4, 6) from the top left: the bottom left corner of the square.
        let surfaces = [(Rect::new(point2(4, 6), size2(10, 5)), surface)];
        let draw = |window, surfaces, detail| {
            darwin::autorelease_pool(|| bitmap.render(window, surfaces, detail, WindowId(1)));
            bitmap.drawn()
        };
        // The gray and the alpha of the pixel at (x, y) points from the top left.
        let at = |bytes: &[u8], x: usize, y: usize| {
            let pixel = (y * 2 * 80 + x * 2) * 4;
            (bytes[pixel], bytes[pixel + 3])
        };

        let both = draw(Some(&window), &surfaces, Detail::Fast);
        for (x, y) in [(4, 6), (13, 6), (4, 10), (13, 10)] {
            assert_eq!(at(&both, x, y), (255, 255), "({x}, {y})");
        }
        for (x, y) in [(3, 6), (14, 6), (4, 5), (4, 11)] {
            assert_eq!(at(&both, x, y), (0, 255), "({x}, {y})");
        }
        let digest = bitmap.digest();
        // The surface alone leaves the rest of the window empty, and its shadow does not leave its bounds.
        let alone = draw(None, &surfaces, Detail::Full);
        assert_eq!((at(&alone, 4, 6), at(&alone, 3, 6)), ((255, 255), (0, 0)));
        assert_ne!(bitmap.digest(), digest);
        draw(Some(&window), &surfaces, Detail::Fast);
        assert_eq!(bitmap.digest(), digest);
    }

    #[test]
    fn only_a_full_drawing_has_shadows() {
        let size = DesktopSize::new(40, 40);
        let bitmap = Bitmap::new(size, PixelScale::new(1.0)).unwrap();
        let context = CaContext::shadowed_square(20.0, 1.0).expect("a context");
        let digest = |detail| {
            darwin::autorelease_pool(|| bitmap.render(Some(&context), &[], detail, WindowId(1)));
            bitmap.digest()
        };
        let fast = digest(Detail::Fast);
        assert_ne!(digest(Detail::Full), fast);
        assert_eq!(digest(Detail::Fast), fast);
    }
}
