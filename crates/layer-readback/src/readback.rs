//! The library's state, the two replaced calls, the tick that draws the windows of a layer context, and what it shares with
//! the pass over the windows with surfaces ([`crate::surfaces`]).

use std::cell::Cell;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use euclid::Size2D;
use sugarplum_models::{ConnectionId, Desktop, Pid, PixelScale, WindowId};
use sugarplum_paths as paths;
use sugarplum_presenter::buffers::{Changes, Difference};
use sugarplum_presenter::outbox::Outgoing;
use sugarplum_presenter::presenter::{Attached, Presenter, PresentsFor};
use sugarplum_sys::quartzcore::{CaContext, Layer};
use sugarplum_sys::{darwin, skylight};

use crate::FAILURE;
use crate::bitmap::{Bitmap, Detail};
use crate::pacing::Pacing;
use crate::present::{Plan, plan};
use crate::table::Table;

thread_local! {
    /// Set while this thread draws a layer tree, so a call back into SkyLight does not draw again.
    static RENDERING: Cell<bool> = const { Cell::new(false) };
}

/// How long after a context is set every tick outcome is logged, so a run shows what each tick did while the window is
/// set up.
const LOG_FOR: Duration = Duration::from_secs(5);

/// The windows, when a context was last set, and when the windows with surfaces are drawn next.
#[derive(Default)]
pub(crate) struct State {
    pub(crate) table: Table<CaContext, Bitmap>,
    context_set: Option<Instant>,
    pub(crate) pacing: Pacing,
}

/// The size in points and the resolution of a window, or `None` if they are not known.
pub(crate) type Geometry = fn(ConnectionId, WindowId) -> Option<(Size2D<f64, Desktop>, PixelScale)>;

/// Everything the C entry points share, which carry no context pointer of their own: the process has one.
pub(crate) struct Library {
    /// The library's log. The library runs inside another app's process and must leave its subscriber alone, so
    /// every entry point, the tick and the threads run inside a scope that uses this one.
    pub(crate) dispatch: tracing::Dispatch,
    state: Mutex<State>,
    pub(crate) presenter: Arc<Presenter>,
    next_context: AtomicU32,
    /// Set once the run-loop observer that paces the surface pass is installed.
    pub(crate) observing: OnceLock<()>,
    /// Where the geometry of a window with surfaces comes from: SkyLight, except in tests.
    pub(crate) geometry: Geometry,
}

static LIBRARY: OnceLock<Library> = OnceLock::new();

/// The library, if anything has used it yet.
pub(crate) fn started() -> Option<&'static Library> {
    LIBRARY.get()
}

pub(crate) fn library() -> &'static Library {
    LIBRARY.get_or_init(|| {
        // Before the log opens, which would create the directory without the shared mode.
        let _ = paths::create_runtime_dirs(paths::runtime_dir().to_darling());
        Library::new(
            sugarplum_logging::dispatch(paths::layer_readback_log(Pid::current()).as_ref()),
            paths::layer_readback_socket().into_path_buf(),
            // At once, but not here, on the presenter's reader thread.
            || library().main_after(Duration::ZERO, Library::take_news),
            skylight_geometry,
        )
    })
}

/// What SkyLight knows of a window.
fn skylight_geometry(
    cid: ConnectionId,
    wid: WindowId,
) -> Option<(Size2D<f64, Desktop>, PixelScale)> {
    let bounds = match skylight::window_bounds(cid, wid) {
        Ok(bounds) => bounds,
        Err(error) => {
            tracing::debug!(wid = wid.0, %error, "no bounds of a window with surfaces");
            return None;
        }
    };
    let resolution = skylight::window_resolution(cid, wid).unwrap_or_else(|error| {
        tracing::debug!(wid = wid.0, %error, "no resolution of a window with surfaces");
        PixelScale::new(1.0)
    });
    Some((bounds.size, resolution))
}

/// Says that this thread draws a layer tree, until it is dropped.
pub(crate) struct Rendering(());

impl Rendering {
    /// `None` if this thread draws one already.
    pub(crate) fn start() -> Option<Self> {
        (!RENDERING.replace(true)).then_some(Self(()))
    }
}

impl Drop for Rendering {
    fn drop(&mut self) {
        RENDERING.set(false);
    }
}

impl Library {
    /// A library that presents on the socket at `path`. `wake` is called on another thread when there is
    /// [news](Self::take_news) for the main thread.
    fn new(
        dispatch: tracing::Dispatch,
        path: PathBuf,
        wake: impl Fn() + Send + Sync + 'static,
        geometry: Geometry,
    ) -> Self {
        Self {
            dispatch,
            state: Mutex::default(),
            presenter: Presenter::new(path, PresentsFor::ThisProcess, wake),
            next_context: AtomicU32::new(1),
            observing: OnceLock::new(),
            geometry,
        }
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    pub(crate) fn with_logging<T>(&self, operation: impl FnOnce() -> T) -> T {
        tracing::dispatcher::with_default(&self.dispatch, operation)
    }

    /// Start the tick if a window needs it and it does not run.
    pub(crate) fn ensure_ticking(&'static self) {
        let start = self.state().table.start_tick();
        if start {
            self.main_after(Duration::ZERO, Self::tick);
        }
    }

    /// Run something on the main queue after `delay`.
    pub(crate) fn main_after(
        &'static self,
        delay: Duration,
        run: impl FnOnce(&'static Self) + Send + 'static,
    ) {
        darwin::main_after(
            move || self.with_logging(|| darwin::autorelease_pool(|| run(self))),
            delay,
        );
    }

    /// Log what a tick did for a window, for [`LOG_FOR`] after a context was set.
    fn outcome(&self, id: WindowId, what: &str) {
        let recent = self
            .state()
            .context_set
            .is_some_and(|at| at.elapsed() < LOG_FOR);
        if recent {
            tracing::debug!(wid = id.0, outcome = what, "readback tick");
        }
    }

    /// The windows the compositor says are gone since the last call. The caller removes them from the table.
    fn take_gone(&self) -> Vec<WindowId> {
        let gone = self.presenter.take_gone();
        if !gone.is_empty() {
            tracing::debug!(windows = ?gone, "windows the compositor says are gone");
        }
        gone
    }

    /// Remove the windows that the compositor says are gone from the table.
    pub(crate) fn forget_gone(&self) {
        let gone = self.take_gone();
        let removed = self.state().table.remove(&gone);
        // Released here, after the lock: deallocating a `CAContext` may call back into SkyLight.
        drop(removed);
    }

    /// Take what the compositor said about the windows and their buffers, and draw the windows that waited for it at once:
    /// their next tick or pass can be a second away. They are drawn anew, because what is in the bitmap may not be the newest
    /// any more.
    fn take_news(&'static self) {
        // Windows that are gone go here too: the next tick or pass can be far away, or never come.
        self.forget_gone();
        let news = self.presenter.take_news();
        let now = Instant::now();
        // The windows that may have lost their pair.
        let mut unsure = Vec::new();
        for pair in news.pairs {
            let wid = pair.wid();
            let counted = self.state().table.count_pair(wid);
            if let Some((bitmap, generation)) = counted {
                bitmap.buffers().arrive(pair, generation);
                unsure.push((wid, bitmap));
            }
        }
        for released in news.released {
            let bitmap = self.state().table.bitmap(released.wid());
            if let Some(bitmap) = bitmap {
                bitmap.buffers().release(&released, now);
            }
        }
        for dropped in news.dropped {
            let wid = dropped.wid();
            tracing::debug!(
                wid = wid.0,
                "the compositor dropped the buffers of a window"
            );
            let bitmap = self.state().table.bitmap(wid);
            if let Some(bitmap) = bitmap {
                bitmap.buffers().drop_pair(&dropped);
                unsure.push((wid, bitmap));
            }
        }
        // Only now, because a pair can have been replaced since. The window is drawn when the new one comes.
        for (wid, bitmap) in unsure {
            self.ask_for_buffers(wid, &bitmap);
        }
        // On a new connection every window has to be presented again.
        let waited = |bitmap: Option<&Bitmap>| {
            news.attached || bitmap.is_some_and(|bitmap| bitmap.buffers().owes(now))
        };
        let (work, surfaces) = {
            let state = self.state();
            let work = state.table.tick_work(waited);
            (work, state.table.any_with_surfaces(waited))
        };
        let attached = self.presenter.attached();
        for (id, context, bitmap) in work {
            self.render(id, &context, bitmap, attached);
        }
        if surfaces {
            self.state().pacing.begin_now(now);
            self.surface_pass();
        }
    }

    /// Read every window without surfaces back, then schedule the next tick if any such window is left.
    fn tick(&'static self) {
        let gone = self.take_gone();
        let begin = self.state().table.begin_tick(&gone);
        // Released here, after the lock: deallocating a `CAContext` may call back into SkyLight.
        drop(begin.removed);
        if begin.work.is_empty() {
            // No window is left for the tick: `ensure_ticking` starts it again.
            return;
        }
        let attached = self.presenter.attached();
        for (id, context, bitmap) in begin.work {
            self.render(id, &context, bitmap, attached);
        }
        let delay = self.state().table.next_delay(Instant::now());
        self.main_after(delay, Self::tick);
    }

    /// Draw one window's layer tree into its bitmap and show it if it changed.
    fn render(
        &self,
        id: WindowId,
        context: &CaContext,
        bitmap: Option<Bitmap>,
        attached: Option<Attached>,
    ) {
        /// Log one line for each layer of a window's tree, each before its sublayers.
        fn log_layer_tree(id: WindowId, root: &Layer) {
            let tree = root.describe();
            for layer in &tree.layers {
                tracing::trace!(
                    wid = id.0,
                    depth = layer.depth,
                    class = %layer.class,
                    frame = ?layer.frame,
                    bounds = ?layer.bounds,
                    hidden = layer.hidden,
                    opacity = layer.opacity,
                    corner_radius = layer.corner_radius,
                    masks_to_bounds = layer.masks_to_bounds,
                    background_color = ?layer.background_color,
                    has_contents = layer.has_contents,
                    compositing_filter = ?layer.compositing_filter,
                    filters = ?layer.filters,
                    background_filters = ?layer.background_filters,
                    "layer tree"
                );
            }
            tracing::trace!(
                wid = id.0,
                layers = tree.layers.len(),
                cut = tree.cut,
                "layer tree ends"
            );
        }

        let Some(_rendering) = Rendering::start() else {
            return;
        };
        let Some(layer) = context.layer() else {
            self.outcome(id, "skipped: the context has no layer yet");
            return;
        };
        let bounds = layer.bounds();
        let contents_scale = layer.contents_scale();
        // No frame before the compositor has said its display: a window's backing scale is the larger of its resolution
        // (the layer's `contentsScale`, which AppKit sets from the window) and the display's, and a frame of any other
        // size is refused.
        // The root layer's own space is the window's: its size is the window's size in desktop points.
        let display = attached.map(|attached| attached.display);
        let Some((attached, plan)) =
            attached.zip(plan(display, bounds.size.cast_unit(), contents_scale))
        else {
            self.outcome(
                id,
                if display.is_none() {
                    "skipped: the compositor has not said its display yet"
                } else {
                    "skipped: the layer has no size yet"
                },
            );
            return;
        };
        let Some((bitmap, replaced)) = self.bitmap_for(id, plan, bitmap, attached) else {
            return;
        };
        bitmap.render(Some(context), &[], Detail::Full, id);
        if replaced && tracing::enabled!(tracing::Level::TRACE) {
            log_layer_tree(id, &layer);
        }
        let what = match bitmap.compare() {
            Difference::None => "rendered, unchanged",
            Difference::Blank => "rendered, blank: nothing to publish",
            Difference::Changed(changes) => match (self.show(id, &bitmap, changes), replaced) {
                (true, true) => "rendered, new buffer, changed",
                (true, false) => "rendered, changed",
                (false, _) => "rendered, changed, waits for a shared buffer",
            },
        };
        self.outcome(id, what);
    }

    /// The bitmap to draw a window in: `bitmap` if it is what `plan` says, or a new one, which the second value says. `None`
    /// if none could be made. Asks for its shared buffers if there are none, before the drawing, so that they can come
    /// meanwhile.
    pub(crate) fn bitmap_for(
        &self,
        id: WindowId,
        plan: Plan,
        bitmap: Option<Bitmap>,
        Attached { link, display }: Attached,
    ) -> Option<(Bitmap, bool)> {
        let kept = bitmap.filter(|bitmap| bitmap.matches(plan.logical, plan.scale));
        let replaced = kept.is_none();
        let Some(bitmap) = kept.or_else(|| Bitmap::new(plan.logical, plan.scale)) else {
            tracing::debug!(wid = id.0, "no bitmap context for the window");
            return None;
        };
        if replaced {
            let display_scale = display.scale_factor();
            tracing::debug!(
                wid = id.0,
                logical = ?plan.logical,
                display_scale,
                scale = plan.scale.get(),
                width = plan.pixels.width,
                height = plan.pixels.height,
                bitmap_width = bitmap.size.width,
                bitmap_height = bitmap.size.height,
                "new buffer"
            );
            let mut state = self.state();
            state.table.set_bitmap(id, bitmap.clone(), Instant::now());
        }
        bitmap.buffers().follow(link);
        self.ask_for_buffers(id, &bitmap);
        Some((bitmap, replaced))
    }

    /// Ask the compositor for a window's shared buffers, if it is time to.
    fn ask_for_buffers(&self, wid: WindowId, bitmap: &Bitmap) {
        let link = bitmap.buffers().ask(Instant::now());
        if let Some(link) = link {
            let size = bitmap.size;
            self.presenter.submit(Outgoing::Request { link, wid, size });
        }
    }

    /// Bring what was drawn of a window, and compared, to the screen. Returns whether it is on its way: if not, the window
    /// waits for a buffer, and [`Library::take_news`] draws it again when there is one.
    pub(crate) fn show(&self, id: WindowId, bitmap: &Bitmap, changes: Changes) -> bool {
        // Not in the condition below, which would keep the state locked.
        let frame = self.state().table.next_frame(id);
        let Some(frame) = frame else {
            return false;
        };
        let Some(flush) = bitmap.present(changes, frame) else {
            self.ask_for_buffers(id, bitmap);
            return false;
        };
        self.presenter.submit(Outgoing::Flush(flush));
        self.state().table.count_frame(id, Instant::now());
        true
    }
}

/// `SLSCreateLayerContext`: with null out pointers (QuartzCore's probe) fail, so QuartzCore keeps its context local;
/// otherwise give the context a fresh id and no port.
///
/// Apple's call only writes its two out parameters, never reads them, and neither does this: the id is always one the
/// library made, whatever the memory held. Checked in the disassembly of Big Sur `20G1443`'s SkyLight: the arguments
/// are `int cid`, `uint32_t *context_id` (second) and `mach_port_t *port` (third), the result is an `int`; with either
/// pointer null it stores 0 through the other and returns 1000 (or its `cid` for the probe's `0x21cef90`, which this
/// replacement fails on purpose), otherwise it asks WindowServer over Mach and stores the answer. What a Mach failure
/// returns is not something the library can say.
///
/// # Safety
///
/// `context_id` and `port` must each be null or valid for a `u32` write. They are only written.
#[allow(
    unsafe_code,
    reason = "writes through the two out pointers that the C caller passes"
)]
pub unsafe fn create_layer_context(cid: u32, context_id: *mut u32, port: *mut u32) -> i32 {
    let library = library();
    if context_id.is_null() || port.is_null() {
        if !context_id.is_null() {
            // SAFETY: non-null, so valid for a write by the caller's contract.
            unsafe { context_id.write(0) };
        }
        if !port.is_null() {
            // SAFETY: non-null, so valid for a write by the caller's contract.
            unsafe { port.write(0) };
        }
        library.with_logging(|| tracing::debug!(cid, "SLSCreateLayerContext probe refused"));
        return FAILURE;
    }
    // A context id no earlier call of this process has had (0 is not one).
    let assigned = loop {
        let id = library.next_context.fetch_add(1, Ordering::Relaxed);
        if id != 0 {
            break id;
        }
    };
    // SAFETY: non-null, so valid for a write by the caller's contract; the old value is never read.
    unsafe { context_id.write(assigned) };
    // SAFETY: as above.
    unsafe { port.write(0) };
    library.with_logging(|| tracing::debug!(cid, assigned, "SLSCreateLayerContext"));
    0
}

/// `SLSSetWindowLayerContext`: read the window's `CAContext` back from now on; a context set again for a window
/// replaces the old one.
///
/// Returns 0, and [`FAILURE`] (1000) for a null context, as Apple's does. Checked in the disassembly of Big Sur
/// `20G1443`'s SkyLight: the arguments are `int cid`, `uint32_t wid` and `CAContext *context`, the result is an `int`.
/// Apple's returns 1000 for a null context (it does not detach anything), for a window id its connection does not know
/// and for a window that is not a layer-hosting one, the `mach_msg` error if sending the id to WindowServer fails, and 0
/// when it kept the context. The library asks SkyLight for the window's bounds to tell whether it knows the window. It can't
/// tell the last two failures, and answers 0 for them.
///
/// # Safety
///
/// `context` must be null or a live `CAContext`.
#[allow(
    unsafe_code,
    reason = "retains the `CAContext` that the C caller passes as a raw pointer"
)]
pub unsafe fn set_window_layer_context(cid: u32, wid: u32, context: *mut c_void) -> i32 {
    let library = library();
    // SAFETY: the caller guarantees null or a live CAContext.
    let Some(context) = (unsafe { CaContext::retain(context) }) else {
        library
            .with_logging(|| tracing::debug!(cid, wid, "SLSSetWindowLayerContext: null context"));
        return FAILURE;
    };
    set_window_context(library, ConnectionId(cid), WindowId(wid), context)
}

/// Read the window's context back from now on, unless SkyLight does not know the window.
fn set_window_context(
    library: &'static Library,
    cid: ConnectionId,
    wid: WindowId,
    context: CaContext,
) -> i32 {
    // Asked before the state is locked: SkyLight has locks of its own.
    if let Err(error) = skylight::window_bounds(cid, wid) {
        library.with_logging(|| {
            tracing::debug!(cid = cid.0, wid = wid.0, %error, "SLSSetWindowLayerContext: unknown window");
        });
        return FAILURE;
    }
    library.with_logging(|| tracing::debug!(cid = cid.0, wid = wid.0, "SLSSetWindowLayerContext"));
    let now = Instant::now();
    let previous = {
        let mut state = library.state();
        state.context_set = Some(now);
        // A window with surfaces shows the new context at the next pass.
        state.pacing.reset();
        state.table.set(cid, wid, context, now)
    };
    // A replaced context is released after the lock: deallocating one may call back into SkyLight.
    drop(previous);
    library.presenter.ensure_running(library.dispatch.clone());
    library.ensure_ticking();
    0
}

#[cfg(test)]
#[allow(unsafe_code, reason = "the tests call the two unsafe functions above")]
mod tests {
    use std::sync::mpsc;

    use euclid::size2;
    use sugarplum_models::{ContextId, OrderPlace, PixelSize, Rows, SurfaceId};
    use sugarplum_presenter::RESEND_AFTER;
    use sugarplum_presenter::test_support::{Compositor, Fake, turn};

    use super::*;
    use crate::IDLE_TICK;
    use crate::table::Bound;

    const CID: ConnectionId = ConnectionId(5);
    const WID: WindowId = WindowId(7);
    /// The windows are squares of this side, on a display with scale 1.
    const SIDE: u32 = 20;
    const SIZE: PixelSize = PixelSize::new(SIDE, SIDE);

    /// An app with one window, whose main thread is the test. The main queue does not run in a test, so nothing is drawn but
    /// by a call here: a window that is not drawn again stays as it is, however long the test waits.
    struct App {
        library: &'static Library,
        wakes: mpsc::Receiver<()>,
        context: CaContext,
        fake: Fake,
    }

    thread_local! {
        /// The side in points and the resolution of the window with a surface, as SkyLight has them.
        static SHAPE: Cell<(u32, f64)> = const { Cell::new((SIDE, 1.0)) };
    }

    impl App {
        /// An app whose window shows a square of this side.
        fn new(side: u32) -> Self {
            let fake = Fake::new();
            let (wake, wakes) = mpsc::channel();
            let geometry: Geometry = |_, _| {
                let (side, resolution) = SHAPE.get();
                let side = f64::from(side);
                Some((size2(side, side), PixelScale::new(resolution)))
            };
            let library: &'static Library = Box::leak(Box::new(Library::new(
                tracing::Dispatch::none(),
                fake.path(),
                move || {
                    let _ = wake.send(());
                },
                geometry,
            )));
            library.presenter.ensure_running(tracing::Dispatch::none());
            SHAPE.set((SIDE, 1.0));
            Self {
                library,
                wakes,
                context: CaContext::shadowed_square(f64::from(side), 0.1).unwrap(),
                fake,
            }
        }

        /// The app's window is drawn by the tick.
        fn ticked() -> Self {
            let app = Self::new(SIDE);
            let (context, now) = (app.context.clone(), Instant::now());
            app.library.state().table.set(CID, WID, context, now);
            app
        }

        /// The app's window has a surface that shows the context, whose square leaves room for its shadow.
        fn with_surface() -> Self {
            let app = Self::new(SIDE - 6);
            let sid = SurfaceId(1);
            let id = ContextId(1);
            let context = Some(app.context.clone());
            let mut state = app.library.state();
            let table = &mut state.table;
            table.add_surface(CID, WID, sid, Instant::now());
            table.set_surface_bounds(WID, sid, Self::surface());
            table.bind_surface(WID, sid, Some(Bound { id, context }));
            table.order_surface(WID, sid, OrderPlace::Above, SurfaceId::NONE);
            drop(state);
            app
        }

        fn surface() -> euclid::Rect<i32, sugarplum_models::WindowLocal> {
            euclid::Rect::from_size(size2(SIDE as i32, SIDE as i32))
        }

        /// The compositor said something: the main thread is woken, and does what it does then.
        fn hear(&self) {
            let patience = Duration::from_secs(3);
            self.wakes.recv_timeout(patience).expect("a wake");
            darwin::autorelease_pool(|| self.library.take_news());
        }

        fn tick(&self) {
            darwin::autorelease_pool(|| self.library.tick());
        }

        fn pass(&self) {
            self.library.state().pacing.begin_now(Instant::now());
            darwin::autorelease_pool(|| self.library.surface_pass());
        }

        fn interval(&self) -> Duration {
            self.library.state().pacing.interval()
        }

        /// What the window looks like now.
        fn looks(&self, detail: Detail) -> Vec<u8> {
            let size = sugarplum_models::DesktopSize::new(SIDE, SIDE);
            let bitmap = Bitmap::new(size, PixelScale::new(1.0)).unwrap();
            let surfaces = [(Self::surface(), self.context.clone())];
            let shows_surfaces = self.library.state().table.shows_surfaces();
            darwin::autorelease_pool(|| {
                if shows_surfaces {
                    bitmap.render(None, &surfaces, detail, WID);
                } else {
                    bitmap.render(Some(&self.context), &[], detail, WID);
                }
            });
            bitmap.drawn()
        }

        /// Whether the compositor shows what the window looks like now, with its shadows or without.
        fn is_shown(&self, compositor: &Compositor) -> bool {
            let details = [Detail::Fast, Detail::Full];
            details
                .map(|detail| self.looks(detail))
                .contains(&compositor.screen)
        }

        /// Attach the presenter and give the window its buffers.
        fn attach(&self) -> Compositor {
            let mut compositor = Compositor::attach(&self.fake, WID);
            self.hear();
            assert_eq!(compositor.requested(), SIZE);
            compositor.send_buffers(SIZE);
            compositor
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            self.library.presenter.stop();
        }
    }

    #[test]
    fn the_last_drawing_of_the_tick_arrives_as_soon_as_a_buffer_comes_back() {
        let _turn = turn();
        let app = App::ticked();
        let mut compositor = app.attach();
        // The first frame goes out when the buffers arrive, without a tick.
        app.hear();
        let first = compositor.announced();
        assert_eq!(first.rows, Rows::all(SIZE));
        // The compositor is slow: it has both buffers, and the window changes twice more. Then the app pauses.
        app.context.paint_square(0.3);
        app.tick();
        let second = compositor.announced();
        for gray in [0.5, 0.7] {
            app.context.paint_square(gray);
            app.tick();
        }
        compositor.hears_nothing();
        compositor.release(first, true);
        // No tick: the release alone brings the newest drawing.
        app.hear();
        let last = compositor.announced();
        assert_eq!(last.buffer, first.buffer);
        compositor.release(second, true);
        compositor.release(last, true);
        assert_eq!(compositor.screen, app.looks(Detail::Full));
        for _ in 0..2 {
            app.hear();
        }
        app.tick();
        compositor.hears_nothing();
    }

    #[test]
    fn the_last_drawing_of_the_surface_pass_arrives_as_soon_as_a_buffer_comes_back() {
        let _turn = turn();
        let app = App::with_surface();
        let mut compositor = app.attach();
        app.hear();
        let first = compositor.announced();
        app.context.paint_square(0.3);
        app.pass();
        let second = compositor.announced();
        // Both buffers are away. The window changes for the last time, and the passes back off.
        app.context.paint_square(0.5);
        for _ in 0..10 {
            app.pass();
        }
        assert_eq!(app.interval(), IDLE_TICK, "something is unfinished");
        compositor.hears_nothing();
        compositor.release(first, true);
        app.hear();
        let fast = compositor.announced();
        compositor.release(second, true);
        app.hear();
        compositor.release(fast, true);
        app.hear();
        assert_eq!(compositor.screen, app.looks(Detail::Fast));
        // The window has settled, so it is shown once more with its shadows.
        app.pass();
        let full = compositor.announced();
        compositor.release(full, true);
        app.hear();
        assert_ne!(app.looks(Detail::Full), app.looks(Detail::Fast));
        assert_eq!(compositor.screen, app.looks(Detail::Full));
        for _ in 0..10 {
            app.pass();
        }
        compositor.hears_nothing();
        assert_eq!(app.interval(), Duration::from_secs(1));
    }

    #[test]
    fn a_settled_drawing_with_shadows_that_finds_no_buffer_arrives_too() {
        let _turn = turn();
        let app = App::with_surface();
        let mut compositor = app.attach();
        app.hear();
        let first = compositor.announced();
        app.context.paint_square(0.3);
        app.pass();
        let second = compositor.announced();
        // Settled, but there is no buffer for the drawing with shadows.
        for _ in 0..10 {
            app.pass();
        }
        compositor.hears_nothing();
        compositor.release(first, true);
        app.hear();
        let full = compositor.announced();
        compositor.release(second, true);
        compositor.release(full, true);
        assert_eq!(compositor.screen, app.looks(Detail::Full));
    }

    #[test]
    fn on_a_new_connection_each_window_gets_new_buffers_and_is_shown_whole() {
        let _turn = turn();
        for app in [App::ticked(), App::with_surface()] {
            let mut old = app.attach();
            app.hear();
            old.announced();
            drop(old);
            let mut new = app.attach();
            app.hear();
            let frame = new.announced();
            assert_eq!(frame.rows, Rows::all(SIZE));
            assert_eq!(frame.frame.0, 2, "the frames are still counted");
            new.release(frame, true);
            assert!(app.is_shown(&new));
        }
    }

    #[test]
    fn buffers_that_are_refused_are_asked_for_again() {
        let _turn = turn();
        let app = App::ticked();
        let mut compositor = Compositor::attach(&app.fake, WID);
        app.hear();
        assert_eq!(compositor.requested(), SIZE);
        // The server has not heard of the window's size yet.
        compositor.refuse_buffers(SIZE);
        app.tick();
        compositor.hears_nothing();
        std::thread::sleep(RESEND_AFTER);
        app.tick();
        assert_eq!(compositor.requested(), SIZE);
        compositor.send_buffers(SIZE);
        app.hear();
        let frame = compositor.announced();
        compositor.release(frame, true);
        assert_eq!(compositor.screen, app.looks(Detail::Full));
        // A window that has buffers does not ask.
        app.hear();
        std::thread::sleep(RESEND_AFTER);
        app.tick();
        compositor.hears_nothing();
    }

    #[test]
    fn a_frame_that_is_refused_is_shown_again_whole_although_nothing_changed() {
        let _turn = turn();
        for app in [App::ticked(), App::with_surface()] {
            let surfaces = app.library.state().table.shows_surfaces();
            let draw = || if surfaces { app.pass() } else { app.tick() };
            let mut compositor = app.attach();
            app.hear();
            // The last drawing of a window with surfaces is the second one, with shadows.
            if surfaces {
                let frame = compositor.announced();
                compositor.release(frame, true);
                app.hear();
                draw();
            }
            let frame = compositor.announced();
            compositor.release(frame, false);
            app.hear();
            compositor.hears_nothing();
            std::thread::sleep(RESEND_AFTER);
            draw();
            let again = compositor.announced();
            assert_eq!(again.rows, Rows::all(SIZE));
            compositor.release(again, true);
            assert_eq!(compositor.screen, app.looks(Detail::Full));
        }
    }

    #[test]
    fn a_window_of_another_size_gets_other_buffers() {
        let _turn = turn();
        let app = App::ticked();
        let mut compositor = app.attach();
        app.hear();
        let old = compositor.announced();
        let context = CaContext::shadowed_square(30.0, 0.5).unwrap();
        let replaced = app
            .library
            .state()
            .table
            .set(CID, WID, context, Instant::now());
        drop(replaced);
        app.tick();
        let size = PixelSize::new(30, 30);
        assert_eq!(compositor.requested(), size);
        // What the server says of the old buffers does not matter any more.
        compositor.release(old, false);
        app.hear();
        compositor.hears_nothing();
        compositor.send_buffers(size);
        app.hear();
        assert_eq!(compositor.announced().rows, Rows::all(size));
    }

    #[test]
    fn a_window_whose_frame_was_dropped_is_shown_again_without_a_change_or_a_tick() {
        let _turn = turn();
        for app in [App::ticked(), App::with_surface()] {
            let mut compositor = app.attach();
            app.hear();
            let frame = compositor.announced();
            compositor.release(frame, true);
            app.hear();
            // The window got another size and its old one again. The app did not look in between, and draws nothing any more.
            compositor.drop_buffers();
            app.hear();
            assert_eq!(compositor.requested(), SIZE);
            compositor.hears_nothing();
            compositor.send_buffers(SIZE);
            app.hear();
            let again = compositor.announced();
            assert_eq!(again.rows, Rows::all(SIZE));
            compositor.release(again, true);
            assert!(app.is_shown(&compositor));
            app.hear();
            compositor.hears_nothing();
        }
    }

    #[test]
    fn buffers_that_are_refused_while_the_window_has_another_size_are_asked_for_again() {
        let _turn = turn();
        for app in [App::ticked(), App::with_surface()] {
            let surfaces = app.library.state().table.shows_surfaces();
            let mut compositor = app.attach();
            app.hear();
            let frame = compositor.announced();
            compositor.release(frame, true);
            app.hear();
            compositor.drop_buffers();
            app.hear();
            assert_eq!(compositor.requested(), SIZE);
            compositor.refuse_buffers(SIZE);
            // The window has its old size again now, and nobody says so.
            std::thread::sleep(RESEND_AFTER);
            if surfaces {
                app.pass()
            } else {
                app.tick()
            };
            assert_eq!(compositor.requested(), SIZE);
            compositor.send_buffers(SIZE);
            app.hear();
            let again = compositor.announced();
            compositor.release(again, true);
            assert!(app.is_shown(&compositor));
        }
    }

    #[test]
    fn a_window_that_has_its_old_size_again_when_the_answers_come_is_shown() {
        let _turn = turn();
        // Another size, and another resolution.
        for (side, resolution) in [(30, 1.0), (SIDE, 2.0)] {
            let app = App::with_surface();
            let mut compositor = Compositor::attach(&app.fake, WID);
            app.hear();
            assert_eq!(compositor.requested(), SIZE);
            SHAPE.set((side, resolution));
            app.pass();
            let other = compositor.requested();
            assert_ne!(other, SIZE);
            SHAPE.set((SIDE, 1.0));
            app.pass();
            assert_eq!(compositor.requested(), SIZE);
            // The server had the same sizes in the same order. When it read the last question it had not heard of the last one.
            compositor.send_buffers(SIZE);
            app.hear();
            compositor.drop_buffers();
            app.hear();
            compositor.send_buffers(other);
            compositor.refuse_buffers(SIZE);
            app.hear();
            compositor.drop_buffers();
            app.hear();
            assert_eq!(compositor.requested_after_lost_frames(), SIZE);
            compositor.send_buffers(SIZE);
            app.hear();
            let frame = compositor.announced();
            assert_eq!(frame.rows, Rows::all(SIZE));
            compositor.release(frame, true);
            app.hear();
            assert!(app.is_shown(&compositor));
        }
    }

    #[test]
    fn a_window_that_is_gone_is_forgotten_at_once() {
        let _turn = turn();
        for app in [App::ticked(), App::with_surface()] {
            let mut compositor = app.attach();
            app.hear();
            compositor.announced();
            compositor.drop_window();
            // No tick and no pass: there may never be one again.
            app.hear();
            assert!(app.library.state().table.is_empty());
            compositor.hears_nothing();
        }
    }

    #[test]
    fn the_probe_fails_and_a_real_call_always_gets_a_fresh_id_and_no_port() {
        let null = std::ptr::null_mut;
        // SAFETY: null pointers are allowed by the contract.
        let probe = unsafe { create_layer_context(0x21c_ef90, null(), null()) };
        assert_eq!(probe, FAILURE);
        // One null pointer: the other is zeroed and the call fails, as Apple's does.
        let mut id = 9u32;
        // SAFETY: a pointer to a local, and null.
        let half = unsafe { create_layer_context(5, &raw mut id, null()) };
        assert_eq!((half, id), (FAILURE, 0));
        let (mut first, mut port) = (0u32, 7u32);
        // SAFETY: pointers to locals.
        let made = unsafe { create_layer_context(5, &raw mut first, &raw mut port) };
        assert_eq!((made, port), (0, 0));
        assert_ne!(first, 0);
        // The id the caller's memory held is not read and not kept, whatever it was; two calls never give one id.
        let brought = first + 100;
        let (mut mine, mut other) = (brought, 7u32);
        // SAFETY: pointers to locals.
        let fresh = unsafe { create_layer_context(5, &raw mut mine, &raw mut other) };
        assert_eq!(fresh, 0);
        assert_ne!(mine, brought, "an id the caller brought is not kept");
        assert_ne!(mine, first);
        assert_ne!(mine, 0);
    }

    #[test]
    fn a_null_context_is_refused_with_1000_and_changes_nothing() {
        // Before: the replacement answered 0 for a null context, where Apple's answers 1000.
        // SAFETY: null is allowed by the contract.
        let unset = unsafe { set_window_layer_context(5, 123, std::ptr::null_mut()) };
        assert_eq!(unset, FAILURE);
        assert!(library().state().table.is_empty());
    }

    #[test]
    fn a_window_that_skylight_does_not_know_is_refused_with_1000_and_changes_nothing() {
        // No connection of this process has a window.
        let context = CaContext::shadowed_square(20.0, 1.0).expect("a context");
        let unset = set_window_context(library(), ConnectionId(5), WindowId(123), context);
        assert_eq!(unset, FAILURE);
        assert!(library().state().table.is_empty());
    }
}
