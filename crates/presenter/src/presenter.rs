//! The presenter connection: a socket to the compositor that says whose windows it presents, asks for the windows' shared
//! buffers and announces the frames in them.
//!
//! The app's main thread never touches the socket. [`Presenter::submit`] and the other methods the tick calls only lock
//! short critical sections. One **writer thread** ([`Presenter::run`]) owns the connection: it connects, sends the
//! hello ([`PresentsFor`]), then what is queued once the compositor has said its display, and reconnects when the link
//! goes. Each connection has one **reader thread** that takes what the compositor says, and maps the buffers it sends. It
//! waits on the socket and on a pipe; dropping a connection closes the pipe's other end, which ends that thread, and waits
//! for it.
//!
//! What the main thread has to act on is [`News`]. The reader thread calls the presenter's `wake` when there is some.

use std::io::{self, PipeReader, PipeWriter, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, poll};
use rustix::io::Errno;
use sugarplum_ipc::{ClientMessage, DecodeError, Received, ServerMessage, ServerStream, encode};
use sugarplum_models::{ContextId, DisplayConfig, Pid, PixelScale, PixelSize, WindowId};
use sugarplum_sys::darwin;

use crate::buffers::{Dropped, LinkId, Pair, Released};
use crate::outbox::{Outbox, Outgoing};

/// The least time between two attempts to connect to the compositor.
pub const RECONNECT_INTERVAL: Duration = Duration::from_millis(250);

/// How long a write to the compositor may stall before the connection is given up and made again.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(2);

/// Whose windows a presenter draws. It is the first thing that it tells the compositor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentsFor {
    /// Those of this process.
    ThisProcess,
    /// Those of every process that have a layer context: this is the render server.
    LayerContexts,
}

impl PresentsFor {
    /// The hello.
    fn hello(self) -> ClientMessage {
        match self {
            Self::ThisProcess => ClientMessage::Present {
                pid: Pid::current(),
            },
            Self::LayerContexts => ClientMessage::PresentLayerContexts,
        }
    }
}

/// The connection, and what the compositor said when it accepted the presenter on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attached {
    /// The connection.
    pub link: LinkId,
    /// The session's display.
    pub display: DisplayConfig,
}

/// The layer context that fills a window, and the frames that the compositor takes of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerContext {
    /// The window.
    pub wid: WindowId,
    /// The context.
    pub context: ContextId,
    /// The size of a frame. Empty while the window takes none.
    pub size: PixelSize,
    /// Pixels of a frame per point of the window.
    pub scale: PixelScale,
}

/// What the main thread has not heard of yet, all of the same connection.
#[derive(Default)]
pub struct News {
    /// The compositor accepted the presenter on a new connection.
    pub attached: bool,
    /// The buffers it made, in order.
    pub pairs: Vec<Pair>,
    /// The buffers it released, in order. The pair of each came before it.
    pub released: Vec<Released>,
    /// The pairs it dropped, in order. Each of them came before.
    pub dropped: Vec<Dropped>,
    /// The windows to draw a layer context into, in order: only the render server is told of any. One that is gone since is not
    /// in it, so one that [`Presenter::take_all`] says is gone too has come back.
    pub contexts: Vec<LayerContext>,
}

/// What the compositor has said on the connection, and what waits to be sent.
#[derive(Default)]
struct Inner {
    /// The current connection, or the last one.
    link: LinkId,
    outbox: Outbox,
    display: Option<DisplayConfig>,
    news: News,
    /// Windows the compositor has said are gone, until the main thread takes them. They are gone on every connection.
    gone: Vec<WindowId>,
    /// The reader saw the connection end, or the compositor refused the hello.
    link_lost: bool,
    /// Why the reader could not read any further, if that is what ended the connection.
    unreadable: Option<DecodeError>,
    /// The compositor refused the hello, for example while it still holds this process's previous presenter: the link
    /// is given up and made again after [`RECONNECT_INTERVAL`].
    refused: bool,
    stop: bool,
}

/// The presenter: the shared state the tick and the connection threads meet in.
pub struct Presenter {
    path: PathBuf,
    presents_for: PresentsFor,
    /// Called on the reader thread when there is news for the main thread.
    wake_main: Box<dyn Fn() + Send + Sync>,
    inner: Mutex<Inner>,
    wake: Condvar,
    started: AtomicBool,
    readers: AtomicUsize,
}

/// One connection: the socket the writer thread writes to, and the reader thread that goes with it.
///
/// Closing `open`, the write end of a pipe the reader waits on, ends the reader. Shutting the socket down would not do:
/// on macOS a `shutdown` that lands just as the reader starts a `read` sometimes never wakes it
/// ([why](https://sugarplumproject.github.io/macos-internals/appendix/newer-macos.html)). The socket itself closes, and the
/// compositor sees the end, once the reader is joined and `stream` is dropped.
struct Link {
    stream: UnixStream,
    open: Option<PipeWriter>,
    reader: Option<JoinHandle<()>>,
}

impl Drop for Link {
    fn drop(&mut self) {
        // Closed before the join, which it lets return, so that nothing outlives the connection.
        drop(self.open.take());
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// Counts a reader thread while it lives.
struct Alive<'a>(&'a AtomicUsize);

impl Drop for Alive<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Presenter {
    /// A presenter for the compositor socket at `path`. It does nothing until
    /// [`Presenter::run`] runs on a thread; [`Presenter::ensure_running`] starts that thread.
    ///
    /// The reader thread calls `wake_main` after each piece of [`News`] and for each window that is gone. It has to see to it
    /// that the main thread calls [`Presenter::take_news`] and [`Presenter::take_gone`] soon, and must not wait for it.
    #[must_use]
    pub fn new(
        path: PathBuf,
        presents_for: PresentsFor,
        wake_main: impl Fn() + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            path,
            presents_for,
            wake_main: Box::new(wake_main),
            inner: Mutex::new(Inner::default()),
            wake: Condvar::new(),
            started: AtomicBool::new(false),
            readers: AtomicUsize::new(0),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Start the writer thread, once. The thread is started from a dispatch queue of its own, never on the calling
    /// thread, which is the app's main thread; `dispatch` is the log the thread writes to.
    pub fn ensure_running(self: &Arc<Self>, dispatch: tracing::Dispatch) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        let presenter = Arc::clone(self);
        darwin::background(move || {
            let writer = Arc::clone(&presenter);
            let scope = dispatch.clone();
            let spawned = thread::Builder::new()
                .name("sugarplum-presenter-writer".into())
                .spawn(move || {
                    tracing::dispatcher::with_default(&dispatch, || writer.run());
                });
            if let Err(error) = spawned {
                presenter.started.store(false, Ordering::SeqCst);
                tracing::dispatcher::with_default(&scope, || {
                    tracing::warn!(%error, "cannot start the presenter's writer thread");
                });
            }
        });
    }

    /// Queue a message for the compositor, unless it is for a connection that is gone. Never blocks.
    pub fn submit(&self, message: Outgoing) {
        let mut inner = self.lock();
        if message.link() != inner.link {
            return;
        }
        inner.outbox.push(message);
        drop(inner);
        self.wake.notify_all();
    }

    /// The current connection, once the compositor has accepted the presenter on it.
    pub fn attached(&self) -> Option<Attached> {
        let inner = self.lock();
        let link = inner.link;
        inner.display.map(|display| Attached { link, display })
    }

    /// What there is for the main thread since the last call.
    pub fn take_news(&self) -> News {
        std::mem::take(&mut self.lock().news)
    }

    /// The windows the compositor has said are gone since the last call.
    pub fn take_gone(&self) -> Vec<WindowId> {
        std::mem::take(&mut self.lock().gone)
    }

    /// [`take_gone`](Self::take_gone) and [`take_news`](Self::take_news) at the same moment. The windows in
    /// [`News::contexts`] were told of after those that are gone.
    pub fn take_all(&self) -> (Vec<WindowId>, News) {
        let mut inner = self.lock();
        (
            std::mem::take(&mut inner.gone),
            std::mem::take(&mut inner.news),
        )
    }

    /// Ask the writer thread to end, which it does within a write timeout.
    pub fn stop(&self) {
        self.lock().stop = true;
        self.wake.notify_all();
    }

    /// How many reader threads are running.
    pub fn live_readers(&self) -> usize {
        self.readers.load(Ordering::SeqCst)
    }

    /// The writer thread's body: keep a connection to the compositor, and send what is queued on it, until
    /// [`Presenter::stop`].
    pub fn run(self: &Arc<Self>) {
        // Whether the log has already said that there is no connection; it says so once (when the compositor is missing
        // or the link is lost), then logs at `debug` for each attempt until a connection is made.
        let mut reported = false;
        // Whether the log has already said that the compositor refuses the presenter, which it says once until a link is
        // accepted.
        let mut refusal_reported = false;
        loop {
            let attempt = Instant::now();
            match self.connect() {
                Ok(link) => {
                    tracing::debug!(path = %self.path.display(), "presenter socket open");
                    self.serve(&link);
                    drop(link);
                    let (accepted, refused, unreadable) = {
                        let mut inner = self.lock();
                        if inner.stop {
                            return;
                        }
                        let unreadable = inner.unreadable.take();
                        (inner.display.is_some(), inner.refused, unreadable)
                    };
                    reported = true;
                    if accepted {
                        refusal_reported = false;
                    }
                    if !refused {
                        let error = unreadable.map(tracing::field::display);
                        tracing::warn!(error, "presenter connection lost");
                    } else if refusal_reported {
                        tracing::debug!("the compositor refused the presenter");
                    } else {
                        refusal_reported = true;
                        tracing::warn!("the compositor refused the presenter; retrying");
                    }
                }
                Err(error) if reported => {
                    tracing::debug!(%error, "no presenter connection to the compositor");
                }
                Err(error) => {
                    reported = true;
                    tracing::warn!(%error, "no presenter connection to the compositor");
                }
            }
            // At most one attempt per interval, counted from the start of the last one.
            let mut inner = self.lock();
            while !inner.stop {
                let Some(left) = RECONNECT_INTERVAL.checked_sub(attempt.elapsed()) else {
                    break;
                };
                inner = self
                    .wake
                    .wait_timeout(inner, left)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
            if inner.stop {
                return;
            }
        }
    }

    /// Connect, say hello, and start the reader thread.
    fn connect(self: &Arc<Self>) -> io::Result<Link> {
        let stream = UnixStream::connect(&self.path)?;
        // A failed option is not fatal: the write error that follows a closed peer is handled either way, and only the
        // signal it could raise is lost.
        if let Err(error) = darwin::set_no_sigpipe(stream.as_fd()) {
            tracing::debug!(%error, "SO_NOSIGPIPE refused");
        }
        stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
        {
            // What the old connection said is not true of the new one, and what was to be sent on it was about its buffers.
            let mut inner = self.lock();
            inner.link = inner.link.next();
            inner.outbox.clear();
            inner.display = None;
            inner.news = News::default();
            inner.link_lost = false;
            inner.unreadable = None;
            inner.refused = false;
        }
        let reading = stream.try_clone()?;
        let (closed, open) = io::pipe()?;
        // Counted before the thread exists, so that a reader is never alive without being counted.
        self.readers.fetch_add(1, Ordering::SeqCst);
        let presenter = Arc::clone(self);
        let dispatch = tracing::dispatcher::get_default(Clone::clone);
        let reader = thread::Builder::new()
            .name("sugarplum-presenter-reader".into())
            .spawn(move || {
                let _alive = Alive(&presenter.readers);
                tracing::dispatcher::with_default(&dispatch, || presenter.read(reading, &closed));
            })
            .inspect_err(|_| {
                self.readers.fetch_sub(1, Ordering::SeqCst);
            })?;
        // From here on every return drops the link, which ends the reader.
        let link = Link {
            stream,
            open: Some(open),
            reader: Some(reader),
        };
        // The compositor answers with the display.
        write(&link.stream, &self.presents_for.hello(), &mut Vec::new())?;
        Ok(link)
    }

    /// Send what is queued, once the display is known, until the link breaks or the presenter is stopped.
    fn serve(&self, link: &Link) {
        // Kept, so that a message costs no allocation.
        let mut bytes = Vec::new();
        loop {
            let messages = {
                let mut inner = self.lock();
                loop {
                    if inner.stop || inner.link_lost {
                        return;
                    }
                    // No frame before the compositor has said its display: a window's backing size depends on it, and a
                    // frame of any other size is refused.
                    if inner.display.is_some() && !inner.outbox.is_empty() {
                        break inner.outbox.drain();
                    }
                    inner = self
                        .wake
                        .wait(inner)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            };
            for message in messages {
                if let Err(error) = write(&link.stream, &message.message(), &mut bytes) {
                    tracing::debug!(%error, "presenter write failed");
                    return;
                }
                match message {
                    Outgoing::Request { wid, size, .. } => tracing::debug!(
                        wid = wid.0,
                        width = size.width,
                        height = size.height,
                        "window buffers requested"
                    ),
                    Outgoing::Flush(flush) => flush.log(),
                }
            }
        }
    }

    /// The reader thread's body: take what the compositor says until the connection ends or the writer thread drops the
    /// link, which closes the other end of `closed`.
    fn read(&self, socket: UnixStream, closed: &PipeReader) {
        let mut stream = ServerStream::default();
        'connection: loop {
            // The wait is here and never in the read, which the drop of the link could not end.
            let mut waiting = [
                PollFd::new(closed, PollFlags::IN),
                PollFd::new(&socket, PollFlags::IN),
            ];
            match poll(&mut waiting, None) {
                Ok(_) => {}
                Err(Errno::INTR) => continue,
                Err(_) => break,
            }
            let [dropped, readable] = waiting.map(|descriptor| !descriptor.revents().is_empty());
            if dropped {
                break;
            }
            if !readable {
                continue;
            }
            match stream.receive(&socket) {
                Ok(0) => break,
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
            loop {
                match stream.next_message() {
                    Ok(Some(received)) => self.take(received),
                    Ok(None) => break,
                    Err(error) => {
                        self.lock().unreadable = Some(error);
                        break 'connection;
                    }
                }
            }
        }
        self.lock().link_lost = true;
        self.wake.notify_all();
    }

    /// What one message from the compositor changes. Called on the reader thread of the current connection.
    fn take(&self, mut received: Received) {
        /// The buffers that came with a message, if it brings any. One that cannot be mapped is as good as refused.
        fn map_buffers(link: LinkId, received: &mut Received) -> Option<Pair> {
            let ServerMessage::WindowBuffers {
                wid,
                size,
                stride,
                buffers,
            } = received.message
            else {
                return None;
            };
            let descriptors = received.buffers.take()?;
            Pair::map(link, wid, (size, stride), buffers, descriptors)
                .inspect_err(|error| {
                    tracing::warn!(wid = wid.0, ?size, %error, "cannot map a window's buffers");
                })
                .ok()
        }

        let link = self.lock().link;
        // Mapped before the lock is taken, which the main thread may be waiting for.
        let pair = map_buffers(link, &mut received);
        let mut inner = self.lock();
        let is_news = match received.message {
            // One of these two answers the hello.
            ServerMessage::PresenterAttached { display } => {
                tracing::info!(path = %self.path.display(), "presenter connected");
                inner.display = Some(display);
                inner.news.attached = true;
                true
            }
            ServerMessage::PresenterRefused => {
                inner.refused = true;
                inner.link_lost = true;
                false
            }
            ServerMessage::WindowBuffers { .. } => {
                let mapped = pair.is_some();
                inner.news.pairs.extend(pair);
                mapped
            }
            ServerMessage::BuffersRefused { wid, size } => {
                // The next tick asks again.
                tracing::debug!(
                    wid = wid.0,
                    width = size.width,
                    height = size.height,
                    "window buffers refused"
                );
                false
            }
            ServerMessage::BufferReleased { .. } => {
                let released = Released::read(link, &received.message);
                inner.news.released.extend(released);
                true
            }
            ServerMessage::BuffersDropped { .. } => {
                let dropped = Dropped::read(link, &received.message);
                inner.news.dropped.extend(dropped);
                true
            }
            ServerMessage::WindowGone { wid } => {
                inner.outbox.remove(wid);
                inner.news.contexts.retain(|context| context.wid != wid);
                inner.gone.push(wid);
                true
            }
            ServerMessage::WindowLayerContext {
                wid,
                context,
                size,
                scale,
            } => {
                inner.news.contexts.push(LayerContext {
                    wid,
                    context,
                    size,
                    scale,
                });
                true
            }
            _ => return,
        };
        drop(inner);
        self.wake.notify_all();
        if is_news {
            (self.wake_main)();
        }
    }
}

/// Write a message whole. `bytes` is where it is encoded; what it held before is dropped.
fn write(mut stream: &UnixStream, message: &ClientMessage, bytes: &mut Vec<u8>) -> io::Result<()> {
    bytes.clear();
    encode(message, bytes);
    stream.write_all(bytes)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Read;
    use std::os::unix::fs::FileTypeExt;
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc;

    use sugarplum_models::{BufferId, FrameNumber, PixelSize, Rows};
    use tracing::field::{Field, Visit};

    use super::*;
    use crate::test_support::{
        Announced, Compositor, Fake, hello, read_message, say, say_display, scratch_dir, turn,
    };

    /// A presenter whose writer thread runs, stopped and joined when this is dropped (also when a test fails).
    struct Running {
        presenter: Arc<Presenter>,
        writer: Option<JoinHandle<()>>,
    }

    impl Running {
        fn new(path: PathBuf) -> Self {
            Self::with_log(path, &tracing::Dispatch::none())
        }

        fn with_log(path: PathBuf, dispatch: &tracing::Dispatch) -> Self {
            let presenter = Presenter::new(path, PresentsFor::ThisProcess, || {});
            let writer = Arc::clone(&presenter);
            let dispatch = dispatch.clone();
            let writer = thread::spawn(move || {
                tracing::dispatcher::with_default(&dispatch, || writer.run());
            });
            Self {
                presenter,
                writer: Some(writer),
            }
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            self.presenter.stop();
            if let Some(writer) = self.writer.take() {
                let _ = writer.join();
            }
        }
    }

    /// A request for buffers on the connection number `link`, counted from 1. Any message does for these tests.
    const fn request(link: u64, wid: u32) -> Outgoing {
        Outgoing::Request {
            link: LinkId(link),
            wid: WindowId(wid),
            size: PixelSize::new(464, 642),
        }
    }

    fn display(running: &Running) -> Option<DisplayConfig> {
        Some(running.presenter.attached()?.display)
    }

    fn wait_for(mut condition: impl FnMut() -> bool) -> bool {
        for _ in 0..400 {
            if condition() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// How many sockets this process has open.
    fn open_sockets() -> usize {
        // While other processes use `/dev/fd` too, macOS sometimes says that an open descriptor is not one, and the
        // next few tries say what it is. A descriptor closed since the listing fails every try and is not counted.
        const TRIES: u32 = 100;
        fs::read_dir("/dev/fd")
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                (0..TRIES)
                    .find_map(|_| fs::metadata(path).ok())
                    .is_some_and(|meta| meta.file_type().is_socket())
            })
            .count()
    }

    #[test]
    fn the_hello_names_the_process_and_nothing_else_goes_out_before_the_display_reply() {
        let _turn = turn();
        let fake = Fake::new();
        let running = Running::new(fake.path());
        let mut compositor = fake.accept();
        assert_eq!(read_message(&mut compositor).unwrap(), hello());

        // Before the display reply nothing is known of it, and a message handed over anyway stays queued.
        assert_eq!(running.presenter.attached(), None);
        running.presenter.submit(request(1, 100));
        compositor
            .set_read_timeout(Some(Duration::from_millis(400)))
            .unwrap();
        let early = read_message(&mut compositor);
        assert!(
            early.is_err_and(|error| matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            )),
            "a message was sent before the display reply"
        );

        // The compositor says its display, whose scale is 2, and the queued message goes out.
        say_display(&mut compositor, 2);
        assert!(wait_for(|| running.presenter.attached().is_some()));
        assert_eq!(display(&running).unwrap().scale_factor(), 2);
        compositor
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let asked = read_message(&mut compositor).unwrap();
        assert_eq!(asked, request(1, 100).message());
    }

    #[test]
    fn window_gone_drops_what_is_queued_for_the_window_and_is_told_once() {
        let _turn = turn();
        let fake = Fake::new();
        let running = Running::new(fake.path());
        let mut compositor = fake.accept();
        read_message(&mut compositor).unwrap();
        // Queued: the display is not known yet.
        running.presenter.submit(request(1, 5));
        running.presenter.submit(request(1, 6));
        say(
            &mut compositor,
            &ServerMessage::WindowGone { wid: WindowId(5) },
        );
        say_display(&mut compositor, 1);
        // Only window 6's message goes out.
        let asked = read_message(&mut compositor).unwrap();
        assert_eq!(asked, request(1, 6).message());
        compositor
            .set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap();
        assert!(read_message(&mut compositor).is_err(), "window 5 was sent");
        assert_eq!(running.presenter.take_gone(), [WindowId(5)]);
        assert!(running.presenter.take_gone().is_empty());
    }

    #[test]
    fn the_main_thread_is_woken_for_everything_it_has_to_act_on() {
        let _turn = turn();
        let fake = Fake::new();
        let (wake, woken) = mpsc::channel();
        let presenter = Presenter::new(fake.path(), PresentsFor::ThisProcess, move || {
            wake.send(()).unwrap();
        });
        let writer = Arc::clone(&presenter);
        let running = Running {
            presenter,
            writer: Some(thread::spawn(move || writer.run())),
        };
        let news = || {
            let patience = Duration::from_secs(3);
            woken.recv_timeout(patience).expect("a call");
            running.presenter.take_news()
        };
        let mut compositor = Compositor::attach(&fake, WindowId(5));
        let first = news();
        assert!(first.attached && first.pairs.is_empty() && first.released.is_empty());
        compositor.send_buffers(PixelSize::new(2, 2));
        let made = news();
        assert!(!made.attached);
        assert_eq!(made.pairs[0].wid(), WindowId(5));
        let announced = Announced {
            buffer: BufferId(1),
            frame: FrameNumber(1),
            rows: Rows::NONE,
        };
        compositor.release(announced, true);
        assert_eq!(news().released[0].wid(), WindowId(5));
        compositor.drop_buffers();
        assert_eq!(news().dropped[0].wid(), WindowId(5));
        compositor.drop_window();
        news();
        assert_eq!(running.presenter.take_gone(), [WindowId(5)]);
        // A new connection knows nothing of what the old one said last.
        compositor.release(announced, false);
        woken.recv_timeout(Duration::from_secs(3)).expect("a call");
        drop(compositor);
        let _again = Compositor::attach(&fake, WindowId(5));
        let again = news();
        assert!(again.attached && again.released.is_empty());
    }

    #[test]
    fn the_render_server_says_so_and_hears_which_context_fills_a_window() {
        let _turn = turn();
        let fake = Fake::new();
        let (wake, woken) = mpsc::channel();
        let presenter = Presenter::new(fake.path(), PresentsFor::LayerContexts, move || {
            wake.send(()).unwrap();
        });
        let writer = Arc::clone(&presenter);
        let running = Running {
            presenter,
            writer: Some(thread::spawn(move || writer.run())),
        };
        let mut compositor = fake.accept();
        assert_eq!(
            read_message(&mut compositor).unwrap(),
            ClientMessage::PresentLayerContexts
        );
        let context = |wid, context| LayerContext {
            wid: WindowId(wid),
            context: ContextId(context),
            size: PixelSize::new(464, 642),
            scale: PixelScale::new(2.0),
        };
        let mut hears = |message| {
            say(&mut compositor, &message);
            let patience = Duration::from_secs(3);
            woken.recv_timeout(patience).expect("a call");
        };
        let told = |told: LayerContext| ServerMessage::WindowLayerContext {
            wid: told.wid,
            context: told.context,
            size: told.size,
            scale: told.scale,
        };
        hears(told(context(5, 1)));
        hears(told(context(6, 2)));
        hears(ServerMessage::WindowGone { wid: WindowId(5) });
        // Only the window that is there is one to draw.
        let (gone, news) = running.presenter.take_all();
        assert_eq!(
            (gone, news.contexts),
            (vec![WindowId(5)], vec![context(6, 2)])
        );
        // One that comes back is told of after it went.
        hears(ServerMessage::WindowGone { wid: WindowId(6) });
        hears(told(context(6, 3)));
        let (gone, news) = running.presenter.take_all();
        assert_eq!(
            (gone, news.contexts),
            (vec![WindowId(6)], vec![context(6, 3)])
        );
        let (gone, news) = running.presenter.take_all();
        assert!(gone.is_empty() && news.contexts.is_empty());
    }

    #[test]
    fn a_link_that_dies_is_made_again_without_leaking_a_thread_or_a_socket() {
        let _turn = turn();
        let fake = Fake::new();
        let running = Running::new(fake.path());
        let mut first = fake.accept();
        read_message(&mut first).unwrap();
        say_display(&mut first, 2);
        assert!(wait_for(|| running.presenter.attached().is_some()));
        assert_eq!(running.presenter.live_readers(), 1);
        let baseline = open_sockets();
        let mut compositor = first;
        let mut previous = Instant::now();
        for round in 0..5 {
            // The compositor drops the connection: the reader sees the end, the writer gives the link up (which waits for
            // the reader), and it connects again, not sooner than the reconnect interval after its last attempt.
            drop(compositor);
            compositor = fake.accept();
            assert_eq!(read_message(&mut compositor).unwrap(), hello());
            let waited = previous.elapsed();
            assert!(
                waited >= RECONNECT_INTERVAL - Duration::from_millis(60),
                "round {round}: reconnected after {waited:?}"
            );
            previous = Instant::now();
            // What the old link said is forgotten: the new one has to say the display itself.
            assert_eq!(running.presenter.attached(), None, "round {round}");
            assert_eq!(
                running.presenter.live_readers(),
                1,
                "round {round}: a reader thread outlived its link"
            );
            assert_eq!(
                open_sockets(),
                baseline,
                "round {round}: a socket was left open"
            );
            say_display(&mut compositor, 2);
            assert!(wait_for(|| running.presenter.attached().is_some()));
        }
        // The new link, the sixth, carries messages, but none that were meant for the one before.
        running.presenter.submit(request(5, 99));
        running.presenter.submit(request(6, 100));
        let asked = read_message(&mut compositor).unwrap();
        assert_eq!(asked, request(6, 100).message());
        let presenter = Arc::clone(&running.presenter);
        drop(running);
        assert_eq!(
            presenter.live_readers(),
            0,
            "a reader thread was left behind"
        );
        drop(compositor);
    }

    #[test]
    fn a_refused_hello_gives_the_link_up_and_the_presenter_tries_again() {
        let _turn = turn();
        let fake = Fake::new();
        let running = Running::new(fake.path());
        // The compositor still holds this process's previous presenter and refuses the hello, keeping the socket open.
        let mut refused = fake.accept();
        assert_eq!(read_message(&mut refused).unwrap(), hello());
        say(&mut refused, &ServerMessage::PresenterRefused);
        // The presenter gives that link up by itself and says hello again on a new one, which is accepted.
        let started = Instant::now();
        let mut compositor = fake.accept();
        assert!(
            started.elapsed() < RECONNECT_INTERVAL * 4,
            "the presenter did not try again"
        );
        assert_eq!(read_message(&mut compositor).unwrap(), hello());
        let mut end = [0; 1];
        assert_eq!(
            refused.read(&mut end).unwrap(),
            0,
            "the refused link is still open"
        );
        assert_eq!(running.presenter.attached(), None);
        say_display(&mut compositor, 2);
        assert!(wait_for(|| running.presenter.attached().is_some()));
        running.presenter.submit(request(2, 100));
        let asked = read_message(&mut compositor).unwrap();
        assert_eq!(asked, request(2, 100).message());
        let presenter = Arc::clone(&running.presenter);
        drop(running);
        assert_eq!(
            presenter.live_readers(),
            0,
            "a reader thread was left behind"
        );
        drop(compositor);
    }

    #[test]
    fn a_missing_compositor_never_blocks_the_caller_and_the_presenter_connects_when_it_appears() {
        let _turn = turn();
        let dir = scratch_dir("late");
        let path = dir.join("windowserver.sock");
        let running = Running::new(path.clone());
        // Every call the tick makes returns at once, however often and with nobody to talk to.
        let started = Instant::now();
        for number in 0..5_000 {
            running
                .presenter
                .submit(request(number % 2, number as u32 % 100));
            let _ = running.presenter.attached();
            let _ = running.presenter.take_news();
            let _ = running.presenter.take_gone();
        }
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "the calls took {:?}",
            started.elapsed()
        );
        // The socket appears later: the writer finds it within a reconnect interval or two.
        thread::sleep(RECONNECT_INTERVAL * 2);
        let listener = UnixListener::bind(&path).unwrap();
        let (mut compositor, _) = listener.accept().unwrap();
        compositor
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        assert_eq!(read_message(&mut compositor).unwrap(), hello());
        drop(running);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_compositor_that_stops_reading_never_blocks_the_caller() {
        let _turn = turn();
        let fake = Fake::new();
        let running = Running::new(fake.path());
        let mut compositor = fake.accept();
        read_message(&mut compositor).unwrap();
        say_display(&mut compositor, 1);
        assert!(wait_for(|| running.presenter.attached().is_some()));
        // The compositor takes nothing more. 64 windows' messages at a time, enough rounds to fill the socket's buffers
        // several times over: the writer ends up stuck in a write, and the callers still return at once.
        let mut slowest = Duration::ZERO;
        for _ in 0..200 {
            for wid in 0..64 {
                let started = Instant::now();
                running.presenter.submit(request(1, wid));
                slowest = slowest.max(started.elapsed());
            }
            thread::sleep(Duration::from_millis(1));
        }
        assert!(
            slowest < Duration::from_millis(100),
            "a submit took {slowest:?}"
        );
        // The writer is really stuck, which makes the check above worth something: its batch is in flight and the
        // queue behind it is full again.
        assert!(wait_for(|| running.presenter.lock().outbox.len() == 64));
        // Let it go: the compositor reads everything, so the writer is free to end.
        compositor.set_nonblocking(true).unwrap();
        let mut sink = [0; 4096];
        while !running.presenter.lock().outbox.is_empty() {
            let _ = compositor.read(&mut sink);
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_link_the_writer_gives_up_does_not_leave_its_reader_or_its_sockets_behind() {
        // The compositor stays connected but takes nothing: the writer's write times out, it gives the link up and
        // connects again. Before, the reader thread of the old link stayed blocked in its read for ever.
        let _turn = turn();
        let fake = Fake::new();
        let running = Running::new(fake.path());
        let mut stalled = fake.accept();
        read_message(&mut stalled).unwrap();
        say_display(&mut stalled, 1);
        assert!(wait_for(|| running.presenter.attached().is_some()));
        assert_eq!(running.presenter.live_readers(), 1);
        let baseline = open_sockets();
        let started = Instant::now();
        let mut again = loop {
            for wid in 0..64 {
                running.presenter.submit(request(1, wid));
            }
            thread::sleep(Duration::from_millis(2));
            // The writer is stuck for the write timeout; then the new connection is waiting to be accepted.
            if let Ok((stream, _)) = fake.listener.accept() {
                break stream;
            }
            assert!(
                started.elapsed() < WRITE_TIMEOUT * 3,
                "the writer never gave the link up"
            );
        };
        again.set_nonblocking(false).unwrap();
        again
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        assert_eq!(read_message(&mut again).unwrap(), hello());
        assert!(started.elapsed() >= WRITE_TIMEOUT - Duration::from_millis(100));
        assert_eq!(
            running.presenter.live_readers(),
            1,
            "the old link's reader is still running"
        );
        // The test still holds the first connection's compositor end; nothing of the presenter's old link is open.
        assert_eq!(
            open_sockets(),
            baseline + 1,
            "the old link's sockets were left open"
        );
        drop(stalled);
    }

    #[test]
    fn a_link_dropped_while_its_reader_starts_to_wait_always_ends_the_reader() {
        // The compositor keeps its end open, so only the drop can end the reader. Ending it by shutting the socket down
        // left the join waiting for ever about once in several hundred links on macOS, when the shutdown landed just as
        // the reader began its read: hence the number of links, and the delays spread over a reader's first moments.
        const LINKS: u32 = 12_000;
        const DELAY_STEPS: u32 = 64;
        const DELAY_STEP: Duration = Duration::from_nanos(500);
        const STUCK: Duration = Duration::from_secs(5);
        let _turn = turn();
        let (dropped, progress) = mpsc::channel();
        // On a thread of its own, so that a drop that never returns fails the test and does not hang it.
        let links = thread::spawn(move || {
            let fake = Fake::new();
            let presenter = Presenter::new(fake.path(), PresentsFor::ThisProcess, || {});
            for round in 0..LINKS {
                let link = presenter.connect().unwrap();
                let (_compositor, _) = fake.listener.accept().unwrap();
                let connected = Instant::now();
                while connected.elapsed() < DELAY_STEP * (round % DELAY_STEPS) {
                    std::hint::spin_loop();
                }
                drop(link);
                assert_eq!(presenter.live_readers(), 0, "link {round}");
                dropped.send(()).unwrap();
            }
        });
        for round in 0..LINKS {
            match progress.recv_timeout(STUCK) {
                Ok(()) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    panic!("dropping link {round} did not end its reader")
                }
                // The thread panicked, which the join says.
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        links.join().unwrap();
    }

    /// Collects the level and text of the events of one test, with the error an event has.
    struct Events(Arc<Mutex<Vec<(tracing::Level, String)>>>);

    struct Text(String);

    impl Visit for Text {
        fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
            match field.name() {
                "message" => self.0.insert_str(0, &format!("{value:?}")),
                "error" => self.0.push_str(&format!(" error={value:?}")),
                _ => {}
            }
        }
    }

    impl tracing::Subscriber for Events {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            let mut text = Text(String::new());
            event.record(&mut text);
            self.0
                .lock()
                .unwrap()
                .push((*event.metadata().level(), text.0));
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    #[test]
    fn a_missing_compositor_is_one_warning_and_then_debug_until_it_connects_again() {
        let _turn = turn();
        let events = Arc::new(Mutex::new(Vec::new()));
        let dispatch = tracing::Dispatch::new(Events(Arc::clone(&events)));
        let dir = scratch_dir("log");
        let path = dir.join("windowserver.sock");
        let running = Running::with_log(path.clone(), &dispatch);
        // About five attempts with nobody there.
        thread::sleep(RECONNECT_INTERVAL * 4 + Duration::from_millis(100));
        let count = |level: tracing::Level, needle: &str| {
            events
                .lock()
                .unwrap()
                .iter()
                .filter(|(seen, text)| *seen == level && text.contains(needle))
                .count()
        };
        assert_eq!(count(tracing::Level::WARN, "no presenter connection"), 1);
        assert!(
            count(tracing::Level::DEBUG, "no presenter connection") >= 3,
            "{:?}",
            events.lock().unwrap()
        );
        // The compositor comes, and goes: the loss is a warning of its own, and so is no more than one.
        let listener = UnixListener::bind(&path).unwrap();
        let (mut compositor, _) = listener.accept().unwrap();
        // Once the hello is read the link is up; the loss is then the reader's to see.
        compositor
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        read_message(&mut compositor).unwrap();
        drop(compositor);
        assert!(wait_for(
            || count(tracing::Level::WARN, "connection lost") == 1
        ));
        drop(listener);
        fs::remove_file(&path).unwrap();
        thread::sleep(RECONNECT_INTERVAL * 3);
        assert_eq!(count(tracing::Level::WARN, "connection lost"), 1);
        assert_eq!(count(tracing::Level::WARN, "no presenter connection"), 1);
        drop(running);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stream_that_cannot_be_read_is_given_up_with_one_warning_and_made_again() {
        let _turn = turn();
        let events = Arc::new(Mutex::new(Vec::new()));
        let dispatch = tracing::Dispatch::new(Events(Arc::clone(&events)));
        let fake = Fake::new();
        let running = Running::with_log(fake.path(), &dispatch);
        let mut compositor = fake.accept();
        read_message(&mut compositor).unwrap();
        say_display(&mut compositor, 1);
        // One byte, which is no message.
        compositor.write_all(&[1, 0, 0, 0, 0xff]).unwrap();
        let mut again = fake.accept();
        assert_eq!(read_message(&mut again).unwrap(), hello());
        assert_eq!(
            compositor.read(&mut [0]).unwrap(),
            0,
            "the unreadable link is still open"
        );
        drop(running);
        let events = events.lock().unwrap();
        let warnings: Vec<_> = events
            .iter()
            .filter(|(level, _)| *level == tracing::Level::WARN)
            .map(|(_, text)| &text[..])
            .collect();
        assert!(
            matches!(warnings[..], [lost] if lost.starts_with("presenter connection lost error=not a message")),
            "{warnings:?}"
        );
    }
}
