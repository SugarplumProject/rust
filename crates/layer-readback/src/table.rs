//! The windows whose layers are read back, and what the tick and the surface pass decide about them. No I/O and no
//! Objective-C: the context of a window (`C`) and its bitmap (`B`) are type parameters, so the rules are tested with plain
//! values.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use euclid::Rect;
use sugarplum_models::{
    ConnectionId, FrameNumber, LayerContextId, OrderPlace, SurfaceId, Surfaces, WindowId,
    WindowLocal,
};

use crate::{ACTIVE_FOR, ACTIVE_TICK, IDLE_TICK};

/// The `CAContext` that a surface shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bound<C> {
    /// Its `contextId`.
    pub id: LayerContextId,
    /// The context, once it was found.
    pub context: Option<C>,
}

/// A window whose layers are read back.
#[derive(Debug)]
pub struct Window<C, B> {
    /// The connection to ask SkyLight about the window with: the one the app added its last surface with.
    cid: ConnectionId,
    /// The app's `CAContext` for the window. A window that only has surfaces has none.
    pub context: Option<C>,
    /// The window's surfaces, and what each shows if the library can draw it.
    surfaces: Surfaces<Option<Bound<C>>>,
    /// The digest of the last drawing without shadows, of a window with surfaces.
    fast: Option<u64>,
    /// What to do if the next drawing without shadows has that digest too.
    next: Compared,
    /// The bitmap the window is drawn in, until a new context or a new size replaces it.
    pub bitmap: Option<B>,
    /// The pairs of shared buffers counted so far; only ever increases for this window.
    pairs: u32,
    /// The frames counted so far; only ever increases for this window.
    frames: FrameNumber,
    /// When the window's pixels last changed (or its context was set), which keeps the tick fast for a while.
    changed_at: Instant,
}

/// A window for the tick to draw: its id, its context and its bitmap.
pub type TickWork<C, B> = (WindowId, C, Option<B>);

/// What to do on one tick, from [`Table::begin_tick`].
#[derive(Debug)]
pub struct Begin<C, B> {
    /// Contexts of windows the compositor says are gone. The caller drops them **outside any lock**: releasing a
    /// `CAContext` may call back into SkyLight.
    pub removed: Vec<C>,
    /// The windows to draw.
    pub work: Vec<TickWork<C, B>>,
}

/// A window with surfaces to draw, from [`Table::surface_work`].
#[derive(Debug)]
pub struct SurfaceWork<C, B> {
    /// The window.
    pub wid: WindowId,
    /// The connection to ask SkyLight about it with.
    pub cid: ConnectionId,
    /// The context of the window itself, which is below its surfaces.
    pub context: Option<C>,
    /// Where each surface is, in points from the top left of the window, and its context, the lowest first.
    pub surfaces: Vec<(Rect<i32, WindowLocal>, C)>,
    /// The window's current bitmap.
    pub bitmap: Option<B>,
}

/// What a drawing without shadows of a window with surfaces says to do, from [`Table::compare`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compared {
    /// The window looks different: show this drawing.
    Changed,
    /// The window stopped changing: draw it once with its shadows.
    Settled,
    /// The window was already drawn with its shadows and has not changed since.
    Complete,
}

/// The windows by id, and whether a tick is scheduled.
#[derive(Debug)]
pub struct Table<C, B> {
    windows: BTreeMap<WindowId, Window<C, B>>,
    ticking: bool,
}

impl<C, B> Default for Table<C, B> {
    fn default() -> Self {
        Self {
            windows: BTreeMap::new(),
            ticking: false,
        }
    }
}

impl<C: Clone, B: Clone> Table<C, B> {
    /// The window `wid` now reads back `context`. A window that had a context keeps its counters and loses its bitmap, which
    /// belongs to the old context, and the shared buffers with it.
    ///
    /// Returns the replaced context, to be dropped outside any lock.
    pub fn set(&mut self, cid: ConnectionId, wid: WindowId, context: C, now: Instant) -> Option<C> {
        let window = self
            .windows
            .entry(wid)
            .or_insert_with(|| Window::new(cid, now));
        window.bitmap = None;
        window.changed_at = now;
        window.context.replace(context)
    }

    /// Whether the caller has to schedule the first tick: none is running, and a window needs one.
    pub fn start_tick(&mut self) -> bool {
        let start = !self.ticking && self.windows.values().any(Window::is_ticked);
        self.ticking |= start;
        start
    }

    /// Start a tick: forget the windows in `gone` and say which windows to draw, which are those with a context and no
    /// surface that is shown. With no such window left the tick stops (`ticking` is false, and [`Table::start_tick`] says
    /// when to start one).
    pub fn begin_tick(&mut self, gone: &[WindowId]) -> Begin<C, B> {
        let removed = self.remove(gone);
        let work = self.tick_work(|_| true);
        self.ticking = !work.is_empty();
        Begin { removed, work }
    }

    /// The windows for the tick to draw, of those whose bitmap is `wanted`. A window may have none yet.
    pub fn tick_work(&self, wanted: impl Fn(Option<&B>) -> bool) -> Vec<TickWork<C, B>> {
        let windows = self.windows.iter();
        windows
            .filter(|(_, window)| window.is_ticked() && wanted(window.bitmap.as_ref()))
            .filter_map(|(&wid, window)| {
                Some((wid, window.context.clone()?, window.bitmap.clone()))
            })
            .collect()
    }

    /// Forget the windows in `gone`. Returns their contexts, to be dropped outside any lock.
    pub fn remove(&mut self, gone: &[WindowId]) -> Vec<C> {
        gone.iter()
            .filter_map(|wid| self.windows.remove(wid))
            .flat_map(|window| {
                let bound = window.surfaces.as_slice().iter();
                let bound = bound.filter_map(|surface| surface.state.as_ref()?.context.clone());
                window
                    .context
                    .clone()
                    .into_iter()
                    .chain(bound)
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// A surface was added to the window `wid`, which may be new to the library.
    pub fn add_surface(&mut self, cid: ConnectionId, wid: WindowId, sid: SurfaceId, now: Instant) {
        let window = self
            .windows
            .entry(wid)
            .or_insert_with(|| Window::new(cid, now));
        window.cid = cid;
        window.surfaces.add(sid, None);
    }

    /// A surface was removed. Returns the context it showed, to be dropped outside any lock.
    pub fn remove_surface(&mut self, wid: WindowId, sid: SurfaceId) -> Option<C> {
        self.windows.get_mut(&wid)?.surfaces.remove(sid)??.context
    }

    /// A surface has these bounds now.
    pub fn set_surface_bounds(
        &mut self,
        wid: WindowId,
        sid: SurfaceId,
        bounds: Rect<i32, WindowLocal>,
    ) {
        let window = self.windows.get_mut(&wid);
        if let Some(surface) = window.and_then(|window| window.surfaces.get_mut(sid)) {
            surface.bounds = bounds;
        }
    }

    /// What a surface shows.
    fn surface(&mut self, wid: WindowId, sid: SurfaceId) -> Option<&mut Option<Bound<C>>> {
        let window = self.windows.get_mut(&wid)?;
        Some(&mut window.surfaces.get_mut(sid)?.state)
    }

    /// A surface shows `bound` now, or nothing the library can draw. Returns the context it showed, to be dropped outside any
    /// lock.
    pub fn bind_surface(
        &mut self,
        wid: WindowId,
        sid: SurfaceId,
        bound: Option<Bound<C>>,
    ) -> Option<C> {
        let Some(surface) = self.surface(wid, sid) else {
            return bound?.context;
        };
        std::mem::replace(surface, bound)?.context
    }

    /// The context with this `id`, which a surface was bound to, was found. Returns it if it is not needed any more, to be
    /// dropped outside any lock.
    pub fn resolve_surface(
        &mut self,
        wid: WindowId,
        sid: SurfaceId,
        id: LayerContextId,
        context: C,
    ) -> Option<C> {
        match self.surface(wid, sid) {
            Some(Some(bound)) if bound.id == id => bound.context.replace(context),
            _ => Some(context),
        }
    }

    /// A surface was ordered.
    pub fn order_surface(
        &mut self,
        wid: WindowId,
        sid: SurfaceId,
        place: OrderPlace,
        relative: SurfaceId,
    ) {
        if let Some(window) = self.windows.get_mut(&wid) {
            window.surfaces.order(sid, place, relative);
        }
    }

    /// The surfaces whose context was not found yet.
    pub fn unresolved(&self) -> Vec<(WindowId, SurfaceId, LayerContextId)> {
        self.windows
            .iter()
            .flat_map(|(&wid, window)| {
                window
                    .surfaces
                    .as_slice()
                    .iter()
                    .filter_map(move |surface| {
                        let bound = surface.state.as_ref()?;
                        bound
                            .context
                            .is_none()
                            .then_some((wid, surface.id(), bound.id))
                    })
            })
            .collect()
    }

    /// The windows with a surface that is shown, to draw.
    pub fn surface_work(&self) -> Vec<SurfaceWork<C, B>> {
        self.windows
            .iter()
            .filter(|(_, window)| window.shows_surfaces())
            .map(|(&wid, window)| SurfaceWork {
                wid,
                cid: window.cid,
                context: window.context.clone(),
                surfaces: window
                    .shown_surfaces()
                    .rev()
                    .filter_map(|(bounds, bound)| Some((bounds, bound.context.clone()?)))
                    .collect(),
                bitmap: window.bitmap.clone(),
            })
            .collect()
    }

    /// Say what to do with a drawing without shadows of `wid`, from its `digest`, and whether the compositor `misses` the last
    /// frame of the window.
    ///
    /// It is compared with the last drawing without shadows, not with the frame that is shown: that one may have shadows, and
    /// a window with any would never settle.
    pub fn compare(&mut self, wid: WindowId, digest: u64, misses: bool) -> Compared {
        let Some(window) = self.windows.get_mut(&wid) else {
            return Compared::Complete;
        };
        if window.fast.replace(digest) != Some(digest) {
            window.next = Compared::Changed;
        }
        match window.next {
            Compared::Complete if misses => Compared::Settled,
            next => next,
        }
    }

    /// What [`Table::compare`] said to draw is with the compositor. Until this is said, the next drawing that looks the same
    /// gets the same answer.
    pub fn shown(&mut self, wid: WindowId, compared: Compared) {
        if let Some(window) = self.windows.get_mut(&wid) {
            window.next = match compared {
                Compared::Changed => Compared::Settled,
                Compared::Settled | Compared::Complete => Compared::Complete,
            };
        }
    }

    /// The window `wid` is drawn in a new bitmap from now on, of which nothing was shown yet.
    pub fn set_bitmap(&mut self, wid: WindowId, bitmap: B, now: Instant) {
        if let Some(window) = self.windows.get_mut(&wid) {
            window.bitmap = Some(bitmap);
            window.next = Compared::Changed;
            window.changed_at = now;
        }
    }

    /// The window `wid` got a pair of shared buffers. Returns its bitmap, which they are for, and which of the window's pairs
    /// this is, counted from 1. `None` if there is no such window, or no bitmap yet.
    pub fn count_pair(&mut self, wid: WindowId) -> Option<(B, u32)> {
        let window = self.windows.get_mut(&wid)?;
        let bitmap = window.bitmap.clone()?;
        window.pairs = window.pairs.wrapping_add(1);
        Some((bitmap, window.pairs))
    }

    /// The bitmap of `wid`, if there is one.
    pub fn bitmap(&self, wid: WindowId) -> Option<B> {
        self.windows.get(&wid)?.bitmap.clone()
    }

    /// The number of the next frame of `wid`, if the window is still read back.
    pub fn next_frame(&self, wid: WindowId) -> Option<FrameNumber> {
        Some(self.windows.get(&wid)?.frames.next())
    }

    /// The [next frame](Self::next_frame) of `wid` was presented, so the window's pixels changed.
    pub fn count_frame(&mut self, wid: WindowId, now: Instant) {
        if let Some(window) = self.windows.get_mut(&wid) {
            window.frames = window.frames.next();
            window.changed_at = now;
        }
    }
}

impl<C, B> Table<C, B> {
    /// Whether no window is read back.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }

    /// Whether any window has a surface that is shown.
    #[must_use]
    pub fn shows_surfaces(&self) -> bool {
        self.windows.values().any(Window::shows_surfaces)
    }

    /// Whether any window with a surface that is shown has a bitmap that is `wanted`. A window may have none yet.
    pub fn any_with_surfaces(&self, wanted: impl Fn(Option<&B>) -> bool) -> bool {
        let mut windows = self.windows.values();
        windows.any(|window| window.shows_surfaces() && wanted(window.bitmap.as_ref()))
    }

    /// The window `wid`, if it is read back.
    #[must_use]
    pub fn get(&self, wid: WindowId) -> Option<&Window<C, B>> {
        self.windows.get(&wid)
    }

    /// Whether a tick is scheduled.
    #[must_use]
    pub const fn ticking(&self) -> bool {
        self.ticking
    }

    /// How long until the next tick: [`ACTIVE_TICK`] if the pixels of any window that the tick draws changed in the last
    /// [`ACTIVE_FOR`], otherwise [`IDLE_TICK`].
    #[must_use]
    pub fn next_delay(&self, now: Instant) -> Duration {
        if self
            .windows
            .values()
            .filter(|window| window.is_ticked())
            .any(|window| now.saturating_duration_since(window.changed_at) < ACTIVE_FOR)
        {
            ACTIVE_TICK
        } else {
            IDLE_TICK
        }
    }
}

impl<C, B> Window<C, B> {
    fn new(cid: ConnectionId, now: Instant) -> Self {
        Self {
            cid,
            context: None,
            surfaces: Surfaces::default(),
            fast: None,
            next: Compared::Changed,
            bitmap: None,
            pairs: 0,
            frames: FrameNumber(0),
            changed_at: now,
        }
    }

    /// The surfaces that are ordered in and bound to a context, the topmost first.
    fn shown_surfaces(
        &self,
    ) -> impl DoubleEndedIterator<Item = (Rect<i32, WindowLocal>, &Bound<C>)> {
        let surfaces = self.surfaces.as_slice().iter();
        surfaces
            .filter(|surface| surface.is_ordered_in())
            .filter_map(|surface| Some((surface.bounds, surface.state.as_ref()?)))
    }

    /// Whether a surface is shown, so that the surface pass draws the window and not the tick.
    fn shows_surfaces(&self) -> bool {
        self.shown_surfaces().next().is_some()
    }

    /// Whether the tick draws the window.
    fn is_ticked(&self) -> bool {
        self.context.is_some() && !self.shows_surfaces()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestTable = Table<&'static str, u8>;

    const CID: ConnectionId = ConnectionId(5);
    const WID: WindowId = WindowId(7);

    #[test]
    fn pairs_and_frames_only_increase_across_new_contexts_and_bitmaps() {
        let t0 = Instant::now();
        let mut table = TestTable::default();
        table.set(CID, WID, "first", t0);
        assert_eq!(table.count_pair(WID), None, "there is no bitmap for it yet");
        table.set_bitmap(WID, 1, t0);
        assert_eq!(table.count_pair(WID), Some((1, 1)));
        assert_eq!(table.next_frame(WID), Some(FrameNumber(1)));
        table.count_frame(WID, t0);
        assert_eq!(table.next_frame(WID), Some(FrameNumber(2)));
        // The app sets another context for the same window: the bitmap goes, the counters stay.
        assert_eq!(table.set(CID, WID, "second", t0), Some("first"));
        assert_eq!(table.bitmap(WID), None);
        table.set_bitmap(WID, 2, t0);
        assert_eq!(table.count_pair(WID), Some((2, 2)));
        assert_eq!(table.next_frame(WID), Some(FrameNumber(2)));
        assert_eq!(table.next_frame(WindowId(99)), None);
    }

    #[test]
    fn a_window_the_compositor_says_is_gone_is_dropped_and_the_tick_stops_with_the_last_window() {
        let t0 = Instant::now();
        let mut table = TestTable::default();
        table.set(CID, WindowId(1), "one", t0);
        assert!(table.start_tick(), "the first window starts the tick");
        table.set(CID, WindowId(2), "two", t0);
        assert!(!table.start_tick());
        // Window 1 is gone: its context comes back to be dropped outside the lock, and nothing is drawn for it.
        let begin = table.begin_tick(&[WindowId(1), WindowId(99)]);
        assert_eq!(begin.removed, ["one"]);
        assert_eq!(
            begin.work.iter().map(|work| work.0).collect::<Vec<_>>(),
            [WindowId(2)]
        );
        assert!(table.ticking());
        assert_eq!(table.next_frame(WindowId(1)), None);
        // The last window goes: the tick stops, and the next context starts one again.
        let begin = table.begin_tick(&[WindowId(2)]);
        assert_eq!(begin.removed, ["two"]);
        assert!(begin.work.is_empty());
        assert!(table.is_empty());
        assert!(!table.ticking());
        table.set(CID, WindowId(3), "three", t0);
        assert!(table.start_tick());
        assert!(table.ticking());
    }

    #[test]
    fn a_gone_window_that_comes_back_starts_from_nothing() {
        // `WindowGone` forgets the counters too; a window id the compositor reuses is a new window.
        let t0 = Instant::now();
        let mut table = TestTable::default();
        table.set(CID, WID, "old", t0);
        table.count_frame(WID, t0);
        table.begin_tick(&[WID]);
        table.set(CID, WID, "new", t0);
        assert_eq!(table.next_frame(WID), Some(FrameNumber(1)));
    }

    #[test]
    fn the_tick_is_fast_for_a_second_after_a_change_and_slow_otherwise() {
        let t0 = Instant::now();
        let mut table = TestTable::default();
        // No window: nothing is changing.
        assert_eq!(table.next_delay(t0), IDLE_TICK);
        table.set(CID, WID, "context", t0);
        // A new context counts as a change.
        assert_eq!(table.next_delay(t0), ACTIVE_TICK);
        assert_eq!(
            table.next_delay(t0 + ACTIVE_FOR - Duration::from_millis(1)),
            ACTIVE_TICK
        );
        assert_eq!(table.next_delay(t0 + ACTIVE_FOR), IDLE_TICK);
        // A frame extends it.
        table.count_frame(WID, t0 + Duration::from_secs(2));
        assert_eq!(
            table.next_delay(t0 + Duration::from_secs(2) + ACTIVE_FOR / 2),
            ACTIVE_TICK
        );
        assert_eq!(table.next_delay(t0 + Duration::from_secs(3)), IDLE_TICK);
        // One busy window among idle ones is enough.
        table.set(CID, WindowId(8), "other", t0 + Duration::from_secs(3));
        assert_eq!(table.next_delay(t0 + Duration::from_secs(3)), ACTIVE_TICK);
    }

    /// Add a surface that shows the context `context`, with this number and side, on top of the others.
    fn show(table: &mut TestTable, sid: u32, side: i32, context: Option<&'static str>) {
        let (sid, id) = (SurfaceId(sid), LayerContextId(sid));
        table.add_surface(CID, WID, sid, Instant::now());
        table.set_surface_bounds(WID, sid, bounds(side));
        table.bind_surface(WID, sid, Some(Bound { id, context }));
        table.order_surface(WID, sid, OrderPlace::Above, SurfaceId::NONE);
    }

    fn bounds(side: i32) -> Rect<i32, WindowLocal> {
        Rect::from_size(euclid::size2(side, side))
    }

    #[test]
    fn a_window_is_drawn_by_the_surface_pass_while_a_surface_is_shown_and_by_the_tick_otherwise() {
        let mut table = TestTable::default();
        // An empty surface and one that shows something else leave the window to the tick.
        table.set(CID, WID, "window", Instant::now());
        table.add_surface(CID, WID, SurfaceId(1), Instant::now());
        table.order_surface(WID, SurfaceId(1), OrderPlace::Above, SurfaceId::NONE);
        assert!(!table.shows_surfaces() && table.start_tick());
        assert_eq!(table.begin_tick(&[]).work.len(), 1);
        assert!(table.surface_work().is_empty());

        show(&mut table, 2, 20, Some("low"));
        show(&mut table, 3, 30, Some("high"));
        assert!(table.begin_tick(&[]).work.is_empty() && !table.start_tick());
        let work = table.surface_work();
        assert_eq!((work[0].wid, work[0].cid), (WID, CID));
        assert_eq!(work[0].context, Some("window"));
        assert_eq!(
            work[0].surfaces,
            [(bounds(20), "low"), (bounds(30), "high")]
        );

        // Ordered out, and unbound: the window goes back to the tick.
        table.order_surface(WID, SurfaceId(2), OrderPlace::Out, SurfaceId::NONE);
        assert_eq!(table.surface_work()[0].surfaces, [(bounds(30), "high")]);
        assert_eq!(table.bind_surface(WID, SurfaceId(3), None), Some("high"));
        assert!(!table.shows_surfaces() && table.start_tick());
    }

    #[test]
    fn a_context_that_is_found_later_is_drawn_from_then_on() {
        let mut table = TestTable::default();
        show(&mut table, 1, 10, None);
        assert_eq!(table.unresolved(), [(WID, SurfaceId(1), LayerContextId(1))]);
        assert!(table.shows_surfaces() && table.surface_work()[0].surfaces.is_empty());
        let mut resolve =
            |id, context| table.resolve_surface(WID, SurfaceId(1), LayerContextId(id), context);
        // The surface was bound to another context in the meantime.
        assert_eq!(resolve(2, "other"), Some("other"));
        assert_eq!(resolve(1, "found"), None);
        assert!(table.unresolved().is_empty());
        assert_eq!(table.surface_work()[0].surfaces, [(bounds(10), "found")]);
        assert_eq!(table.remove_surface(WID, SurfaceId(1)), Some("found"));
        let late = table.resolve_surface(WID, SurfaceId(1), LayerContextId(1), "late");
        assert_eq!(late, Some("late"));
    }

    #[test]
    fn a_gone_window_gives_back_the_contexts_of_its_surfaces() {
        let mut table = TestTable::default();
        table.set(CID, WID, "window", Instant::now());
        show(&mut table, 1, 10, Some("one"));
        show(&mut table, 2, 10, None);
        assert_eq!(table.remove(&[WID]), ["window", "one"]);
        assert!(table.is_empty());
    }

    #[test]
    fn a_window_that_stops_changing_is_drawn_with_its_shadows_once() {
        use Compared::{Changed, Complete, Settled};
        let mut table = TestTable::default();
        show(&mut table, 1, 10, Some("one"));
        let show = |table: &mut TestTable, digest| {
            let compared = table.compare(WID, digest, false);
            table.shown(WID, compared);
            compared
        };
        let compared = [1, 2, 2, 2, 3, 3].map(|digest| show(&mut table, digest));
        assert_eq!(
            compared,
            [Changed, Changed, Settled, Complete, Changed, Settled]
        );
        // The compositor lost the last frame, which had shadows.
        assert_eq!(table.compare(WID, 3, true), Settled);
        assert_eq!(table.compare(WID, 3, false), Complete);
        // A new bitmap has nothing in it yet.
        table.set_bitmap(WID, 1, Instant::now());
        assert_eq!(table.compare(WID, 3, false), Changed);
    }

    #[test]
    fn a_drawing_that_could_not_be_shown_is_drawn_again() {
        use Compared::{Changed, Complete, Settled};
        let mut table = TestTable::default();
        show(&mut table, 1, 10, Some("one"));
        for _ in 0..2 {
            assert_eq!(table.compare(WID, 1, false), Changed);
        }
        table.shown(WID, Changed);
        for _ in 0..2 {
            assert_eq!(table.compare(WID, 1, false), Settled);
        }
        table.shown(WID, Settled);
        assert_eq!(table.compare(WID, 1, false), Complete);
    }

    #[test]
    fn work_can_be_chosen_by_the_bitmap() {
        let mut table = TestTable::default();
        for wid in [7, 8] {
            table.set(CID, WindowId(wid), "ticked", Instant::now());
            table.set_bitmap(WindowId(wid), wid as u8, Instant::now());
        }
        let wanted = |bitmap: Option<&u8>| bitmap == Some(&7);
        let work = table.tick_work(wanted);
        assert_eq!(work, [(WID, "ticked", Some(7))]);
        assert!(!table.any_with_surfaces(wanted));
        show(&mut table, 1, 10, Some("one"));
        assert!(table.tick_work(wanted).is_empty());
        assert!(table.any_with_surfaces(wanted));
        assert!(!table.any_with_surfaces(|bitmap| bitmap == Some(&8)));
    }
}
