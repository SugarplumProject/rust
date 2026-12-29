//! The windows that have a layer context: which are drawn now, and what WindowServer is told of a drawing.
//!
//! A window is drawn whole into a bitmap of its own, and only the rows that differ from its last frame go to WindowServer
//! ([`sugarplum_presenter::buffers`]). It is drawn if there is a buffer to give the frame in, so that a window that changes
//! faster than WindowServer takes its frames is not drawn for nothing: once a buffer comes, one drawing shows everything since.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use rustc_hash::FxHashSet;
use sugarplum_models::{ContextId, FrameNumber, PixelScale, PixelSize, Rows, Stride, WindowId};
use sugarplum_presenter::buffers::{Difference, LinkId, WindowBuffers};
use sugarplum_presenter::outbox::Outgoing;
use sugarplum_presenter::presenter::{LayerContext, News};
use sugarplum_sys::shm::Pixels;

use crate::pace::Pace;

/// Draws layer contexts.
pub(crate) trait Draw {
    /// Draw a context into blank pixels. `None` if there is nothing to draw: no app has committed the context yet, or its app is
    /// gone.
    fn draw(
        &mut self,
        context: ContextId,
        pixels: &Pixels,
        size: PixelSize,
        scale: PixelScale,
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
    contents: LayerContext,
    bitmap: Pixels,
    buffers: WindowBuffers,
    pace: Pace,
    /// The last frame.
    frame: FrameNumber,
    /// How many pairs of buffers it has had.
    generation: u32,
}

impl Window {
    fn new(contents: LayerContext) -> Self {
        let size = contents.size;
        Self {
            contents,
            bitmap: Pixels::new(Rows::all(size).bytes(Stride::packed(size.width)).end),
            buffers: WindowBuffers::new(size),
            pace: Pace::new(),
            frame: FrameNumber::default(),
            generation: 0,
        }
    }

    /// Draw the window, and return the frame to announce if it is another one than the last.
    fn draw(&mut self, now: Instant, renderer: &mut impl Draw) -> Option<Outgoing> {
        let LayerContext {
            wid,
            context,
            size,
            scale,
        } = self.contents;
        self.bitmap.clear();
        let Some(Drawing { next }) = renderer.draw(context, &self.bitmap, size, scale) else {
            // Its last frame stays. The first commit of the context brings the window back here.
            tracing::debug!(wid = wid.0, context = context.0, "no such layer context");
            self.pace.drawn(now, None);
            return None;
        };
        self.pace.drawn(now, next);
        let Difference::Changed(changes) = self.buffers.compare(&self.bitmap, now) else {
            return None;
        };
        self.frame = self.frame.next();
        let flush = self.buffers.present(&self.bitmap, changes, self.frame);
        flush.map(Outgoing::Flush)
    }
}

/// Every window that WindowServer said has a layer context.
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
        for contents in news.contexts {
            self.fill(contents);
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

    /// WindowServer said what fills a window.
    fn fill(&mut self, contents: LayerContext) {
        tracing::debug!(
            wid = contents.wid.0,
            context = contents.context.0,
            width = contents.size.width,
            height = contents.size.height,
            scale = contents.scale.get(),
            "window has a layer context"
        );
        let same_size = |window: &&mut Window| window.contents.size == contents.size;
        if let Some(window) = self.windows.get_mut(&contents.wid).filter(same_size) {
            window.contents = contents;
            window.pace.want();
        } else {
            self.windows.insert(contents.wid, Window::new(contents));
        }
    }

    /// These contexts were committed.
    pub(crate) fn committed(&mut self, contexts: &FxHashSet<ContextId>) {
        for window in self.windows.values_mut() {
            if contexts.contains(&window.contents.context) {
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
            let size = window.contents.size;
            if size.is_empty() {
                continue;
            }
            window.buffers.follow(self.link);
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

    use sugarplum_ipc::ServerMessage;
    use sugarplum_models::BufferId;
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
        colors: BTreeMap<ContextId, u8>,
        next: Option<Duration>,
        drawn: Vec<ContextId>,
    }

    impl Draw for Contexts {
        fn draw(
            &mut self,
            context: ContextId,
            pixels: &Pixels,
            _: PixelSize,
            _: PixelScale,
        ) -> Option<Drawing> {
            let color = *self.colors.get(&context)?;
            self.drawn.push(context);
            pixels.paint(0..pixels.len(), color);
            Some(Drawing { next: self.next })
        }
    }

    fn contents(wid: u32, context: u32, size: PixelSize) -> LayerContext {
        LayerContext {
            wid: WindowId(wid),
            context: ContextId(context),
            size,
            scale: PixelScale::new(1.0),
        }
    }

    /// The windows, what draws them, and the time.
    struct Session {
        windows: Windows,
        contexts: Contexts,
        now: Instant,
    }

    impl Session {
        /// A session that was just attached, with these windows.
        fn new(windows: &[LayerContext]) -> Self {
            let mut session = Self {
                windows: Windows::default(),
                contexts: Contexts::default(),
                now: Instant::now(),
            };
            session.hear(News {
                attached: true,
                contexts: windows.to_vec(),
                ..News::default()
            });
            session
        }

        fn hear(&mut self, news: News) {
            self.windows.hear(LINK, &[], news, self.now);
        }

        fn commit(&mut self, context: u32, color: u8) {
            self.contexts.colors.insert(ContextId(context), color);
            let commits = [ContextId(context)].into_iter().collect();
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
            let sugarplum_ipc::ClientMessage::Flush {
                wid, buffer, frame, ..
            } = flush.message()
            else {
                panic!("a frame");
            };
            let released = ServerMessage::BufferReleased {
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

        /// Give a window a pair of buffers. Returns the memory of the first.
        fn give_pair(&mut self, wid: u32, first: u64, size: PixelSize) -> File {
            let stride = Stride::packed(size.width);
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
        session.contexts.next = Some(Duration::ZERO);
        session.commit(1, 1);
        let (sent, next) = session.draw();
        assert_eq!(next, Some(FRAME));
        session.release(&sent, true);
        session.now += FRAME;
        session.contexts.next = Some(100 * MS);
        assert_eq!(session.draw().1, Some(100 * MS));
        session.now += 100 * MS;
        session.contexts.next = None;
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
        let dropped = ServerMessage::BuffersDropped {
            wid: WindowId(5),
            buffers: [BufferId(1), BufferId(2)],
        };
        session.hear(News {
            dropped: Dropped::read(LINK, &dropped).into_iter().collect(),
            contexts: vec![contents(5, 1, larger)],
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
            contexts: vec![contents(5, 2, larger)],
            ..News::default()
        });
        assert!(matches!(session.draw().0[..], [Outgoing::Flush(_)]));

        session.hear(News {
            contexts: vec![contents(5, 2, PixelSize::zero())],
            ..News::default()
        });
        session.commit(2, 3);
        let (sent, next) = session.draw();
        assert!(sent.is_empty());
        assert_eq!(next, None);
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
            contexts: vec![contents(7, 1, SIZE)],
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
