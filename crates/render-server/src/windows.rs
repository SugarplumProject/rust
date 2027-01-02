//! The windows that show layer contexts: which are drawn now, and what WindowServer is told of a drawing.
//!
//! A window is drawn whole into a bitmap of its own, and only the rows that differ from its last frame go to WindowServer
//! ([`sugarplum_presenter::buffers`]). It is drawn if there is a buffer to give the frame in, so that a window that changes
//! faster than WindowServer takes its frames is not drawn for nothing: once a buffer comes, one drawing shows everything since.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use euclid::Box2D;
use rustc_hash::FxHashSet;
use sugarplum_models::{
    ContextArea, FrameNumber, LayerContextId, Pixel, PixelBox, PixelScale, PixelSize, RowBytes,
    Rows, ShownContext, WindowId, WindowLayers,
};
use sugarplum_presenter::buffers::{Difference, LinkId, WindowBuffers};
use sugarplum_presenter::outbox::Outgoing;
use sugarplum_presenter::presenter::News;
use sugarplum_sys::shm::Pixels;

use crate::pace::Pace;

/// Draws layer contexts.
pub(crate) trait Draw {
    /// Draw the part of a context that is in `area` over what is in the pixels. `None` if there is nothing to draw: no app has
    /// committed the context yet, or its app is gone.
    fn draw(
        &mut self,
        context: LayerContextId,
        pixels: &Pixels,
        size: PixelSize,
        scale: PixelScale,
        area: PixelBox,
    ) -> Option<Drawing>;
}

/// A context was drawn.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Drawing {
    /// How long after it began it has to be drawn again, if something in it moves.
    pub next: Option<Duration>,
}

/// A window to draw.
struct Window {
    /// What is drawn there, and how large.
    layers: WindowLayers,
    /// What it is drawn into first. Only a window with buffers has one: WindowServer limits those of each process, and else an
    /// app could use up this process's memory with windows that are only large.
    bitmap: Option<Pixels>,
    buffers: WindowBuffers,
    pace: Pace,
    /// The last frame.
    frame: FrameNumber,
    /// How many pairs of buffers it has had.
    generation: u32,
}

impl Window {
    fn new(layers: WindowLayers) -> Self {
        let size = layers.size;
        Self {
            layers,
            bitmap: None,
            buffers: WindowBuffers::new(size),
            pace: Pace::new(),
            frame: FrameNumber::default(),
            generation: 0,
        }
    }

    /// Start anew with another size. The last frame stays on screen until the next one.
    fn resize(&mut self, layers: WindowLayers) {
        *self = Self {
            buffers: self.buffers.resized(layers.size),
            ..Self::new(layers)
        };
    }

    /// Go on on the connection `link`, and have a bitmap exactly if there are buffers.
    fn follow(&mut self, link: LinkId) {
        self.buffers.follow(link);
        if !self.buffers.has_pair() {
            self.bitmap = None;
        } else if self.bitmap.is_none() {
            let size = self.layers.size;
            let bytes = Rows::all(size).bytes(RowBytes::packed(size.width));
            self.bitmap = Some(Pixels::new(bytes.end));
        }
    }

    /// Draw the window, and return the frame to announce if it is another one than the last.
    fn draw(&mut self, now: Instant, renderer: &mut impl Draw) -> Option<Outgoing> {
        let &WindowLayers {
            wid,
            size,
            scale,
            ref contexts,
        } = &self.layers;
        let bitmap = self.bitmap.as_ref()?;
        bitmap.clear();
        let (mut drawn, mut missing) = (false, false);
        let mut next = None;
        for &ShownContext { context, area } in contexts {
            let Some(area) = visible_part(area, size, scale) else {
                continue;
            };
            if let Some(drawing) = renderer.draw(context, bitmap, size, scale, area) {
                drawn = true;
                next = [next, drawing.next].into_iter().flatten().min();
            } else {
                missing = true;
                tracing::debug!(wid = wid.0, context = context.0, "no such layer context");
            }
        }
        self.pace.drawn(now, next);
        if missing && !drawn {
            // Its last frame stays. The first commit of a context brings the window back here.
            return None;
        }
        let Difference::Changed(changes) = self.buffers.compare(bitmap, now) else {
            return None;
        };
        self.frame = self.frame.next();
        let flush = self.buffers.present(bitmap, changes, self.frame);
        flush.map(Outgoing::Flush)
    }
}

/// The pixels of a window of `size` that a context is visible in. `None` if there are none.
fn visible_part(area: ContextArea, size: PixelSize, scale: PixelScale) -> Option<PixelBox> {
    let ContextArea::Surface(bounds) = area else {
        return Some(size.into());
    };
    // In fractional numbers, which have room for the sum of any two integers.
    let corner = bounds.origin.to_f64();
    let bounds = Box2D::new(corner, corner + bounds.size.to_f64().to_vector());
    let scaled: Box2D<f64, Pixel> = bounds.cast_unit() * scale;
    let window: PixelBox = size.into();
    let visible = scaled.round().intersection(&window.to_f64())?;
    Some(visible.to_u32())
}

/// Every window that WindowServer said shows a layer context.
#[derive(Default)]
pub(crate) struct Windows {
    windows: BTreeMap<WindowId, Window>,
    /// The connection to WindowServer.
    link: LinkId,
}

impl Windows {
    /// Take what WindowServer said on the connection `link`.
    pub(crate) fn hear(&mut self, link: LinkId, gone: &[WindowId], news: News, now: Instant) {
        self.link = link;
        if news.attached {
            // It tells of every window anew.
            self.windows.clear();
        }
        for wid in gone {
            self.windows.remove(wid);
        }
        for layers in news.layers {
            self.fill(layers);
        }
        for pair in news.pairs {
            if let Some(window) = self.windows.get_mut(&pair.wid()) {
                window.generation += 1;
                // Otherwise it would not know the connection that the pair came on.
                window.buffers.follow(link);
                window.buffers.arrive(pair, window.generation);
            }
        }
        for released in news.released {
            if let Some(window) = self.windows.get_mut(&released.wid()) {
                window.buffers.release(&released, now);
            }
        }
        for dropped in news.dropped {
            if let Some(window) = self.windows.get_mut(&dropped.wid()) {
                window.buffers.drop_pair(&dropped);
            }
        }
    }

    /// WindowServer said what a window shows.
    fn fill(&mut self, layers: WindowLayers) {
        tracing::debug!(
            wid = layers.wid.0,
            width = layers.size.width,
            height = layers.size.height,
            scale = layers.scale.get(),
            contexts = ?layers.contexts,
            "window shows layer contexts"
        );
        match self.windows.get_mut(&layers.wid) {
            Some(window) if window.layers.size == layers.size => {
                window.layers = layers;
                window.pace.want();
            }
            Some(window) => window.resize(layers),
            None => {
                self.windows.insert(layers.wid, Window::new(layers));
            }
        }
    }

    /// These contexts were committed.
    pub(crate) fn committed(&mut self, contexts: &FxHashSet<LayerContextId>) {
        for window in self.windows.values_mut() {
            let mut shown = window.layers.contexts.iter();
            if shown.any(|shown| contexts.contains(&shown.context)) {
                window.pace.want();
            }
        }
    }

    /// Draw what is due at `now`, and hand what to tell WindowServer to `submit`. Returns when to call this again if nothing
    /// happens until then.
    pub(crate) fn draw(
        &mut self,
        now: Instant,
        renderer: &mut impl Draw,
        mut submit: impl FnMut(Outgoing),
    ) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        for (&wid, window) in &mut self.windows {
            let size = window.layers.size;
            if size.is_empty() {
                continue;
            }
            window.follow(self.link);
            if let Some(link) = window.buffers.ask(now) {
                submit(Outgoing::Request { link, wid, size });
            }
            if window.buffers.owes(now) {
                window.pace.want();
            }
            // Without a buffer the window waits for WindowServer, which rings.
            let mut due = window.pace.due(now).filter(|_| window.buffers.free());
            if due.is_some_and(|at| at <= now) {
                if let Some(frame) = window.draw(now, renderer) {
                    submit(frame);
                }
                due = window.pace.due(now).filter(|_| window.buffers.free());
            }
            let look_again = window.buffers.look_again().filter(|&at| at > now);
            next = [next, due, look_again].into_iter().flatten().min();
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use euclid::{Rect, point2, size2};
    use sugarplum_ipc::render_server::{FromRenderServer, ToRenderServer};
    use sugarplum_models::{BufferId, WindowLocal};
    use sugarplum_presenter::RESEND_AFTER;
    use sugarplum_presenter::buffers::{Dropped, Pair, Released};
    use sugarplum_presenter::test_support::{memory, read};

    use super::*;
    use crate::pace::FRAME;

    const LINK: LinkId = LinkId(1);
    const SIZE: PixelSize = PixelSize::new(4, 3);
    const MS: Duration = Duration::from_millis(1);

    /// What there is in the place of Apple's server: contexts of one color each.
    #[derive(Default)]
    struct Contexts {
        colors: BTreeMap<LayerContextId, u8>,
        /// Those in which something moves.
        next: BTreeMap<LayerContextId, Duration>,
        drawn: Vec<LayerContextId>,
    }

    impl Draw for Contexts {
        fn draw(
            &mut self,
            context: LayerContextId,
            pixels: &Pixels,
            size: PixelSize,
            _: PixelScale,
            area: PixelBox,
        ) -> Option<Drawing> {
            let color = *self.colors.get(&context)?;
            self.drawn.push(context);
            for y in area.y_range() {
                let row = y as usize * RowBytes::packed(size.width).bytes();
                let columns = area.min.x as usize * 4..area.max.x as usize * 4;
                pixels.paint(row + columns.start..row + columns.end, color);
            }
            Some(Drawing {
                next: self.next.get(&context).copied(),
            })
        }
    }

    /// A window that shows these contexts.
    fn layers(wid: u32, contexts: &[ShownContext], size: PixelSize) -> WindowLayers {
        WindowLayers {
            wid: WindowId(wid),
            size,
            scale: PixelScale::new(1.0),
            contexts: contexts.to_vec(),
        }
    }

    /// A window with only a context of its own.
    fn contents(wid: u32, context: u32, size: PixelSize) -> WindowLayers {
        layers(wid, &[own(context)], size)
    }

    const fn own(context: u32) -> ShownContext {
        ShownContext {
            context: LayerContextId(context),
            area: ContextArea::Window,
        }
    }

    /// A context in a surface.
    const fn surface(context: u32, bounds: Rect<i32, WindowLocal>) -> ShownContext {
        ShownContext {
            context: LayerContextId(context),
            area: ContextArea::Surface(bounds),
        }
    }

    const fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect<i32, WindowLocal> {
        Rect::new(point2(x, y), size2(width, height))
    }

    /// The windows, what draws them, and the time.
    struct Session {
        windows: Windows,
        contexts: Contexts,
        now: Instant,
    }

    impl Session {
        /// A session that was just attached, with these windows.
        fn new(windows: &[WindowLayers]) -> Self {
            let mut session = Self {
                windows: Windows::default(),
                contexts: Contexts::default(),
                now: Instant::now(),
            };
            session.hear(News {
                attached: true,
                layers: windows.to_vec(),
                ..News::default()
            });
            session
        }

        fn hear(&mut self, news: News) {
            self.windows.hear(LINK, &[], news, self.now);
        }

        /// WindowServer says that a window shows something else.
        fn show(&mut self, layers: WindowLayers) {
            self.hear(News {
                layers: vec![layers],
                ..News::default()
            });
        }

        fn commit(&mut self, context: u32, color: u8) {
            self.contexts.colors.insert(LayerContextId(context), color);
            let commits = [LayerContextId(context)].into_iter().collect();
            self.windows.committed(&commits);
        }

        /// Draw what is due: what WindowServer is told, and how long it is until the next time.
        fn draw(&mut self) -> (Vec<Outgoing>, Option<Duration>) {
            let mut sent = Vec::new();
            let next = self
                .windows
                .draw(self.now, &mut self.contexts, |message| sent.push(message));
            (sent, next.map(|at| at - self.now))
        }

        /// Let WindowServer take the frame that was announced.
        fn release(&mut self, sent: &[Outgoing], taken: bool) {
            let [Outgoing::Flush(flush)] = sent else {
                panic!("one frame: {sent:?}");
            };
            let FromRenderServer::Flush {
                wid, buffer, frame, ..
            } = flush.message()
            else {
                panic!("a frame");
            };
            let released = ToRenderServer::BufferReleased {
                wid,
                buffer,
                frame,
                taken,
            };
            self.hear(News {
                released: Released::read(LINK, &released).into_iter().collect(),
                ..News::default()
            });
        }

        /// How often something was drawn since the last call.
        fn drawings(&mut self) -> usize {
            std::mem::take(&mut self.contexts.drawn).len()
        }

        /// WindowServer drops the pair whose first buffer is `first`.
        fn drop_pair(&mut self, wid: u32, first: u64) {
            let dropped = ToRenderServer::BuffersDropped {
                wid: WindowId(wid),
                buffers: [BufferId(first), BufferId(first + 1)],
            };
            self.hear(News {
                dropped: Dropped::read(LINK, &dropped).into_iter().collect(),
                ..News::default()
            });
        }

        /// Give a window a pair of buffers. Returns the memory of the first.
        fn give_pair(&mut self, wid: u32, first: u64, size: PixelSize) -> File {
            let stride = RowBytes::packed(size.width);
            let files = [(); 2].map(|()| memory(Rows::all(size).bytes(stride).end));
            let kept = files[0].try_clone().unwrap();
            let ids = [BufferId(first), BufferId(first + 1)];
            let descriptors = files.map(Into::into);
            let pair = Pair::map(LINK, WindowId(wid), (size, stride), ids, descriptors);
            self.hear(News {
                pairs: vec![pair.unwrap()],
                ..News::default()
            });
            kept
        }
    }

    #[test]
    fn a_window_is_drawn_once_it_has_buffers_and_then_when_its_context_is_committed() {
        let mut session = Session::new(&[contents(5, 1, SIZE), contents(6, 2, SIZE)]);
        session.commit(1, 7);
        let (sent, _) = session.draw();
        assert!(matches!(
            sent[..],
            [
                Outgoing::Request {
                    wid: WindowId(5),
                    ..
                },
                Outgoing::Request {
                    wid: WindowId(6),
                    ..
                }
            ]
        ));
        assert_eq!(session.drawings(), 0, "there is nothing to draw into");
        let file = session.give_pair(5, 1, SIZE);
        let (sent, _) = session.draw();
        assert_eq!(session.drawings(), 1);
        assert_eq!(read(&file), [7; 48]);
        session.release(&sent, true);
        // Nothing to do, and nothing of the other window's changes that.
        session.commit(2, 9);
        session.now += 1000 * MS;
        assert!(
            session
                .draw()
                .0
                .iter()
                .all(|message| message.wid() == WindowId(6))
        );
        assert_eq!(session.drawings(), 0);
        // Many commits are one drawing, which goes out only if it looks different.
        session.commit(1, 7);
        assert!(!matches!(session.draw().0[..], [Outgoing::Flush(_), ..]));
        assert_eq!(session.drawings(), 1);
        session.commit(1, 8);
        session.commit(1, 9);
        assert_eq!(session.draw().1, Some(FRAME));
        assert_eq!(session.drawings(), 0, "too soon after the last one");
        session.now += FRAME;
        let (sent, _) = session.draw();
        assert_eq!((session.drawings(), read(&file)), (1, vec![9; 48]));
        assert!(matches!(sent[0], Outgoing::Flush(_)));
    }

    #[test]
    fn a_context_that_is_not_there_yet_is_drawn_at_its_first_commit() {
        let mut session = Session::new(&[contents(5, 1, SIZE)]);
        let _ = session.draw();
        let file = session.give_pair(5, 1, SIZE);
        let (sent, next) = session.draw();
        // The pair stays without a frame, which is no reason to draw all the time.
        assert!(sent.is_empty());
        assert_eq!(next, None);
        session.now += 1000 * MS;
        session.commit(1, 7);
        let (sent, next) = session.draw();
        assert!(matches!(sent[..], [Outgoing::Flush(_)]));
        assert_eq!((read(&file), next), (vec![7; 48], None));
    }

    #[test]
    fn a_window_waits_for_a_buffer_and_is_then_drawn_once() {
        let mut session = Session::new(&[contents(5, 1, SIZE)]);
        let _ = session.draw();
        let _file = session.give_pair(5, 1, SIZE);
        session.commit(1, 1);
        let (first, _) = session.draw();
        session.now += FRAME;
        session.commit(1, 2);
        let (second, _) = session.draw();
        assert!(matches!(second[..], [Outgoing::Flush(_)]));
        assert_eq!(session.drawings(), 2);
        // Both are lent now.
        for color in 3..6 {
            session.now += FRAME;
            session.commit(1, color);
            let (sent, next) = session.draw();
            assert!(sent.is_empty());
            assert_eq!(next, None, "only WindowServer can change that");
        }
        assert_eq!(session.drawings(), 0);
        session.release(&first, true);
        assert!(matches!(session.draw().0[..], [Outgoing::Flush(_)]));
        assert_eq!(session.drawings(), 1);
    }

    #[test]
    fn an_animation_is_drawn_until_it_ends() {
        let mut session = Session::new(&[contents(5, 1, SIZE)]);
        let _ = session.draw();
        let _file = session.give_pair(5, 1, SIZE);
        session
            .contexts
            .next
            .insert(LayerContextId(1), Duration::ZERO);
        session.commit(1, 1);
        let (sent, next) = session.draw();
        assert_eq!(next, Some(FRAME));
        session.release(&sent, true);
        session.now += FRAME;
        session.contexts.next.insert(LayerContextId(1), 100 * MS);
        assert_eq!(session.draw().1, Some(100 * MS));
        session.now += 100 * MS;
        session.contexts.next.clear();
        assert_eq!(session.draw().1, None);
        assert_eq!(session.drawings(), 3);
    }

    #[test]
    fn buffers_that_do_not_come_are_asked_for_again_and_a_lost_frame_is_repeated() {
        let mut session = Session::new(&[contents(5, 1, SIZE)]);
        assert_eq!(session.draw().1, Some(RESEND_AFTER));
        session.now += RESEND_AFTER;
        assert!(matches!(session.draw().0[..], [Outgoing::Request { .. }]));
        let _file = session.give_pair(5, 1, SIZE);
        session.commit(1, 1);
        let (sent, _) = session.draw();
        session.release(&sent, false);
        let (sent, next) = session.draw();
        assert!(sent.is_empty());
        assert_eq!(next, Some(RESEND_AFTER));
        session.now += RESEND_AFTER;
        let (sent, next) = session.draw();
        assert!(matches!(sent[..], [Outgoing::Flush(_)]));
        assert_eq!(next, None);
    }

    #[test]
    fn a_new_size_starts_anew_and_a_window_without_an_extent_rests() {
        let mut session = Session::new(&[contents(5, 1, SIZE)]);
        let _ = session.draw();
        let _file = session.give_pair(5, 1, SIZE);
        session.commit(1, 1);
        let _ = session.draw();
        assert_eq!(session.drawings(), 1);
        // The compositor drops the pair with the size.
        let larger = PixelSize::new(8, 3);
        let dropped = ToRenderServer::BuffersDropped {
            wid: WindowId(5),
            buffers: [BufferId(1), BufferId(2)],
        };
        session.hear(News {
            dropped: Dropped::read(LINK, &dropped).into_iter().collect(),
            layers: vec![contents(5, 1, larger)],
            ..News::default()
        });
        let (sent, _) = session.draw();
        assert!(matches!(sent[..], [Outgoing::Request { size, .. }] if size == larger));
        let file = session.give_pair(5, 3, larger);
        assert!(matches!(session.draw().0[..], [Outgoing::Flush(_)]));
        assert_eq!(read(&file), [1; 96]);
        // Another context of the same size needs no other buffers.
        session.now += FRAME;
        session.commit(2, 2);
        session.hear(News {
            layers: vec![contents(5, 2, larger)],
            ..News::default()
        });
        assert!(matches!(session.draw().0[..], [Outgoing::Flush(_)]));

        session.hear(News {
            layers: vec![contents(5, 2, PixelSize::zero())],
            ..News::default()
        });
        session.commit(2, 3);
        let (sent, next) = session.draw();
        assert!(sent.is_empty());
        assert_eq!(next, None);
    }

    #[test]
    fn a_context_is_visible_in_the_pixels_of_its_area_that_are_in_the_window() {
        let part = |bounds, scale| {
            let area = ContextArea::Surface(bounds);
            visible_part(area, PixelSize::new(80, 60), PixelScale::new(scale))
                .map(|part| (part.min.x, part.min.y, part.max.x, part.max.y))
        };
        assert_eq!(part(rect(4, 6, 10, 5), 2.0), Some((8, 12, 28, 22)));
        assert_eq!(part(rect(-4, 20, 10, 50), 2.0), Some((0, 40, 12, 60)));
        // Neighbors meet at the same pixel.
        assert_eq!(part(rect(0, 0, 3, 1), 1.5), Some((0, 0, 5, 2)));
        assert_eq!(part(rect(3, 0, 3, 1), 1.5), Some((5, 0, 9, 2)));
        let all = rect(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
        assert_eq!(part(all, 1.0), None);
        let all = rect(-1, -1, i32::MAX, i32::MAX);
        assert_eq!(part(all, 1.0), Some((0, 0, 80, 60)));
        for nothing in [
            rect(0, 0, 0, 5),
            rect(10, 10, -5, 5),
            rect(10, 10, 5, -5),
            rect(80, 0, 5, 5),
            rect(-5, 0, 5, 5),
            rect(i32::MAX, i32::MAX, i32::MAX, i32::MAX),
        ] {
            assert_eq!(part(nothing, 1.0), None, "{nothing:?}");
        }
    }

    #[test]
    fn the_contexts_of_a_window_are_drawn_one_over_the_other_each_in_its_area() {
        let contexts = [
            own(1),
            surface(2, rect(1, 1, 9, 1)),
            surface(3, rect(3, -1, 1, 9)),
            // Nothing of these is in the window.
            surface(4, rect(0, 0, 0, 0)),
            surface(4, rect(3, 2, -3, -2)),
            surface(4, rect(4, 0, 4, 3)),
        ];
        let mut session = Session::new(&[layers(5, &contexts, SIZE)]);
        for (context, color) in [(1, 1), (2, 2), (3, 3), (4, 4)] {
            session.commit(context, color);
        }
        let _ = session.draw();
        let file = session.give_pair(5, 1, SIZE);
        assert!(matches!(session.draw().0[..], [Outgoing::Flush(_)]));
        let pixels = |file: &File| -> Vec<u8> { read(file).iter().step_by(4).copied().collect() };
        assert_eq!(pixels(&file), [1, 1, 1, 3, 1, 2, 2, 3, 1, 1, 1, 3]);
        assert_eq!(session.drawings(), 3);
    }

    #[test]
    fn a_context_that_is_not_there_does_not_keep_the_others_from_being_drawn() {
        let contexts = [own(1), surface(2, rect(0, 0, 4, 1))];
        let mut session = Session::new(&[layers(5, &contexts, SIZE)]);
        let _ = session.draw();
        let file = session.give_pair(5, 1, SIZE);
        assert!(session.draw().0.is_empty(), "neither is there");
        session.now += FRAME;
        session.commit(2, 2);
        let (sent, _) = session.draw();
        session.release(&sent, true);
        assert_eq!(read(&file), [[2; 16], [0; 16], [0; 16]].concat());
        // A commit of either brings the window back.
        for (context, color) in [(1, 1), (2, 3)] {
            session.now += FRAME;
            session.commit(context, color);
            let (sent, _) = session.draw();
            session.release(&sent, true);
        }
        assert_eq!(read(&file), [[3; 16], [1; 16], [1; 16]].concat());
        // If both go, what was drawn last stays.
        session.contexts.colors.clear();
        session.now += FRAME;
        session.show(layers(5, &contexts, SIZE));
        assert!(session.draw().0.is_empty());
    }

    #[test]
    fn a_window_is_drawn_again_when_the_first_of_its_contexts_moves() {
        let contexts = [own(1), surface(2, rect(0, 0, 4, 1)), own(3)];
        let mut session = Session::new(&[layers(5, &contexts, SIZE)]);
        for context in 1..=3 {
            session.commit(context, 1);
        }
        session.contexts.next = [(1, 300), (2, 100)]
            .map(|(context, next)| (LayerContextId(context), next * MS))
            .into();
        let _ = session.draw();
        let _file = session.give_pair(5, 1, SIZE);
        assert_eq!(session.draw().1, Some(100 * MS));
    }

    #[test]
    fn a_surface_that_comes_back_with_the_same_pixels_is_shown_again() {
        let with = [own(1), surface(2, rect(0, 0, 4, 1))];
        let mut session = Session::new(&[layers(5, &with, SIZE)]);
        session.commit(1, 1);
        session.commit(2, 2);
        let _ = session.draw();
        let file = session.give_pair(5, 1, SIZE);
        let top = |color: u8| [[color; 16], [1; 16], [1; 16]].concat();
        let shown = |session: &mut Session, contexts: &[ShownContext], file: &File, color| {
            session.now += FRAME;
            session.show(layers(5, contexts, SIZE));
            let (sent, _) = session.draw();
            assert!(matches!(sent[..], [Outgoing::Flush(_)]), "{sent:?}");
            session.release(&sent, true);
            assert_eq!(read(file), top(color));
        };
        shown(&mut session, &with, &file, 2);
        shown(&mut session, &with[..1], &file, 1);
        shown(&mut session, &with, &file, 2);

        // A window with nothing else is gone meanwhile, and its buffers with it.
        let only = [surface(2, rect(0, 0, 4, 3))];
        session.show(layers(5, &only, SIZE));
        session
            .windows
            .hear(LINK, &[WindowId(5)], News::default(), session.now);
        session.now += FRAME;
        session.show(layers(5, &only, SIZE));
        assert!(matches!(session.draw().0[..], [Outgoing::Request { .. }]));
        let file = session.give_pair(5, 3, SIZE);
        assert!(matches!(session.draw().0[..], [Outgoing::Flush(_)]));
        assert_eq!(read(&file), [2; 48]);
    }

    #[test]
    fn what_goes_away_is_gone_from_the_screen_although_nothing_is_left_to_see() {
        let shown = [own(1), surface(2, rect(0, 0, 4, 1))];
        let outside = [own(1), surface(2, rect(0, 9, 4, 1))];
        for (left, size) in [
            (&shown[..1], SIZE),
            (&outside[..], SIZE),
            // The old frame is stretched to the new size until there is another one.
            (&shown[..1], PixelSize::new(4, 4)),
        ] {
            let mut session = Session::new(&[layers(5, &shown, SIZE)]);
            let _ = session.draw();
            let mut file = session.give_pair(5, 1, SIZE);
            // The window's own context is transparent, and alone it is nothing to show yet.
            session.commit(1, 0);
            assert!(session.draw().0.is_empty());
            session.now += FRAME;
            session.commit(2, 2);
            let (sent, _) = session.draw();
            session.release(&sent, true);
            assert_eq!(read(&file), [[2; 16], [0; 16], [0; 16]].concat());
            session.now += FRAME;
            session.show(layers(5, left, size));
            if size != SIZE {
                assert!(matches!(session.draw().0[..], [Outgoing::Request { .. }]));
                file = session.give_pair(5, 3, size);
            }
            let (sent, _) = session.draw();
            session.release(&sent, true);
            assert!(read(&file).iter().all(|&byte| byte == 0));
            // It is told once.
            session.now += FRAME;
            session.commit(1, 0);
            assert!(session.draw().0.is_empty());
        }
    }

    #[test]
    fn only_a_window_with_buffers_has_a_bitmap() {
        let has_bitmap = |session: &Session| session.windows.windows[&WindowId(5)].bitmap.is_some();
        let mut session = Session::new(&[contents(5, 1, SIZE)]);
        session.commit(1, 1);
        let _ = session.draw();
        assert!(!has_bitmap(&session));
        // Buffers of another size are none.
        let _file = session.give_pair(5, 1, PixelSize::new(9, 9));
        let _ = session.draw();
        assert!(!has_bitmap(&session));
        let _file = session.give_pair(5, 3, SIZE);
        let _ = session.draw();
        assert!(has_bitmap(&session));
        session.drop_pair(5, 3);
        let _ = session.draw();
        assert!(!has_bitmap(&session));
        let _file = session.give_pair(5, 5, SIZE);
        let _ = session.draw();
        session.show(contents(5, 1, PixelSize::new(9, 9)));
        let _ = session.draw();
        assert!(!has_bitmap(&session));
    }

    #[test]
    fn a_window_whose_buffers_were_dropped_is_shown_whole_in_new_ones() {
        // The layers stay as they are, or the size changes and is the old one again before anybody looks.
        for between in [vec![], vec![PixelSize::new(8, 3), SIZE]] {
            let mut session = Session::new(&[contents(5, 1, SIZE)]);
            let _ = session.draw();
            let _file = session.give_pair(5, 1, SIZE);
            session.commit(1, 7);
            let (sent, _) = session.draw();
            session.release(&sent, true);
            session.now += FRAME;
            let dropped = ToRenderServer::BuffersDropped {
                wid: WindowId(5),
                buffers: [BufferId(1), BufferId(2)],
            };
            session.hear(News {
                dropped: Dropped::read(LINK, &dropped).into_iter().collect(),
                layers: between.iter().map(|&size| contents(5, 1, size)).collect(),
                ..News::default()
            });
            let (sent, _) = session.draw();
            assert!(matches!(sent[..], [Outgoing::Request { size, .. }] if size == SIZE));
            let file = session.give_pair(5, 3, SIZE);
            let (sent, _) = session.draw();
            let [Outgoing::Flush(flush)] = &sent[..] else {
                panic!("one frame: {sent:?}");
            };
            assert!(matches!(
                flush.message(),
                FromRenderServer::Flush { rows, buffer: BufferId(3 | 4), .. }
                    if rows == Rows::all(SIZE)
            ));
            assert_eq!(read(&file), [7; 48]);
        }
    }

    #[test]
    fn a_window_that_is_gone_is_forgotten_and_a_new_connection_starts_anew() {
        let mut session = Session::new(&[contents(5, 1, SIZE), contents(6, 1, SIZE)]);
        let _ = session.draw();
        let _files = [session.give_pair(5, 1, SIZE), session.give_pair(6, 3, SIZE)];
        session
            .windows
            .hear(LINK, &[WindowId(5)], News::default(), session.now);
        session.commit(1, 1);
        let (sent, _) = session.draw();
        assert!(matches!(sent[..], [Outgoing::Flush(_)]));
        assert_eq!(sent[0].wid(), WindowId(6));
        let news = News {
            attached: true,
            layers: vec![contents(7, 1, SIZE)],
            ..News::default()
        };
        let next = LINK.next();
        session.windows.hear(next, &[], news, session.now);
        let (sent, _) = session.draw();
        assert!(matches!(
            sent[..],
            [Outgoing::Request { link, wid: WindowId(7), .. }] if link == next
        ));
    }
}
