//! The shared buffers of a window: which of them may be written to, which rows of a frame each still needs, and what the
//! compositor is told of a frame.
//!
//! # Who has a buffer
//!
//! WindowServer makes two buffers for a window and may read one from the moment a frame in it is presented until it says that
//! it does not any more. The types keep this process from writing meanwhile: only a `Free` buffer can be written to, and
//! presenting it turns it into a `Lent` one, which can only be compared with. A [`Flush`] is made nowhere else, so a buffer
//! that is announced is always lent, and only the [`Released`] that names its frame makes it free again.
//!
//! # Which rows
//!
//! A buffer that is presented always has the whole frame, so each one knows the rows in which it is behind the newest
//! frame, and gets those as well as the ones that changed. The compositor keeps a copy of its own and is only told of the rows
//! that changed since the newest frame. If it did not take a frame, the next one names every row.
//!
//! # A frame that has no buffer
//!
//! Both buffers can be with the compositor, or the window has none yet. The drawing then waits in the window's bitmap
//! until a buffer comes ([`WindowBuffers::owes`]), and a newer drawing takes its place.
//!
//! # A pair that the compositor dropped
//!
//! The compositor drops a pair together with what it had of the window, also if the window has its old size again before this
//! process looks. It says so ([`Dropped`]), and is then asked for a new pair, which starts with a whole frame.

use std::io;
use std::os::fd::OwnedFd;
use std::time::Instant;

use sugarplum_ipc::render_server::{BUFFERS_PER_WINDOW, FromRenderServer, ToRenderServer};
use sugarplum_models::{BufferId, FrameNumber, PixelSize, RowBytes, Rows, WindowId};
use sugarplum_sys::shm::{Pixels, SharedPixels};

use crate::RESEND_AFTER;

/// One connection to the compositor. A buffer is only good on the one it came on, and another one can have the same ids.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkId(pub u64);

impl LinkId {
    /// The connection after this one.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

/// A buffer of a window.
struct Buffer {
    id: BufferId,
    memory: SharedPixels,
    /// The rows that are not those of the newest frame.
    stale: Rows,
}

/// A buffer that the compositor does not read.
struct Free(Buffer);

impl Free {
    /// Write a frame, of which `changed` rows differ from the newest one, and give the buffer to the compositor.
    fn lend(self, drawing: &Pixels, changed: Rows, stride: RowBytes, frame: FrameNumber) -> Lent {
        let Self(mut buffer) = self;
        let behind = buffer.stale.union(changed);
        buffer.memory.copy_from(drawing, behind.bytes(stride));
        buffer.stale = Rows::NONE;
        Lent { buffer, frame }
    }
}

/// A buffer that the compositor may be reading, and the frame in it.
struct Lent {
    buffer: Buffer,
    frame: FrameNumber,
}

impl Lent {
    /// The buffer is free again if this is what the compositor released.
    fn give_back(self, released: &Released) -> Result<Free, Self> {
        if (self.buffer.id, self.frame) == (released.buffer, released.frame) {
            Ok(Free(self.buffer))
        } else {
            Err(self)
        }
    }
}

/// The compositor does not read a buffer any more.
#[derive(Debug)]
pub struct Released {
    link: LinkId,
    wid: WindowId,
    buffer: BufferId,
    frame: FrameNumber,
    taken: bool,
}

impl Released {
    /// What a message on the connection `link` releases, if it does.
    #[must_use]
    pub const fn read(link: LinkId, message: &ToRenderServer) -> Option<Self> {
        match *message {
            ToRenderServer::BufferReleased {
                wid,
                buffer,
                frame,
                taken,
            } => Some(Self {
                link,
                wid,
                buffer,
                frame,
                taken,
            }),
            _ => None,
        }
    }

    /// The window whose buffer it is.
    #[must_use]
    pub const fn wid(&self) -> WindowId {
        self.wid
    }
}

/// The compositor dropped a pair of buffers, and what it had of the window.
#[derive(Debug)]
pub struct Dropped {
    link: LinkId,
    wid: WindowId,
    buffers: [BufferId; BUFFERS_PER_WINDOW],
}

impl Dropped {
    /// What a message on the connection `link` says is dropped, if it does.
    #[must_use]
    pub const fn read(link: LinkId, message: &ToRenderServer) -> Option<Self> {
        match *message {
            ToRenderServer::BuffersDropped { wid, buffers } => Some(Self { link, wid, buffers }),
            _ => None,
        }
    }

    /// The window whose buffers they were.
    #[must_use]
    pub const fn wid(&self) -> WindowId {
        self.wid
    }
}

/// A frame to announce. It is sent exactly once, on the connection its buffer came on. The compositor answers each one unless
/// it dropped the buffer, and a buffer whose frame is not announced never comes back.
#[derive(Debug)]
#[must_use = "the buffer comes back only once the frame is announced"]
pub struct Flush {
    link: LinkId,
    wid: WindowId,
    buffer: BufferId,
    frame: FrameNumber,
    rows: Rows,
    size: PixelSize,
    generation: u32,
}

impl Flush {
    /// The connection to send it on.
    #[must_use]
    pub const fn link(&self) -> LinkId {
        self.link
    }

    /// The window.
    #[must_use]
    pub const fn wid(&self) -> WindowId {
        self.wid
    }

    /// Say in the log that the frame was announced. The harness reads the line.
    pub fn log(&self) {
        tracing::debug!(
            wid = self.wid.0,
            width = self.size.width,
            height = self.size.height,
            generation = self.generation,
            frame = self.frame.0,
            buffer = %self.buffer,
            "frame presented"
        );
    }

    /// The message to send.
    #[must_use]
    pub const fn message(&self) -> FromRenderServer {
        FromRenderServer::Flush {
            wid: self.wid,
            buffer: self.buffer,
            frame: self.frame,
            rows: self.rows,
        }
    }
}

/// The two buffers that the compositor made for a window.
pub struct Pair {
    link: LinkId,
    wid: WindowId,
    ids: [BufferId; BUFFERS_PER_WINDOW],
    size: PixelSize,
    stride: RowBytes,
    free: Vec<Free>,
    lent: Vec<Lent>,
    /// The buffer with the newest frame, once there is one.
    newest: Option<BufferId>,
    /// The compositor did not take a frame: when to present the window whole again.
    repair: Option<Instant>,
    /// How many pairs the window has had with this one.
    generation: u32,
}

impl Pair {
    /// Map the buffers of a [`ToRenderServer::WindowBuffers`] that came on the connection `link`.
    ///
    /// # Errors
    ///
    /// If one cannot be mapped, or the rows are not packed.
    pub fn map(
        link: LinkId,
        wid: WindowId,
        (size, stride): (PixelSize, RowBytes),
        buffers: [BufferId; BUFFERS_PER_WINDOW],
        descriptors: [OwnedFd; BUFFERS_PER_WINDOW],
    ) -> io::Result<Self> {
        if stride != RowBytes::packed(size.width) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let whole = Rows::all(size);
        let map = |(id, descriptor)| {
            let memory = SharedPixels::map(descriptor, whole.bytes(stride).end)?;
            let stale = whole;
            Ok(Free(Buffer { id, memory, stale }))
        };
        let free = buffers.into_iter().zip(descriptors).map(map);
        Ok(Self {
            link,
            wid,
            ids: buffers,
            size,
            stride,
            free: free.collect::<io::Result<_>>()?,
            lent: Vec::with_capacity(BUFFERS_PER_WINDOW),
            newest: None,
            repair: None,
            generation: 0,
        })
    }

    /// The window the buffers are for.
    #[must_use]
    pub const fn wid(&self) -> WindowId {
        self.wid
    }

    /// The rows in which a drawing differs from the newest frame: all of them if there is none.
    fn changed_rows(&self, drawing: &Pixels) -> Rows {
        let free = self.free.iter().map(|Free(buffer)| buffer);
        let mut all = free.chain(self.lent.iter().map(|lent| &lent.buffer));
        all.find(|buffer| Some(buffer.id) == self.newest)
            .map_or(Rows::all(self.size), |newest| {
                newest.memory.changed_rows(drawing, self.stride)
            })
    }

    /// Write a frame of which these rows changed to a free buffer. `None` if there is none.
    fn lend(&mut self, drawing: &Pixels, changed: Rows, frame: FrameNumber) -> Option<Flush> {
        // The one with the newest frame needs the fewest rows. While the compositor is quick, the other is never used, and
        // takes up no memory.
        let newest = |Free(buffer): &Free| Some(buffer.id) == self.newest;
        let at = self.free.iter().position(newest).unwrap_or(0);
        let free = (at < self.free.len()).then(|| self.free.swap_remove(at))?;
        let others = self.free.iter_mut().map(|Free(buffer)| buffer);
        for other in others.chain(self.lent.iter_mut().map(|lent| &mut lent.buffer)) {
            other.stale = other.stale.union(changed);
        }
        let lent = free.lend(drawing, changed, self.stride, frame);
        let buffer = lent.buffer.id;
        self.newest = Some(buffer);
        self.lent.push(lent);
        let rows = if self.repair.take().is_some() {
            Rows::all(self.size)
        } else {
            changed
        };
        Some(Flush {
            link: self.link,
            wid: self.wid,
            buffer,
            frame,
            rows,
            size: self.size,
            generation: self.generation,
        })
    }

    /// Whether the window is to be presented whole now, because the compositor did not take a frame.
    fn to_repair(&self, now: Instant) -> bool {
        self.repair.is_some_and(|at| now >= at)
    }

    /// Take a buffer back.
    fn give_back(&mut self, released: &Released, now: Instant) {
        if released.link != self.link {
            return;
        }
        for _ in 0..self.lent.len() {
            match self.lent.remove(0).give_back(released) {
                Ok(free) => {
                    self.free.push(free);
                    if !released.taken {
                        self.repair = Some(now + RESEND_AFTER);
                    }
                }
                Err(lent) => self.lent.push(lent),
            }
        }
    }
}

/// The rows of a drawing that are to be shown, from [`WindowBuffers::compare`].
#[derive(Debug, PartialEq, Eq)]
pub struct Changes(Rows);

/// How a drawing compares with the newest frame.
#[derive(Debug, PartialEq, Eq)]
pub enum Difference {
    /// Nothing new to show.
    None,
    /// It has no pixels, and the window has shown nothing yet that it would take the place of.
    Blank,
    /// It is a frame to [present](WindowBuffers::present).
    Changed(Changes),
}

/// The buffers of a window's bitmap, or the wish for them.
pub struct WindowBuffers {
    size: PixelSize,
    link: LinkId,
    pair: Option<Pair>,
    /// When the compositor was last asked for a pair on this connection.
    asked: Option<Instant>,
    /// The last drawing is a frame that waits for a buffer.
    waits: bool,
    /// The last drawing was [blank](Difference::Blank), so nothing is missing.
    blank: bool,
    /// The window has shown a frame, in these buffers or earlier ones. Its last one stays on screen until another comes.
    shown: bool,
}

impl WindowBuffers {
    /// No buffers yet for frames of `size` pixels.
    #[must_use]
    pub fn new(size: PixelSize) -> Self {
        Self {
            size,
            link: LinkId::default(),
            pair: None,
            asked: None,
            waits: false,
            blank: false,
            shown: false,
        }
    }

    /// No buffers yet for frames of the same window in another size. The compositor stretches the last frame meanwhile.
    #[must_use]
    pub fn resized(&self, size: PixelSize) -> Self {
        Self {
            shown: self.shown,
            ..Self::new(size)
        }
    }

    /// The connection is `link` now. If it is another one than before, the buffers and the question went with the old one.
    pub fn follow(&mut self, link: LinkId) {
        if self.link != link {
            self.link = link;
            self.pair = None;
            self.asked = None;
        }
    }

    /// The connection to ask the compositor for a pair on, if it is time to: at first, and again [`RESEND_AFTER`] the last
    /// time while there is something to show and no pair. The loss of a pair starts this anew. A refusal needs no more than
    /// that: the compositor may not have heard of the window's new size yet.
    pub fn ask(&mut self, now: Instant) -> Option<LinkId> {
        let due = self
            .asked
            .is_none_or(|at| !self.blank && now.duration_since(at) >= RESEND_AFTER);
        if self.pair.is_some() || !due {
            return None;
        }
        self.asked = Some(now);
        Some(self.link)
    }

    /// The compositor made a pair, the window's pair number `generation`. It takes the place of the one before, which the
    /// compositor has dropped, and whose frames may be lost. One of another size is for a bitmap that the window has no more,
    /// but the one before is gone all the same. One of another connection means nothing.
    pub fn arrive(&mut self, pair: Pair, generation: u32) {
        if pair.link != self.link {
            return;
        }
        if pair.size == self.size {
            self.pair = Some(Pair { generation, ..pair });
        } else {
            self.lose();
        }
    }

    /// The compositor dropped a pair. If it is this one, a new one is [asked for](Self::ask) as at first.
    pub fn drop_pair(&mut self, dropped: &Dropped) {
        let held = self.pair.as_ref();
        if held.is_some_and(|pair| (pair.link, pair.ids) == (dropped.link, dropped.buffers)) {
            self.lose();
        }
    }

    /// The pair is no good any more. Without one there is nothing to lose, and what was asked for is still to come.
    fn lose(&mut self) {
        if self.pair.take().is_some() {
            self.asked = None;
        }
    }

    /// The compositor released a buffer.
    pub fn release(&mut self, released: &Released, now: Instant) {
        if let Some(pair) = &mut self.pair {
            pair.give_back(released, now);
        }
    }

    /// Whether the compositor misses the window as it was last drawn, and there is a buffer to give it in.
    #[must_use]
    pub fn owes(&self, now: Instant) -> bool {
        !self.blank
            && self.pair.as_ref().is_some_and(|pair| {
                !pair.free.is_empty()
                    && (self.waits || pair.newest.is_none() || pair.to_repair(now))
            })
    }

    /// Whether the compositor misses the window as it was last drawn, whatever it is waiting for.
    #[cfg(test)]
    fn unfinished(&self) -> bool {
        let missing = |pair: &Pair| pair.newest.is_none() || pair.repair.is_some();
        !self.blank && (self.waits || self.pair.as_ref().is_none_or(missing))
    }

    /// Whether the window has buffers, lent or not.
    #[must_use]
    pub const fn has_pair(&self) -> bool {
        self.pair.is_some()
    }

    /// Whether there is a buffer to give a drawing in.
    #[must_use]
    pub fn free(&self) -> bool {
        self.pair.as_ref().is_some_and(|pair| !pair.free.is_empty())
    }

    /// When to [ask](Self::ask) again, or to look again whether a frame is [owed](Self::owes), if the compositor says nothing
    /// until then. `None` if that changes nothing.
    #[must_use]
    pub fn look_again(&self) -> Option<Instant> {
        let at = match &self.pair {
            None => self.asked.map(|at| at + RESEND_AFTER),
            Some(pair) => pair.repair.filter(|_| !pair.free.is_empty()),
        };
        at.filter(|_| !self.blank)
    }

    /// Compare a drawing with the newest frame. A frame that waited is forgotten: the drawing took its place.
    pub fn compare(&mut self, drawing: &Pixels, now: Instant) -> Difference {
        self.waits = false;
        self.blank = false;
        let (changed, repair) = match &self.pair {
            Some(pair) => (pair.changed_rows(drawing), pair.to_repair(now)),
            None => (Rows::all(self.size), false),
        };
        if changed.is_empty() && !repair {
            return Difference::None;
        }
        self.blank = !self.shown && drawing.is_blank();
        if self.blank {
            return Difference::Blank;
        }
        Difference::Changed(Changes(changed))
    }

    /// Write a drawing that is as it was compared to a buffer, as `frame`. Returns what to announce. `None` if there is no
    /// buffer: the frame waits for one.
    pub fn present(
        &mut self,
        drawing: &Pixels,
        Changes(rows): Changes,
        frame: FrameNumber,
    ) -> Option<Flush> {
        let pair = self.pair.as_mut();
        let flush = pair.and_then(|pair| pair.lend(drawing, rows, frame));
        self.waits = flush.is_none();
        self.shown |= flush.is_some();
        flush
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use super::*;
    use crate::test_support::{memory, read};

    const WID: WindowId = WindowId(7);
    const LINK: LinkId = LinkId(1);
    /// One pixel wide, so that a row is one pixel.
    const SIZE: PixelSize = PixelSize::new(1, 4);

    /// A compositor that takes frames in its own time.
    #[derive(Default)]
    struct Peer {
        buffers: Vec<(BufferId, File)>,
        /// Its own copy of the window.
        screen: Vec<u8>,
        /// The frames it has not answered, and what was in each buffer when it was announced.
        unread: Vec<(FromRenderServer, Vec<u8>)>,
        made: u64,
    }

    impl Peer {
        /// Make a pair, which replaces the last one.
        fn make(&mut self, link: LinkId, size: PixelSize) -> Pair {
            let stride = RowBytes::packed(size.width);
            let bytes = Rows::all(size).bytes(stride).end;
            let files = [memory(bytes), memory(bytes)];
            let ids = [self.made + 1, self.made + 2].map(BufferId);
            self.made += 2;
            self.unread.clear();
            let descriptors = files
                .each_ref()
                .map(|file| file.try_clone().unwrap().into());
            self.buffers = ids.into_iter().zip(files).collect();
            Pair::map(link, WID, (size, stride), ids, descriptors).unwrap()
        }

        fn contents(&self, buffer: BufferId) -> Vec<u8> {
            let found = self.buffers.iter().find(|(id, _)| *id == buffer);
            read(&found.expect("a live buffer").1)
        }

        fn announce(&mut self, flush: &Flush) -> Rows {
            let message = flush.message();
            let FromRenderServer::Flush { buffer, rows, .. } = message else {
                panic!("{message:?}");
            };
            let contents = self.contents(buffer);
            self.unread.push((message, contents));
            rows
        }

        /// Drop the pair and what is on screen. Nothing that is under way is answered.
        fn drop_pair(&mut self, link: LinkId) -> Dropped {
            self.unread.clear();
            self.screen.clear();
            let ids: Vec<_> = self.buffers.drain(..).map(|(id, _)| id).collect();
            let message = ToRenderServer::BuffersDropped {
                wid: WID,
                buffers: ids.try_into().unwrap(),
            };
            Dropped::read(link, &message).unwrap()
        }

        /// Answer the oldest frame, having taken it or not.
        fn answer(&mut self, taken: bool) -> Released {
            let (message, announced) = self.unread.remove(0);
            let FromRenderServer::Flush {
                wid,
                buffer,
                frame,
                rows,
            } = message
            else {
                panic!("{message:?}");
            };
            let now = self.contents(buffer);
            assert_eq!(now, announced, "a buffer changed while it was being read");
            if taken {
                self.screen.resize(now.len(), 0);
                let range = rows.bytes(RowBytes::packed(SIZE.width));
                self.screen[range.clone()].copy_from_slice(&now[range]);
            }
            let message = ToRenderServer::BufferReleased {
                wid,
                buffer,
                frame,
                taken,
            };
            Released::read(LINK, &message).unwrap()
        }
    }

    /// This process's side: a drawing and its buffers.
    struct App {
        drawing: Pixels,
        buffers: WindowBuffers,
        frame: FrameNumber,
        now: Instant,
    }

    impl App {
        fn new() -> Self {
            let mut buffers = WindowBuffers::new(SIZE);
            buffers.follow(LINK);
            Self {
                drawing: Pixels::new(Rows::all(SIZE).bytes(RowBytes::packed(SIZE.width)).end),
                buffers,
                frame: FrameNumber(0),
                now: Instant::now(),
            }
        }

        fn paint(&self, row: usize, value: u8) {
            self.drawing.paint(row * 4..row * 4 + 4, value);
        }

        fn drawn(&self) -> Vec<u8> {
            self.drawing.to_vec()
        }

        /// Show the drawing. `None` if there is nothing new, or no buffer for it.
        fn show(&mut self) -> Option<Flush> {
            let Difference::Changed(changes) = self.buffers.compare(&self.drawing, self.now) else {
                return None;
            };
            let frame = self.frame.next();
            let flush = self.buffers.present(&self.drawing, changes, frame)?;
            self.frame = frame;
            Some(flush)
        }
    }

    const fn rows(first: u32, count: u32) -> Rows {
        Rows { first, count }
    }

    #[test]
    fn each_buffer_gets_what_it_missed_and_only_the_changes_are_announced() {
        let (mut app, mut peer) = (App::new(), Peer::default());
        app.buffers.arrive(peer.make(LINK, SIZE), 1);
        app.paint(0, 1);
        assert_eq!(peer.announce(&app.show().unwrap()), rows(0, 4));
        assert!(app.show().is_none(), "nothing changed");
        // The first buffer is being read, so this one goes to the second, which has nothing yet.
        app.paint(1, 2);
        assert_eq!(peer.announce(&app.show().unwrap()), rows(1, 1));
        assert_eq!(peer.unread[1].1, app.drawn());
        // The first comes back. It misses row 1 as well as the new row 3.
        let released = peer.answer(true);
        app.buffers.release(&released, app.now);
        app.paint(3, 3);
        assert_eq!(peer.announce(&app.show().unwrap()), rows(3, 1));
        assert_eq!(peer.unread[1].1, app.drawn());
        for _ in 0..2 {
            let released = peer.answer(true);
            app.buffers.release(&released, app.now);
        }
        assert_eq!(peer.screen, app.drawn());
        assert!(!app.buffers.unfinished());
    }

    #[test]
    fn the_newest_drawing_waits_for_a_buffer_and_is_owed_once_there_is_one() {
        let (mut app, mut peer) = (App::new(), Peer::default());
        app.buffers.arrive(peer.make(LINK, SIZE), 1);
        for value in 1..=2 {
            app.paint(0, value);
            peer.announce(&app.show().unwrap());
        }
        for value in 3..=4 {
            app.paint(0, value);
            assert!(app.show().is_none());
        }
        assert!(app.buffers.unfinished() && !app.buffers.owes(app.now));
        let released = peer.answer(true);
        app.buffers.release(&released, app.now);
        assert!(app.buffers.owes(app.now));
        peer.announce(&app.show().unwrap());
        assert!(!app.buffers.owes(app.now) && !app.buffers.unfinished());
        peer.answer(true);
        peer.answer(true);
        assert_eq!(peer.screen, app.drawn());
    }

    #[test]
    fn only_the_answer_to_its_frame_frees_a_buffer() {
        let (mut app, mut peer) = (App::new(), Peer::default());
        app.buffers.arrive(peer.make(LINK, SIZE), 1);
        for value in 1..=3 {
            app.paint(0, value);
            if let Some(flush) = app.show() {
                peer.announce(&flush);
            }
        }
        let right = peer.answer(true);
        let (link, wid, buffer, frame, taken) = (LINK, WID, right.buffer, right.frame, true);
        let answer = |link, buffer, frame| Released {
            link,
            wid,
            buffer,
            frame,
            taken,
        };
        let wrong = [
            answer(link.next(), buffer, frame),
            answer(link, BufferId(99), frame),
            answer(link, buffer, frame.next()),
        ];
        for released in &wrong {
            app.buffers.release(released, app.now);
            assert!(!app.buffers.owes(app.now), "{released:?}");
        }
        app.buffers.release(&right, app.now);
        assert!(app.buffers.owes(app.now));
        // Said twice, it frees nothing more.
        peer.announce(&app.show().unwrap());
        app.buffers.release(&right, app.now);
        app.paint(0, 9);
        assert!(app.show().is_none());
    }

    #[test]
    fn a_frame_that_was_not_taken_is_repaired_with_a_whole_one() {
        let (mut app, mut peer) = (App::new(), Peer::default());
        app.buffers.arrive(peer.make(LINK, SIZE), 1);
        app.paint(0, 1);
        peer.announce(&app.show().unwrap());
        let released = peer.answer(false);
        app.buffers.release(&released, app.now);
        // Not at once, which would be over and over while the window has another size.
        assert!(app.buffers.unfinished() && !app.buffers.owes(app.now));
        assert!(app.show().is_none());
        app.now += RESEND_AFTER;
        assert!(app.buffers.owes(app.now));
        assert_eq!(peer.announce(&app.show().unwrap()), Rows::all(SIZE));
        let released = peer.answer(false);
        app.buffers.release(&released, app.now);
        // A change goes out at once, and is whole too.
        app.paint(2, 1);
        assert_eq!(peer.announce(&app.show().unwrap()), Rows::all(SIZE));
        let released = peer.answer(true);
        app.buffers.release(&released, app.now);
        assert!(!app.buffers.unfinished());
        assert_eq!(peer.screen, app.drawn());
    }

    #[test]
    fn a_new_pair_starts_with_a_whole_frame() {
        let (mut app, mut peer) = (App::new(), Peer::default());
        app.buffers.arrive(peer.make(LINK, SIZE), 1);
        app.paint(0, 1);
        peer.announce(&app.show().unwrap());
        app.buffers.arrive(peer.make(LINK, SIZE), 2);
        assert!(app.buffers.owes(app.now));
        assert_eq!(peer.announce(&app.show().unwrap()), Rows::all(SIZE));
        // A pair of another connection changes nothing.
        app.buffers
            .arrive(Peer::default().make(LINK.next(), SIZE), 3);
        assert!(!app.buffers.owes(app.now));
        // Another connection takes the pair along.
        app.buffers.follow(LINK.next());
        assert!(app.buffers.unfinished());
        assert_eq!(app.buffers.ask(app.now), Some(LINK.next()));
    }

    /// A pair for a bitmap of another size, which the window had in between.
    fn other_size(peer: &mut Peer) -> Pair {
        peer.make(LINK, PixelSize::new(1, 5))
    }

    #[test]
    fn a_dropped_pair_is_replaced_and_the_window_is_shown_whole_although_nothing_changed() {
        let (mut app, mut peer) = (App::new(), Peer::default());
        assert!(app.buffers.ask(app.now).is_some());
        app.buffers.arrive(peer.make(LINK, SIZE), 1);
        app.paint(0, 1);
        peer.announce(&app.show().unwrap());
        let released = peer.answer(true);
        app.buffers.release(&released, app.now);
        let screen = peer.screen.clone();
        // News of an older pair, or of the same ids on another connection, changes nothing.
        let (wid, buffers) = (WID, [BufferId(1), BufferId(2)]);
        for (link, buffers) in [(LINK, [BufferId(8), BufferId(9)]), (LINK.next(), buffers)] {
            app.buffers.drop_pair(&Dropped { link, wid, buffers });
            assert!(!app.buffers.unfinished());
        }
        // One frame is on its way when the pair goes. Its release never comes, and would mean nothing.
        app.paint(1, 1);
        peer.announce(&app.show().unwrap());
        let late = peer.answer(true);
        app.buffers.drop_pair(&peer.drop_pair(LINK));
        app.buffers.release(&late, app.now);
        assert!(app.buffers.unfinished() && !app.buffers.owes(app.now));
        // Asked for at once, although the last question was a moment ago, and only once.
        assert_eq!(app.buffers.ask(app.now), Some(LINK));
        assert_eq!(app.buffers.ask(app.now), None);
        app.buffers.arrive(peer.make(LINK, SIZE), 2);
        assert!(app.buffers.owes(app.now));
        assert_eq!(peer.announce(&app.show().unwrap()), Rows::all(SIZE));
        peer.answer(true);
        assert_eq!(peer.screen, app.drawn());
        assert_ne!(peer.screen, screen);
    }

    #[test]
    fn a_pair_of_another_size_says_that_the_one_before_is_gone() {
        // The window had another size for a moment. The answers to what its last two bitmaps asked come late, to a third.
        let (mut app, mut peer) = (App::new(), Peer::default());
        assert!(app.buffers.ask(app.now).is_some());
        app.paint(0, 1);
        app.buffers.arrive(peer.make(LINK, SIZE), 1);
        let ignored = app.show().unwrap();
        app.buffers.arrive(other_size(&mut peer), 2);
        assert!(peer.buffers.iter().all(|(id, _)| *id != ignored.buffer));
        assert_eq!(app.buffers.ask(app.now), Some(LINK));
        // While there is no pair, another one of the other size does not make it ask again.
        app.buffers.arrive(other_size(&mut peer), 3);
        assert_eq!(app.buffers.ask(app.now), None);
        app.buffers.arrive(peer.make(LINK, SIZE), 4);
        assert!(app.buffers.owes(app.now));
        assert_eq!(peer.announce(&app.show().unwrap()), Rows::all(SIZE));
        peer.answer(true);
        assert_eq!(peer.screen, app.drawn());
    }

    #[test]
    fn buffers_are_asked_for_once_and_again_while_something_waits_for_them() {
        let mut app = App::new();
        assert_eq!(app.buffers.ask(app.now), Some(LINK));
        assert_eq!(app.buffers.ask(app.now), None);
        // An empty window needs none.
        assert!(app.show().is_none());
        app.now += RESEND_AFTER;
        assert_eq!(app.buffers.ask(app.now), None);
        assert!(!app.buffers.unfinished());
        app.paint(0, 1);
        assert!(app.show().is_none());
        assert_eq!(app.buffers.ask(app.now), Some(LINK));
        assert!(app.buffers.unfinished());
        app.now += RESEND_AFTER / 2;
        assert_eq!(app.buffers.ask(app.now), None);
        app.buffers.arrive(Peer::default().make(LINK, SIZE), 1);
        app.now += RESEND_AFTER;
        assert_eq!(app.buffers.ask(app.now), None);
    }

    #[test]
    fn an_empty_drawing_is_shown_only_in_the_place_of_another() {
        let (mut app, mut peer) = (App::new(), Peer::default());
        app.buffers.arrive(peer.make(LINK, SIZE), 1);
        assert_eq!(
            app.buffers.compare(&app.drawing, app.now),
            Difference::Blank
        );
        app.paint(0, 1);
        peer.announce(&app.show().unwrap());
        let released = peer.answer(true);
        app.buffers.release(&released, app.now);
        app.paint(0, 0);
        peer.announce(&app.show().unwrap());
        let released = peer.answer(true);
        app.buffers.release(&released, app.now);
        assert_eq!(peer.screen, app.drawn());
        assert!(app.show().is_none());
        assert!(!app.buffers.unfinished());
        // The old picture also stays while the window gets another size.
        for (shown, expected) in [(app.buffers, true), (WindowBuffers::new(SIZE), false)] {
            let mut buffers = shown.resized(PixelSize::new(1, 5));
            buffers.follow(LINK);
            buffers.arrive(other_size(&mut peer), 1);
            let difference = buffers.compare(&Pixels::new(5 * 4), app.now);
            assert_eq!(difference != Difference::Blank, expected);
        }
    }

    #[test]
    fn whatever_the_order_the_last_drawing_arrives_and_no_buffer_changes_while_it_is_read() {
        // A sequence that looks random and is the same every time.
        let mut state = 0x2545_f491_u32;
        let mut next = |below: u32| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 16) % below
        };
        let (mut app, mut peer) = (App::new(), Peer::default());
        app.buffers.arrive(peer.make(LINK, SIZE), 1);
        for round in 0..2_000 {
            for _ in 0..next(12) {
                match next(8) {
                    0..4 => app.paint(next(4) as usize, 1 + next(200) as u8),
                    4..6 => {
                        if let Some(flush) = app.show() {
                            peer.announce(&flush);
                        }
                    }
                    6 if !peer.unread.is_empty() => {
                        let released = peer.answer(next(4) != 0);
                        app.buffers.release(&released, app.now);
                    }
                    7 => match next(40) {
                        0 => app.buffers.arrive(peer.make(LINK, SIZE), round),
                        1 => {
                            app.buffers.drop_pair(&peer.drop_pair(LINK));
                            assert_eq!(app.buffers.ask(app.now), Some(LINK));
                            app.buffers.arrive(peer.make(LINK, SIZE), round);
                        }
                        _ => {}
                    },
                    _ => app.now += RESEND_AFTER / 3,
                }
            }
            // The app pauses. It is drawn once more, and from then on only when it is told that it owes the window
            // something, or because something is unfinished.
            app.paint(3, 201);
            let (mut draw, mut turns) = (true, 0);
            while draw || !peer.unread.is_empty() || app.buffers.unfinished() {
                turns += 1;
                assert!(turns < 20, "round {round} never ends");
                if draw && let Some(flush) = app.show() {
                    peer.announce(&flush);
                }
                if !peer.unread.is_empty() {
                    let released = peer.answer(true);
                    app.buffers.release(&released, app.now);
                }
                app.now += RESEND_AFTER / 2;
                draw = app.buffers.owes(app.now);
            }
            assert_eq!(peer.screen, app.drawn(), "round {round}");
        }
    }
}
