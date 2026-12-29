//! The windows with surfaces: the calls that change a surface, which Apple's SkyLight has answered already when the library
//! hears of them, and the pass that draws those windows.
//!
//! The pass runs on the main queue, soon after the main run loop is about to sleep: QuartzCore has committed the changes to
//! the layers by then. [`Pacing`](crate::pacing::Pacing) says how soon. A window is drawn without the shadows of its layers
//! while it changes, and once with them when it stops ([`Compared`]).

use std::time::{Duration, Instant};

use euclid::{Rect, point2, size2};
use sugarplum_models::{
    ConnectionId, LayerContextId, OrderMode, OrderPlace, SurfaceId, WindowId, WindowLocal,
};
use sugarplum_sys::darwin;
use sugarplum_sys::quartzcore::CaContext;

use crate::bitmap::{Bitmap, Detail};
use crate::buffers::Difference;
use crate::present::plan;
use crate::presenter::Attached;
use crate::readback::{Library, Rendering, library, started};
use crate::table::{Bound, Compared, SurfaceWork};

/// The run-loop order of the observer. QuartzCore's, which commits the layers, has 2,000,000.
const OBSERVER_ORDER: isize = 2_100_000;

/// The kind of `SLSBindSurface` that names a `CAContext`.
const LAYER_CONTEXT: i32 = 4;

/// `SLSAddSurface` made the surface `sid`.
pub(crate) fn surface_added(cid: u32, wid: u32, sid: u32) {
    changed(|library| {
        let (cid, wid, sid) = (ConnectionId(cid), WindowId(wid), SurfaceId(sid));
        let mut state = library.state();
        state.table.add_surface(cid, wid, sid, Instant::now());
        drop(state);
        tracing::debug!(wid = wid.0, sid = sid.0, "added surface");
    });
}

/// `SLSRemoveSurface` removed a surface.
pub(crate) fn surface_removed(wid: u32, sid: u32) {
    changed(|library| {
        let removed = library
            .state()
            .table
            .remove_surface(WindowId(wid), SurfaceId(sid));
        // Released after the lock: deallocating a `CAContext` may call back into SkyLight.
        drop(removed);
        tracing::debug!(wid, sid, "removed surface");
    });
}

/// `SLSSetSurfaceBounds` moved a surface. SkyLight sends `CGRectIntegral` of the bounds.
pub(crate) fn surface_moved(wid: u32, sid: u32, bounds: darwin::Rect) {
    changed(|library| {
        let (origin, size) = (bounds.origin, bounds.size);
        let bounds = Rect::<f64, WindowLocal>::new(
            point2(origin.x, origin.y),
            size2(size.width, size.height),
        );
        // Bounds that no window has, such as infinite ones, show nothing.
        let whole = bounds.round_out().try_cast().unwrap_or_default();
        library
            .state()
            .table
            .set_surface_bounds(WindowId(wid), SurfaceId(sid), whole);
        tracing::debug!(wid, sid, ?bounds, "moved surface");
    });
}

/// `SLSBindSurface` bound a surface to the thing of this `kind` with the number `id`, or to nothing with kind 0.
pub(crate) fn surface_bound(wid: u32, sid: u32, kind: i32, id: u32) {
    changed(|library| {
        let bound = (kind == LAYER_CONTEXT && id != 0).then(|| Bound {
            id: LayerContextId(id),
            context: CaContext::find(LayerContextId(id)),
        });
        let found = bound.as_ref().is_some_and(|bound| bound.context.is_some());
        tracing::info!(wid, sid, kind, id, found, "bound surface");
        let draws = bound.is_some();
        let replaced = library
            .state()
            .table
            .bind_surface(WindowId(wid), SurfaceId(sid), bound);
        // Released after the lock: deallocating a `CAContext` may call back into SkyLight.
        drop(replaced);
        if draws {
            library.presenter.ensure_running(library.dispatch.clone());
            library.observe();
        }
    });
}

/// `SLSOrderSurface` ordered a surface.
pub(crate) fn surface_ordered(wid: u32, sid: u32, place: i32, relative: u32) {
    changed(|library| {
        if let Some(place) = OrderPlace::of(OrderMode(place)) {
            library.state().table.order_surface(
                WindowId(wid),
                SurfaceId(sid),
                place,
                SurfaceId(relative),
            );
        }
        tracing::debug!(wid, sid, place, relative, "ordered surface");
    });
}

/// The app took an event from SkyLight, and may change its layers for it.
pub(crate) fn event_taken() {
    if let Some(library) = started()
        && library.observing.get().is_some()
    {
        library.state().pacing.reset();
    }
}

/// Mirror a change to a surface, then draw soon. The change may have given the window from the pass back to the tick.
fn changed(mirror: impl FnOnce(&'static Library)) {
    let library = library();
    library.with_logging(|| {
        mirror(library);
        library.state().pacing.reset();
        library.ensure_ticking();
    });
}

/// What the pass did with a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pass {
    /// It could not be drawn.
    Skipped,
    /// It looks as before.
    Unchanged,
    /// A new frame was published.
    Published,
}

impl Library {
    /// Install the run-loop observer, once.
    fn observe(&'static self) {
        self.observing.get_or_init(|| {
            let installed = darwin::observe_before_waiting(OBSERVER_ORDER, || {
                self.with_logging(|| self.before_waiting());
            });
            tracing::info!(installed, "surface run-loop observer");
        });
    }

    /// Schedule the next pass, if a window has a surface to draw and no earlier pass is scheduled.
    fn before_waiting(&'static self) {
        let now = Instant::now();
        let due = {
            let mut state = self.state();
            if !state.table.shows_surfaces() {
                return;
            }
            state.pacing.schedule(now)
        };
        let Some(due) = due else {
            return;
        };
        self.main_after(due.duration_since(now), move |library| {
            let begun = library.state().pacing.begin(due, Instant::now());
            if begun {
                library.surface_pass();
            }
        });
    }

    /// Draw every window with a surface that is shown.
    pub(crate) fn surface_pass(&'static self) {
        self.forget_gone();
        self.resolve_surfaces();

        let attached = self.presenter.attached();
        let work = self.state().table.surface_work();
        let (mut rendered, mut published) = (0, 0);
        for window in work {
            let pass = self.draw_surfaces(window, attached);
            rendered += u32::from(pass != Pass::Skipped);
            published += u32::from(pass == Pass::Published);
        }
        let (interval, summary) = {
            let mut state = self.state();
            // Without the display there is nothing to draw for. A frame that the compositor does not have is presented as soon
            // as there is a buffer, but what the compositor refused has to be tried again.
            let unfinished = attached.is_none()
                || state.table.any_with_surfaces(|bitmap| {
                    bitmap.is_some_and(|bitmap| bitmap.buffers().unfinished())
                });
            let summary = state.pacing.end(published, unfinished, Instant::now());
            (state.pacing.interval(), summary)
        };
        let next_interval_ms = interval.as_millis();
        tracing::debug!(
            rendered,
            published,
            next_interval_ms,
            "surface observer pass"
        );
        if let Some(summary) = summary {
            tracing::info!(
                passes = summary.passes,
                published = summary.published,
                skipped = summary.skipped,
                next_interval_ms,
                "surface observer summary"
            );
        }
    }

    /// Look again for the contexts that were not there yet when a surface was bound to them.
    fn resolve_surfaces(&self) {
        let unresolved = self.state().table.unresolved();
        for (wid, sid, id) in unresolved {
            if let Some(context) = CaContext::find(id) {
                tracing::info!(
                    wid = wid.0,
                    sid = sid.0,
                    id = id.0,
                    "found the context of a surface"
                );
                let left = self.state().table.resolve_surface(wid, sid, id, context);
                // Released after the lock: deallocating a `CAContext` may call back into SkyLight.
                drop(left);
            }
        }
    }

    /// Draw one window with its surfaces and publish it if it changed.
    ///
    /// The frame is as large as the window, which SkyLight is asked for: a surface may be smaller than its window or stick
    /// out of it, so their bounds do not say.
    fn draw_surfaces(
        &self,
        window: SurfaceWork<CaContext, Bitmap>,
        attached: Option<Attached>,
    ) -> Pass {
        let Some(_rendering) = Rendering::start() else {
            return Pass::Skipped;
        };
        let SurfaceWork {
            wid,
            cid,
            context,
            surfaces,
            bitmap,
        } = window;
        if context.is_none() && surfaces.is_empty() {
            return Pass::Skipped;
        }
        let Some((size, resolution)) = (self.geometry)(cid, wid) else {
            return Pass::Skipped;
        };
        let display = attached.map(|attached| attached.display);
        let Some((bitmap, _)) = attached
            .zip(plan(display, size, resolution))
            .and_then(|(attached, plan)| self.bitmap_for(wid, plan, bitmap, attached))
        else {
            return Pass::Skipped;
        };

        let (mut render, mut compare) = (Duration::ZERO, Duration::ZERO);
        let mut draw = |detail| {
            let started = Instant::now();
            bitmap.render(context.as_ref(), &surfaces, detail, wid);
            render += started.elapsed();
        };
        draw(Detail::Fast);
        let started = Instant::now();
        let digest = bitmap.digest();
        let misses = bitmap.buffers().owes(started);
        let compared = self.state().table.compare(wid, digest, misses);
        compare += started.elapsed();
        let detail = match compared {
            Compared::Changed => Detail::Fast,
            Compared::Settled => {
                draw(Detail::Full);
                Detail::Full
            }
            Compared::Complete => return Pass::Unchanged,
        };
        let started = Instant::now();
        let difference = bitmap.compare();
        compare += started.elapsed();
        let started = Instant::now();
        let published = match difference {
            Difference::None | Difference::Blank => false,
            Difference::Changed(changes) => {
                if !self.show(wid, &bitmap, changes) {
                    // The next pass draws the same again, for the buffer that there is by then.
                    return Pass::Unchanged;
                }
                true
            }
        };
        self.state().table.shown(wid, compared);
        if !published {
            return Pass::Unchanged;
        }
        tracing::debug!(
            wid = wid.0,
            width = bitmap.size.width,
            height = bitmap.size.height,
            ?detail,
            render_us = render.as_micros(),
            compare_us = compare.as_micros(),
            publish_us = started.elapsed().as_micros(),
            "frame timing"
        );
        Pass::Published
    }
}
