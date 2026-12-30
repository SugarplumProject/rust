//! Client sockets: framing, send queues and the listener. What the messages mean
//! is [`sugarplum_windowserver_base`]'s business.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

use rustix::event::epoll::{self, CreateFlags, EventData, EventFlags};
use rustix::event::{EventfdFlags, eventfd};
use sugarplum_ipc::{ClientMessage, MessageDecoder, ServerMessage, encode, send_with_descriptors};
use sugarplum_models::{ConnectionId, PortHandle, WindowId};
use sugarplum_windowserver_base::{Backings, Delivery, Outgoing, WindowServer};

use crate::peer;

/// The most messages a client may leave unread before it is disconnected.
const QUEUE_LIMIT: usize = 256;

/// The same for the render server, which hears of the windows of all apps and whose end is the end of the session. Apps decide
/// how much it is told: each closed connection alone can take 64 windows with it. So this is far more than comes up while it is
/// busy, and only one that has stopped reading reaches it.
const RENDER_SERVER_QUEUE_LIMIT: usize = 65_536;

/// What the server does for one client before the others and the event loop have their turn, in bytes of window contents that
/// it copies. The message that uses it up is still handled, and the rest waits for the next turn. That only delays an app, but
/// an honest one does not notice: the budget is enough for eight windows of 2560x1600 pixels that change whole at once. The
/// render server has one turn for the windows of all apps, so those share it, and wait for each other but for nobody else.
const TURN_BUDGET: usize = 128 * 1024 * 1024;

/// What each message takes from [`TURN_BUDGET`] besides the bytes it has the server copy, because none is free. So a turn has
/// at most 1024 messages.
const MESSAGE_COST: usize = 128 * 1024;

const _: () = assert!(8 * (2560 * 1600 * 4 + MESSAGE_COST) <= TURN_BUDGET);

/// How many bytes are read from one client in a turn, give or take one read. The rest stays in the socket.
const TURN_READ: usize = 1024 * 1024;

/// A client's byte stream. Reads and writes must not block.
pub trait Transport: Read + Write {
    /// Stop the stream, so that the next read reports its end.
    fn close(&mut self);
    /// Write the start of a message as [`Write::write`] does, and pass the message's descriptors along with it. If it takes any
    /// byte, it has taken the descriptors, and if it fails, neither.
    fn write_with(&mut self, bytes: &[u8], descriptors: &[OwnedFd]) -> io::Result<usize>;
}

/// Reading takes bytes only: the kernel closes the descriptors that a client sends with them.
impl Transport for UnixStream {
    fn write_with(&mut self, bytes: &[u8], descriptors: &[OwnedFd]) -> io::Result<usize> {
        send_with_descriptors(self, bytes, descriptors)
    }

    fn close(&mut self) {
        let _ = self.shutdown(Shutdown::Both);
    }
}

/// The part of a memory object that a message writes. While the message is the last unsent one, a newer write to the same
/// part replaces it: the pointer's position is written for each motion.
#[derive(Clone, Copy, PartialEq, Eq)]
struct MemoryPart {
    handle: PortHandle,
    offset: u32,
    len: usize,
}

impl MemoryPart {
    const fn written_by(message: &ServerMessage) -> Option<Self> {
        match message {
            ServerMessage::MachMemoryWrite {
                handle,
                offset,
                bytes,
            } => Some(Self {
                handle: *handle,
                offset: *offset,
                len: bytes.len(),
            }),
            _ => None,
        }
    }
}

struct Unsent {
    bytes: Vec<u8>,
    /// What goes with the first byte. Empty once that is written: the server keeps no descriptor of a client's memory.
    descriptors: Vec<OwnedFd>,
    writes: Option<MemoryPart>,
}

struct Client<T> {
    stream: T,
    decoder: MessageDecoder,
    /// The messages that were read and not handled yet.
    received: VecDeque<ClientMessage>,
    outgoing: VecDeque<Unsent>,
    /// How many messages have left `outgoing`, so that its first one has this number.
    sent: u64,
    /// How many bytes of the first one are written.
    written: usize,
    /// How many messages may be in `outgoing`.
    limit: usize,
    /// The last `WindowLayers` of each window, by number, unless a message that has to stay before the next one came since.
    window_layers: BTreeMap<WindowId, u64>,
    /// Whether the event loop also waits for the stream to take more bytes.
    watching_write: bool,
    /// The client left too much unread. Nothing it sent is handled any more, and the next poll disconnects it.
    closed: bool,
}

impl<T: Transport> Client<T> {
    /// Read messages until there is no more or it is enough for this turn. Returns whether the client stays connected.
    fn receive(&mut self, id: ConnectionId) -> bool {
        let mut buffer = [0u8; 4096];
        let mut read = 0;
        while read < TURN_READ {
            match self.stream.read(&mut buffer) {
                Ok(0) => return false,
                Ok(n) => {
                    read += n;
                    self.decoder.push(&buffer[..n]);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    tracing::debug!(error = %e, "client read closed");
                    return false;
                }
            }
            loop {
                match self.decoder.next_message() {
                    Ok(Some(message)) => self.received.push_back(message),
                    Ok(None) => break,
                    Err(error) => {
                        tracing::warn!(client = id.0, %error, "closing client");
                        return false;
                    }
                }
            }
        }
        true
    }

    /// The next message to handle.
    fn next_message(&mut self) -> Option<ClientMessage> {
        if self.closed {
            return None;
        }
        self.received.pop_front()
    }

    /// The answer to a request for buffers of a client that has not even read the ones it got. Each unsent message keeps the
    /// memory of its buffers, whether the server still needs them or not. An honest client asks again.
    fn refuse_buffers(&self, message: &ClientMessage) -> Option<ServerMessage> {
        let &ClientMessage::RequestBuffers { wid, size } = message else {
            return None;
        };
        let mut unsent = self.outgoing.iter();
        let waiting = unsent.any(|unsent| !unsent.descriptors.is_empty());
        waiting.then_some(ServerMessage::BuffersRefused { wid, size })
    }

    fn queue(&mut self, message: &ServerMessage, descriptors: Vec<OwnedFd>) {
        if self.closed {
            return;
        }
        let mut bytes = Vec::new();
        encode(message, &mut bytes);
        if let Some(older) = self.replaced_by(message) {
            older.bytes = bytes;
            return;
        }
        if self.outgoing.len() >= self.limit {
            // Much can be queued between two flushes, also for a client that reads. If this fails, nothing gets shorter.
            let _ = self.flush();
        }
        if self.outgoing.len() >= self.limit {
            self.closed = true;
            // The event loop hears of it, and polls.
            self.stream.close();
            return;
        }
        match message {
            ServerMessage::PresenterAttached { .. } => self.limit = RENDER_SERVER_QUEUE_LIMIT,
            ServerMessage::WindowLayers(layers) => {
                let number = self.sent + self.outgoing.len() as u64;
                self.window_layers.insert(layers.wid, number);
            }
            // What the client does with these depends on the layers that it was told of before.
            ServerMessage::WindowGone { wid }
            | ServerMessage::BuffersDropped { wid, .. }
            | ServerMessage::WindowBuffers { wid, .. } => {
                self.window_layers.remove(wid);
            }
            _ => {}
        }
        self.outgoing.push_back(Unsent {
            bytes,
            descriptors,
            writes: MemoryPart::written_by(message),
        });
    }

    /// The unsent message that a newer one makes pointless, and whose place that takes. One that is partly written is none.
    fn replaced_by(&mut self, message: &ServerMessage) -> Option<&mut Unsent> {
        let at = match message {
            ServerMessage::MachMemoryWrite { .. } => {
                let same = self.outgoing.back()?.writes == MemoryPart::written_by(message);
                same.then(|| self.outgoing.len() - 1)?
            }
            ServerMessage::WindowLayers(layers) => {
                let number = self.window_layers.get(&layers.wid)?;
                usize::try_from(number.checked_sub(self.sent)?).ok()?
            }
            _ => return None,
        };
        if at == 0 && self.written != 0 {
            return None;
        }
        self.outgoing.get_mut(at)
    }

    /// Write as much of the queue as the stream takes.
    fn flush(&mut self) -> io::Result<()> {
        while let Some(Unsent {
            bytes, descriptors, ..
        }) = self.outgoing.front_mut()
        {
            let written = if descriptors.is_empty() {
                self.stream.write(&bytes[self.written..])
            } else {
                self.stream.write_with(bytes, descriptors)
            };
            match written {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => {
                    descriptors.clear();
                    self.written += n;
                    if self.written == bytes.len() {
                        self.outgoing.pop_front();
                        self.sent += 1;
                        self.written = 0;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

/// The connected clients' streams.
pub struct Clients<T> {
    map: BTreeMap<ConnectionId, Client<T>>,
}

impl<T> Default for Clients<T> {
    fn default() -> Self {
        Self {
            map: BTreeMap::new(),
        }
    }
}

impl<T: Transport> Clients<T> {
    pub fn add(&mut self, id: ConnectionId, stream: T) {
        self.map.insert(
            id,
            Client {
                stream,
                decoder: MessageDecoder::default(),
                received: VecDeque::new(),
                outgoing: VecDeque::new(),
                sent: 0,
                written: 0,
                limit: QUEUE_LIMIT,
                window_layers: BTreeMap::new(),
                watching_write: false,
                closed: false,
            },
        );
        tracing::info!("client connected (total={})", self.map.len());
    }

    /// Queue a message. Answers are written at once and the rest on the next flush, so
    /// that a newer pointer position or list of layers can still replace an older one.
    pub fn deliver(&mut self, delivery: Delivery) {
        let Some(client) = self.map.get_mut(&delivery.to) else {
            return;
        };
        let reply = matches!(
            delivery.message,
            ServerMessage::PresenterAttached { .. }
                | ServerMessage::PresenterRefused
                | ServerMessage::MachReply { .. }
                | ServerMessage::Screenshot(_)
                | ServerMessage::WindowList(_)
                | ServerMessage::WindowBuffers { .. }
                | ServerMessage::BuffersRefused { .. }
                | ServerMessage::BufferReleased { .. }
        );
        client.queue(&delivery.message, delivery.descriptors);
        if reply {
            // A failed write shows up again on the next poll, which disconnects.
            let _ = client.flush();
        }
    }

    /// Write what is queued. `watch` is called for each client whose need to
    /// hear that its stream takes more bytes has changed.
    pub fn flush(&mut self, mut watch: impl FnMut(&T, bool)) {
        for client in self.map.values_mut() {
            // A broken stream is also reported to the event loop, and the next
            // poll disconnects it.
            let _ = client.flush();
            let blocked = !client.outgoing.is_empty();
            if blocked != client.watching_write {
                client.watching_write = blocked;
                watch(&client.stream, blocked);
            }
        }
    }

    /// Write what is queued, read what has arrived and let `server` handle it. If a client sent more than it handles in a turn,
    /// the rest waits, in order, for the next call ([`Clients::has_unhandled`]). The returned effects have no deliveries left
    /// in them.
    pub fn poll<B: Backings>(&mut self, server: &mut WindowServer<B>) -> Outgoing {
        let mut closed = Vec::new();
        for (&id, client) in &mut self.map {
            // A client that is behind is not read from, so that what it has the server keep stays bounded.
            let behind = !client.received.is_empty();
            let connected =
                !client.closed && client.flush().is_ok() && (behind || client.receive(id));
            if !connected {
                closed.push(id);
            }
        }

        for id in &closed {
            self.map.remove(id);
            tracing::info!("client disconnected (remaining={})", self.map.len());
        }
        let mut result = Outgoing::default();
        for id in closed {
            let effects = server.disconnect(id);
            self.apply(effects, &mut result);
        }
        let clients = self.map.iter();
        let waiting: Vec<_> = clients
            .filter(|(_, client)| !client.received.is_empty())
            .map(|(&id, _)| id)
            .collect();
        for id in waiting {
            self.handle(id, server, &mut result);
        }
        result
    }

    /// Whether a client sent more than the last [`Clients::poll`] handled. The next one has to come although nothing arrives.
    pub fn has_unhandled(&self) -> bool {
        self.map.values().any(|client| !client.received.is_empty())
    }

    /// Handle what a client sent, as far as its turn goes.
    fn handle<B: Backings>(
        &mut self,
        id: ConnectionId,
        server: &mut WindowServer<B>,
        result: &mut Outgoing,
    ) {
        let mut used = 0;
        while used < TURN_BUDGET {
            let Some(client) = self.map.get_mut(&id) else {
                return;
            };
            let Some(message) = client.next_message() else {
                return;
            };
            let effects = client.refuse_buffers(&message).map_or_else(
                || server.handle(id, message),
                |refusal| {
                    tracing::debug!(client = id.0, "window buffers refused: the last are unread");
                    let mut effects = Outgoing::default();
                    effects.deliveries.push(Delivery {
                        to: id,
                        message: refusal,
                        descriptors: Vec::new(),
                    });
                    effects
                },
            );
            used += MESSAGE_COST + effects.copied;
            self.apply(effects, result);
        }
    }

    /// Deliver an event's messages and add the rest of its effects to `result`.
    fn apply(&mut self, effects: Outgoing, result: &mut Outgoing) {
        for delivery in effects.deliveries {
            self.deliver(delivery);
        }
        result.screenshots.extend(effects.screenshots);
        result.window_lists.extend(effects.window_lists);
        result.redraw |= effects.redraw;
        result.render_server_gone |= effects.render_server_gone;
    }
}

/// The listening socket and the clients on it, watched by one epoll instance
/// so that the event loop has a single descriptor to wait on.
pub struct IpcServer {
    listener: UnixListener,
    socket_path: PathBuf,
    /// The program that is trusted to be the render server ([`peer::identify`]).
    render_server: Option<PathBuf>,
    poller: OwnedFd,
    /// An event count that is not zero while a client sent more than the last poll handled. It ends the wait of the event loop,
    /// which knows only what is left in the sockets.
    unhandled: OwnedFd,
    /// False after a failed accept, until [`IpcServer::resume_accepting`].
    accepting: bool,
    pub clients: Clients<UnixStream>,
}

/// Start watching `source` for input.
fn watch_input(poller: &OwnedFd, source: impl AsFd) -> io::Result<()> {
    epoll::add(poller, source, EventData::new_u64(0), EventFlags::IN)?;
    Ok(())
}

impl IpcServer {
    pub fn bind(socket_path: &Path, render_server: Option<PathBuf>) -> io::Result<Self> {
        if socket_path.exists() {
            let _ = fs::remove_file(socket_path);
        }
        if let Some(parent) = socket_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let listener = UnixListener::bind(socket_path)?;
        listener.set_nonblocking(true)?;
        fs::set_permissions(socket_path, fs::Permissions::from_mode(0o666))?;
        let poller = epoll::create(CreateFlags::CLOEXEC)?;
        watch_input(&poller, &listener)?;
        let unhandled = eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?;
        watch_input(&poller, &unhandled)?;
        tracing::info!("listening on unix socket {}", socket_path.display());
        Ok(Self {
            listener,
            socket_path: socket_path.to_path_buf(),
            render_server,
            poller,
            unhandled,
            accepting: true,
            clients: Clients::default(),
        })
    }

    /// A descriptor that is readable while [`IpcServer::poll`] has work to do.
    pub fn readiness_fd(&self) -> io::Result<OwnedFd> {
        self.poller.try_clone()
    }

    /// Accept new clients, then [`Clients::poll`].
    pub fn poll<B: Backings>(&mut self, server: &mut WindowServer<B>) -> Outgoing {
        while self.accepting {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    // Closing a client's stream also ends the watch on it.
                    let ready = stream
                        .set_nonblocking(true)
                        .and_then(|()| watch_input(&self.poller, &stream));
                    match ready {
                        Ok(()) => {
                            let peer = peer::identify(&stream, self.render_server.as_deref());
                            if let Some(id) = server.connect(peer) {
                                self.clients.add(id, stream);
                            }
                        }
                        Err(e) => tracing::warn!("could not watch a client: {e}"),
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    tracing::warn!("accept error: {e}");
                    // The connection stays pending, which would wake the loop again at once.
                    self.accepting = epoll::delete(&self.poller, &self.listener).is_err();
                    break;
                }
            }
        }
        // This makes the count zero. It fails if it is.
        let _ = rustix::io::read(&self.unhandled, &mut [0u8; 8]);
        let effects = self.clients.poll(server);
        if self.clients.has_unhandled()
            && let Err(e) = rustix::io::write(&self.unhandled, &1u64.to_ne_bytes())
        {
            tracing::warn!(error = %e, "could not ask for another poll");
        }
        effects
    }

    /// Watch the listener again after a failed accept.
    pub fn resume_accepting(&mut self) {
        if !self.accepting {
            self.accepting = watch_input(&self.poller, &self.listener).is_ok();
        }
    }

    /// Write the queued events, and wait for room where a client has none.
    pub fn flush(&mut self) {
        let poller = &self.poller;
        self.clients.flush(|stream, blocked| {
            let mut flags = EventFlags::IN;
            flags.set(EventFlags::OUT, blocked);
            if let Err(e) = epoll::modify(poller, stream, EventData::new_u64(0), flags) {
                tracing::warn!("could not watch a client: {e}");
            }
        });
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.socket_path);
    }
}

/// The transport, over in-memory streams.
#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use sugarplum_ipc::{BUFFERS_PER_WINDOW, ServerStream};
    use sugarplum_models::{
        BackingType, BufferId, ContextId, DesktopPoint, DesktopSize, DisplayScale, FrameNumber,
        HostTime, OrderMode, OrderPlace, Pid, PixelScale, PixelSize, PortKind, Rows,
        ScreenshotError, ScreenshotFlags, Seq, Stride, WindowBox, WindowId, WindowLayers,
        WindowTags,
    };
    use sugarplum_skylight_protocol::formats::region::Region;
    use sugarplum_skylight_protocol::handshake::{
        ClientFlags, GetSessionPort, GetSessionPortReply, NewConnectionPort,
    };
    use sugarplum_skylight_protocol::message::Message;
    use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};
    use sugarplum_skylight_protocol::session::SessionUser;
    use sugarplum_skylight_protocol::shmem::GetEventShmem;
    use sugarplum_skylight_protocol::window::{CreateWindow, OrderWindow, SetWindowLayerContext};
    use sugarplum_windowserver_base::{Config, Input, Peer, WindowKey, WindowServer};

    use super::*;
    use crate::compositor::Mappings;

    /// A message as a client writes it.
    fn encoded(message: &ClientMessage) -> Vec<u8> {
        let mut bytes = Vec::new();
        encode(message, &mut bytes);
        bytes
    }

    /// The messages in what the server wrote.
    fn decoded(bytes: &[u8]) -> Vec<ServerMessage> {
        let mut decoder = MessageDecoder::default();
        decoder.push(bytes);
        std::iter::from_fn(|| decoder.next_message().unwrap()).collect()
    }

    /// A Mach request as the relay forwards it. A token of 0 stands for none.
    fn mach_request(pid: u32, token: u32, port: PortKind, request: &[u8]) -> Vec<u8> {
        encoded(&ClientMessage::MachRequest {
            pid: Pid(pid),
            token: (token != 0).then_some(Seq(token)),
            port,
            msgh_id: Message::parse(request).unwrap().header.id,
            payload: request.to_vec(),
        })
    }

    /// A request that is answered on any connection.
    fn get_session_port(pid: u32, token: u32) -> Vec<u8> {
        let request = RequestMessage::encode(&GetSessionPort);
        mach_request(pid, token, PortKind::Service, &request)
    }

    fn new_connection_port(pid: u32, token: u32) -> Vec<u8> {
        let request = NewConnectionPort {
            event_port: PortHandle(7),
            bundle: "com.apple.calculator".into(),
            flags: ClientFlags([0, 0, 1]),
        };
        mach_request(pid, token, PortKind::Session, &request.encode())
    }

    /// A request that is refused at once, on any connection.
    fn bad_screenshot() -> Vec<u8> {
        encoded(&ClientMessage::Screenshot {
            name: "../a.png".into(),
            flags: ScreenshotFlags::empty(),
        })
    }

    #[derive(Default)]
    struct Buffers {
        incoming: VecDeque<u8>,
        outgoing: Vec<u8>,
        /// How many more bytes writes accept.
        room: usize,
        closed: bool,
        /// After how many bytes descriptors were passed.
        passed: Vec<(usize, Vec<OwnedFd>)>,
    }

    /// One end of a connection, shared with the test playing the client.
    #[derive(Clone, Default)]
    pub(crate) struct Pipe(Rc<RefCell<Buffers>>);

    impl Read for Pipe {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let mut pipe = self.0.borrow_mut();
            if pipe.closed {
                return Ok(0);
            }
            if pipe.incoming.is_empty() {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            pipe.incoming.read(buffer)
        }
    }

    impl Write for Pipe {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            let mut pipe = self.0.borrow_mut();
            let n = buffer.len().min(pipe.room);
            if n == 0 {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            pipe.room -= n;
            pipe.outgoing.extend_from_slice(&buffer[..n]);
            Ok(n)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Transport for Pipe {
        fn close(&mut self) {
            self.0.borrow_mut().closed = true;
        }

        fn write_with(&mut self, bytes: &[u8], descriptors: &[OwnedFd]) -> io::Result<usize> {
            let at = self.0.borrow().outgoing.len();
            let written = self.write(bytes)?;
            let passed = descriptors.iter().map(|one| one.try_clone().unwrap());
            self.0.borrow_mut().passed.push((at, passed.collect()));
            Ok(written)
        }
    }

    impl Pipe {
        pub(crate) fn write_in(&self, bytes: &[u8]) {
            self.0.borrow_mut().incoming.extend(bytes);
        }

        fn set_room(&self, room: usize) {
            self.0.borrow_mut().room = room;
        }

        fn hang_up(&self) {
            self.0.borrow_mut().closed = true;
        }

        /// What has been written so far, taking it off the pipe.
        fn received(&self) -> Vec<ServerMessage> {
            decoded(&std::mem::take(&mut self.0.borrow_mut().outgoing))
        }

        /// The Mach replies among what has been written, by token.
        fn mach_replies(&self) -> Vec<(Seq, Vec<u8>)> {
            self.received()
                .into_iter()
                .filter_map(|message| match message {
                    ServerMessage::MachReply { token, payload } => Some((token, payload)),
                    _ => None,
                })
                .collect()
        }

        /// The pointer positions among what has been written.
        fn positions(&self) -> Vec<[f32; 2]> {
            self.received()
                .into_iter()
                .filter_map(|message| match message {
                    ServerMessage::MachMemoryWrite {
                        offset: 0, bytes, ..
                    } => {
                        let (x, y) = bytes.split_first_chunk().unwrap();
                        Some([*x, y.try_into().unwrap()].map(f32::from_le_bytes))
                    }
                    _ => None,
                })
                .collect()
        }
    }

    /// The server and its clients on pipes.
    pub(crate) struct Harness {
        pub(crate) server: WindowServer<Mappings>,
        clients: Clients<Pipe>,
    }

    impl Harness {
        pub(crate) fn new() -> Self {
            let config = Config {
                desktop: DesktopSize::new(1280, 800),
                scale: DisplayScale::default(),
                hotkeys: false,
            };
            Self {
                server: WindowServer::new(config, SessionUser::default(), Mappings::default()),
                clients: Clients::default(),
            }
        }

        /// A connection that reads everything it is sent.
        fn connect(&mut self) -> (ConnectionId, Pipe) {
            self.connect_from(Peer::Unknown)
        }

        /// The same from a process that the transport found out about.
        fn connect_from(&mut self, peer: impl Into<Peer>) -> (ConnectionId, Pipe) {
            let id = self.server.connect(peer).unwrap();
            let pipe = Pipe::default();
            pipe.set_room(usize::MAX);
            self.clients.add(id, pipe.clone());
            (id, pipe)
        }

        /// The connection of an app.
        pub(crate) fn app(&mut self, pid: u32) -> (ConnectionId, Pipe) {
            let (id, pipe) = self.connect();
            pipe.write_in(&new_connection_port(pid, 1));
            self.poll();
            let replies = pipe.mach_replies();
            assert_eq!(replies.len(), 1);
            let reply = Message::parse(&replies[0].1).unwrap();
            assert_eq!(reply.body[8..12], id.0.to_le_bytes());
            (id, pipe)
        }

        /// The connection the pointer's position is written to.
        fn pointer_watcher(&mut self) -> Pipe {
            let (_, pipe) = self.connect();
            let request = RequestMessage::encode(&GetEventShmem);
            pipe.write_in(&mach_request(40, 1, PortKind::Session, &request));
            self.poll();
            // What a new memory object starts with goes out on the next poll.
            self.poll();
            pipe.received();
            pipe
        }

        /// Serve the pipes, and report whether the screen changed.
        pub(crate) fn poll(&mut self) -> bool {
            self.clients.poll(&mut self.server).redraw
        }

        fn input(&mut self, input: Input) {
            for delivery in self.server.input(input, HostTime::from_nanos(1)).deliveries {
                self.clients.deliver(delivery);
            }
        }

        fn motion(&mut self, x: i32) {
            self.input(Input::Motion(DesktopPoint::new(x, 50)));
        }

        /// The render server's connection, attached.
        fn render_server(&mut self) -> Pipe {
            let (id, pipe) = self.connect_from(Peer::RenderServer(Pid(6)));
            pipe.write_in(&encoded(&ClientMessage::PresentLayerContexts));
            self.poll();
            assert!(self.server.is_presenter(id));
            // What the windows show goes out on the next poll.
            self.poll();
            pipe.received();
            pipe
        }

        /// A connection that presents a process's frames.
        pub(crate) fn presenter(&mut self, pid: u32) -> Pipe {
            let (_, presenter) = self.connect_from(Some(Pid(pid)));
            presenter.write_in(&encoded(&ClientMessage::Present { pid: Pid(pid) }));
            self.poll();
            presenter.received();
            presenter
        }

        /// Get a window shared buffers.
        pub(crate) fn buffers(
            &mut self,
            presenter: &Pipe,
            window: WindowKey,
            size: PixelSize,
        ) -> Drawing {
            presenter.write_in(&encoded(&request(window, size)));
            self.poll();
            let received = presenter.received();
            let Some(&ServerMessage::WindowBuffers { buffers, .. }) = received.last() else {
                panic!("no buffers: {received:?}");
            };
            let (_, files) = presenter.0.borrow_mut().passed.pop().unwrap();
            Drawing {
                window,
                size,
                buffers,
                files,
            }
        }

        /// Have an app ask for something that is not answered.
        pub(crate) fn ask(&mut self, app: &Pipe, pid: u32, request: &impl RequestMessage) {
            app.write_in(&mach_request(
                pid,
                0,
                PortKind::Connection,
                &request.encode(),
            ));
            self.poll();
        }

        /// Give an app a window that is on screen and has a frame.
        fn window(&mut self, app: &Pipe, pid: u32) -> WindowKey {
            let key = create_window(self, app, pid);
            let presenter = self.presenter(pid);
            let drawing = self.buffers(&presenter, key, FRAME);
            presenter.write_in(&drawing.flush(0, 1, Rows::all(FRAME)));
            self.poll();
            self.server.mark_presented(key);
            // Whatever that queued goes out on the next poll.
            self.poll();
            app.received();
            key
        }
    }

    /// The shared buffers of a window, as its app has them.
    pub(crate) struct Drawing {
        window: WindowKey,
        size: PixelSize,
        buffers: [BufferId; BUFFERS_PER_WINDOW],
        files: Vec<OwnedFd>,
    }

    impl Drawing {
        /// Fill rows of a buffer with one byte.
        pub(crate) fn fill(&self, buffer: usize, rows: Rows, byte: u8) {
            let range = rows.bytes(Stride::packed(self.size.width));
            let bytes = vec![byte; range.len()];
            let written = rustix::io::pwrite(&self.files[buffer], &bytes, range.start as u64);
            assert_eq!(written, Ok(bytes.len()));
        }

        /// The message that presents rows of a buffer.
        pub(crate) fn flush(&self, buffer: usize, frame: u32, rows: Rows) -> Vec<u8> {
            encoded(&ClientMessage::Flush {
                wid: self.window.1,
                buffer: self.buffers[buffer],
                frame: FrameNumber(frame),
                rows,
            })
        }
    }

    const fn request((_, wid): WindowKey, size: PixelSize) -> ClientMessage {
        ClientMessage::RequestBuffers { wid, size }
    }

    /// The size of the frames of a window that [`create_window`] made.
    pub(crate) const FRAME: PixelSize = PixelSize::new(100, 100);

    /// A window of an app, 100 by 100 and ordered in.
    pub(crate) fn create_window(harness: &mut Harness, app: &Pipe, pid: u32) -> WindowKey {
        create_window_of(harness, app, pid, (100, 100))
    }

    /// The same with another width and height.
    fn create_window_of(
        harness: &mut Harness,
        app: &Pipe,
        pid: u32,
        (width, height): (i32, i32),
    ) -> WindowKey {
        let bounds = WindowBox::new(euclid::point2(0, 0), euclid::point2(width, height));
        let create = CreateWindow {
            backing: BackingType::Buffered,
            shape: Region::from_box(bounds).cast_unit(),
            flags: 0,
            tags: WindowTags::default(),
            extra: 0,
        };
        app.write_in(&mach_request(
            pid,
            2,
            PortKind::Connection,
            &create.encode(),
        ));
        harness.poll();
        let created = app.mach_replies().remove(0).1;
        let body = Message::parse(&created).unwrap().body;
        let wid = WindowId(u32::from_le_bytes(body[8..12].try_into().unwrap()));
        let order = OrderWindow {
            wid,
            mode: OrderMode::Place(OrderPlace::Above),
            relative: WindowId::NONE,
        };
        app.write_in(&mach_request(pid, 0, PortKind::Connection, &order.encode()));
        harness.poll();
        (Pid(pid), wid)
    }

    /// A window like [`create_window`]'s that shows a layer context.
    fn create_layers(harness: &mut Harness, app: &Pipe, pid: u32) -> WindowKey {
        let window = create_window(harness, app, pid);
        let context = SetWindowLayerContext {
            wid: window.1,
            context: ContextId(pid),
        };
        harness.ask(app, pid, &context);
        window
    }

    /// A presenter's frame, all of which changed.
    const fn frame(wid: WindowId, buffer: BufferId) -> ClientMessage {
        ClientMessage::Flush {
            wid,
            buffer,
            frame: FrameNumber(1),
            rows: Rows::all(FRAME),
        }
    }

    #[test]
    fn a_message_may_arrive_in_pieces() {
        let mut harness = Harness::new();
        let (_, pipe) = harness.connect();
        let request = get_session_port(10, 43);
        let (start, rest) = request.split_at(request.len() - 5);
        pipe.write_in(start);
        harness.poll();
        assert!(pipe.received().is_empty());
        pipe.write_in(rest);
        harness.poll();
        let want = ReplyMessage::encode(&GetSessionPortReply);
        assert_eq!(pipe.mach_replies(), [(Seq(43), want)]);
    }

    #[test]
    fn an_unsent_pointer_position_is_replaced_by_a_newer_one() {
        let mut harness = Harness::new();
        let pipe = harness.pointer_watcher();
        for x in [10, 20, 30] {
            harness.motion(x);
        }
        // Only answers are written before the next poll.
        assert!(pipe.received().is_empty());
        harness.poll();
        assert_eq!(pipe.positions(), [[30.0, 50.0]]);
    }

    #[test]
    fn a_partial_write_resumes_and_its_message_is_not_replaced() {
        let mut harness = Harness::new();
        let pipe = harness.pointer_watcher();
        harness.motion(10);
        pipe.set_room(7);
        harness.poll();
        harness.motion(20);
        pipe.set_room(usize::MAX);
        harness.poll();
        assert_eq!(pipe.positions(), [[10.0, 50.0], [20.0, 50.0]]);
    }

    #[test]
    fn a_client_that_stops_reading_is_disconnected_with_its_windows() {
        let mut harness = Harness::new();
        let (id, pipe) = harness.app(10);
        let key = harness.window(&pipe, 10);
        assert!(harness.server.window(key).is_some());
        pipe.set_room(0);
        for token in 0..=QUEUE_LIMIT as u32 {
            pipe.write_in(&get_session_port(10, token + 1));
        }
        harness.poll();
        assert!(harness.poll());
        assert!(harness.server.window(key).is_none());
        assert!(!harness.clients.map.contains_key(&id));
    }

    /// A client whose presenter gives every frame of a window of its app back.
    fn drawing_app() -> (Harness, Pipe, Drawing) {
        let mut harness = Harness::new();
        let (_, app) = harness.app(10);
        let window = create_window(&mut harness, &app, 10);
        let presenter = harness.presenter(10);
        let drawing = harness.buffers(&presenter, window, FRAME);
        (harness, presenter, drawing)
    }

    /// The numbers of the frames that a presenter was answered for, all of which were taken.
    fn answered(presenter: &Pipe) -> Vec<u32> {
        let received = presenter.received().into_iter();
        received
            .map(|message| match message {
                ServerMessage::BufferReleased {
                    frame, taken: true, ..
                } => frame.0,
                other => panic!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn a_client_that_sends_much_has_its_turn_and_then_the_others_have_theirs() {
        let (mut harness, presenter, drawing) = drawing_app();
        let (_, other) = harness.connect();
        let all: Vec<u32> = (1..=2000).collect();
        for &frame in &all {
            presenter.write_in(&drawing.flush(0, frame, Rows::all(FRAME)));
        }
        other.write_in(&bad_screenshot());
        harness.poll();
        // What a frame has the server copy counts, and the frame that uses the budget up is still taken.
        let in_a_turn = TURN_BUDGET.div_ceil(MESSAGE_COST + 40_000);
        let mut frames = answered(&presenter);
        assert_eq!(frames.len(), in_a_turn);
        assert_eq!(other.received().len(), 1);
        // The rest needs no more input, and is handled in order. The others are not held up by it.
        let mut polls = 1;
        while harness.clients.has_unhandled() {
            other.write_in(&bad_screenshot());
            harness.poll();
            polls += 1;
            assert_eq!(other.received().len(), 1);
            frames.extend(answered(&presenter));
        }
        assert_eq!(frames, all);
        assert_eq!(polls, all.len().div_ceil(in_a_turn));
    }

    #[test]
    fn the_render_server_has_one_turn_for_the_windows_of_all_apps() {
        let size = PixelSize::new(2560, 1600);
        let mut harness = Harness::new();
        let renderer = harness.render_server();
        let mut apps = Vec::new();
        let mut windows = Vec::new();
        for pid in [10, 11, 12] {
            let (_, app) = harness.app(pid);
            let window = create_window_of(&mut harness, &app, pid, (2560, 1600));
            let context = SetWindowLayerContext {
                wid: window.1,
                context: ContextId(pid),
            };
            harness.ask(&app, pid, &context);
            windows.push(harness.buffers(&renderer, window, size));
            apps.push(app);
        }
        let (_, other) = harness.connect();
        let all: Vec<u32> = (1..=30).collect();
        for (&frame, window) in all.iter().zip(windows.iter().cycle()) {
            renderer.write_in(&window.flush(0, frame, Rows::all(size)));
        }
        let in_a_turn = TURN_BUDGET.div_ceil(MESSAGE_COST + 2560 * 1600 * 4);
        let mut frames = Vec::new();
        let mut polls = 0;
        // Each poll takes one turn's frames, in order, answers the other client and goes back to the event loop.
        while polls == 0 || harness.clients.has_unhandled() {
            other.write_in(&bad_screenshot());
            harness.poll();
            polls += 1;
            assert_eq!(other.received().len(), 1);
            let turn = answered(&renderer);
            assert!(turn.len() <= in_a_turn, "{turn:?}");
            frames.extend(turn);
        }
        assert_eq!(frames, all);
        assert_eq!(polls, all.len().div_ceil(in_a_turn));
    }

    #[test]
    fn a_client_that_is_behind_is_not_read_from() {
        let mut harness = Harness::new();
        let (_, pipe) = harness.connect();
        let message = get_session_port(10, 0);
        pipe.write_in(&message.repeat(3 * TURN_READ / message.len()));
        let left = || pipe.0.borrow().incoming.len();
        let before = left();
        harness.poll();
        let read = before - left();
        assert!((TURN_READ..TURN_READ + 4096).contains(&read), "{read}");
        assert!(harness.clients.has_unhandled());
        harness.poll();
        assert_eq!(before - left(), read);
        // It is once that is handled.
        while harness.clients.has_unhandled() {
            harness.poll();
        }
        harness.poll();
        assert!(before - left() > read);
    }

    #[test]
    fn nothing_is_handled_of_a_client_after_it_left_too_much_unread() {
        let (mut harness, presenter, drawing) = drawing_app();
        let dirty = |harness: &Harness| harness.server.window(drawing.window).unwrap().dirty_rows();
        presenter.write_in(&drawing.flush(0, 1, Rows::all(FRAME)));
        harness.poll();
        harness.server.mark_presented(drawing.window);
        presenter.set_room(0);
        let row = |first| Rows { first, count: 1 };
        // The answer to the last of these is one too many, also for the render server.
        for frame in 0..=RENDER_SERVER_QUEUE_LIMIT as u32 {
            presenter.write_in(&drawing.flush(0, frame, row(0)));
        }
        presenter.write_in(&drawing.flush(0, 1000, row(50)));
        while !harness.clients.map.values().any(|client| client.closed) {
            harness.poll();
        }
        assert_eq!(dirty(&harness), row(0));
        let clients = harness.clients.map.len();
        harness.poll();
        assert_eq!(harness.clients.map.len(), clients - 1);
        assert_eq!(dirty(&harness), row(0));
        assert!(!harness.clients.has_unhandled());
    }

    #[test]
    fn a_client_gets_no_more_buffers_before_it_took_the_last_ones() {
        let (mut harness, presenter, Drawing { window, .. }) = drawing_app();
        presenter.set_room(0);
        for _ in 0..3 {
            presenter.write_in(&encoded(&request(window, FRAME)));
        }
        harness.poll();
        presenter.set_room(usize::MAX);
        harness.poll();
        let received = presenter.received();
        let refused = ServerMessage::BuffersRefused {
            wid: window.1,
            size: FRAME,
        };
        assert!(matches!(received[0], ServerMessage::WindowBuffers { .. }));
        assert_eq!(received[1..], [refused.clone(), refused]);
        // They are taken now.
        let _ = harness.buffers(&presenter, window, FRAME);
    }

    #[test]
    fn a_blocked_client_is_watched_for_room_until_its_queue_drains() {
        let mut harness = Harness::new();
        let pipe = harness.pointer_watcher();
        let mut changes = Vec::new();
        pipe.set_room(7);
        harness.motion(10);
        for _ in 0..2 {
            harness.clients.flush(|_, blocked| changes.push(blocked));
        }
        assert_eq!(changes, [true]);
        pipe.set_room(usize::MAX);
        harness.clients.flush(|_, blocked| changes.push(blocked));
        assert_eq!(changes, [true, false]);
    }

    #[test]
    fn mach_requests_are_answered_on_the_socket_that_sent_them() {
        let mut harness = Harness::new();
        let (_, pipe) = harness.connect();
        // A control socket carries requests from several processes and never names one.
        for (pid, token) in [(40, 1), (41, 2), (41, 0)] {
            pipe.write_in(&get_session_port(pid, token));
        }
        harness.poll();
        let want = ReplyMessage::encode(&GetSessionPortReply);
        assert_eq!(
            pipe.mach_replies(),
            [(Seq(1), want.clone()), (Seq(2), want)]
        );
        assert_eq!(harness.server.visible_windows().count(), 0);
    }

    #[test]
    fn a_relay_that_stops_reading_keeps_its_socket_and_gets_the_last_pointer_position() {
        let mut harness = Harness::new();
        let pipe = harness.pointer_watcher();
        pipe.set_room(0);
        for x in 1..=2 * QUEUE_LIMIT as i32 {
            harness.motion(x);
            harness.poll();
        }
        pipe.set_room(usize::MAX);
        harness.poll();
        assert_eq!(pipe.positions()[0], [512.0, 50.0]);
    }

    #[test]
    fn a_front_app_report_goes_to_the_control_socket_and_its_answer_comes_back() {
        use sugarplum_ipc::mach::FrontAppOutcome;
        use sugarplum_models::{ProcessSerialNumber, ReturnCode};
        use sugarplum_skylight_protocol::session::{CreateApplication, SetFrontProcess, Word};
        let mut harness = Harness::new();
        let (_, control) = harness.connect();
        control.write_in(&get_session_port(50, 1));
        let (_, app) = harness.app(50);
        assert_eq!(control.mach_replies().len(), 1);
        let psn = ProcessSerialNumber {
            high: 0,
            low: 0x2002,
        };
        let create = CreateApplication {
            psn,
            pid: Pid(50),
            name: "Calculator".into(),
            constants: [Word(0x186a6), Word(0x2030), Word(3)],
            trailer: [Word(0), Word(0), Word(0x10)],
        };
        let front = SetFrontProcess {
            psn,
            options: Word(0),
            window: WindowId::NONE,
        };
        for request in [
            RequestMessage::encode(&create),
            RequestMessage::encode(&front),
        ] {
            app.write_in(&mach_request(50, 2, PortKind::Connection, &request));
        }
        harness.poll();
        assert!(harness.server.awaits_front_report());
        harness.clients.flush(|_, _| {});
        let token = match control.received()[..] {
            [ServerMessage::MachFrontApp { psn: sent, token }] if sent == psn => token,
            ref other => panic!("{other:?}"),
        };
        // The two requests are answered meanwhile.
        assert_eq!(app.mach_replies().len(), 2);
        let outcome = FrontAppOutcome::Told(ReturnCode::SUCCESS);
        control.write_in(&encoded(&ClientMessage::MachFrontAppReported {
            token,
            outcome,
        }));
        harness.poll();
        assert!(!harness.server.awaits_front_report());
        harness.clients.flush(|_, _| {});
        let got = app.received();
        assert!(
            got.iter()
                .any(|message| matches!(message, ServerMessage::MachWake { .. })),
            "{got:?}"
        );
    }

    #[test]
    fn a_mach_client_socket_leaves_with_its_windows_when_it_closes() {
        let mut harness = Harness::new();
        let (id, pipe) = harness.app(50);
        harness.window(&pipe, 50);
        assert_eq!(harness.server.window_list().1, 1);
        assert!(harness.server.is_connected(Pid(50)));
        // The relay closes the socket when the client's connection port loses its senders.
        pipe.hang_up();
        harness.poll();
        assert!(!harness.clients.map.contains_key(&id));
        assert!(!harness.server.is_connected(Pid(50)));
        assert_eq!(harness.server.window_list().1, 0);
    }

    #[test]
    fn a_presenter_and_its_frame_in_one_write_do_not_outlive_the_app() {
        let mut harness = Harness::new();
        let (_, app) = harness.app(60);
        let (id, presenter) = harness.connect_from(Some(Pid(60)));
        let both = [
            encoded(&ClientMessage::Present { pid: Pid(60) }),
            encoded(&frame(WindowId(100), BufferId(1))),
        ];
        presenter.write_in(&both.concat());
        harness.poll();
        assert!(harness.server.is_presenter(id));
        app.hang_up();
        harness.poll();
        assert!(!harness.server.is_connected(Pid(60)));
    }

    /// The layers of a window, told apart by its width.
    fn layers(wid: u32, width: u32) -> ServerMessage {
        ServerMessage::WindowLayers(WindowLayers {
            wid: WindowId(wid),
            size: PixelSize::new(width, 2),
            scale: PixelScale::new(1.0),
            contexts: Vec::new(),
        })
    }

    #[test]
    fn a_client_that_reads_may_be_told_more_at_once_than_it_may_leave_unread() {
        let mut harness = Harness::new();
        let (id, pipe) = harness.connect();
        let told: Vec<_> = (0..=2 * QUEUE_LIMIT as u32)
            .map(|wid| layers(wid, 1))
            .collect();
        for message in &told {
            harness.clients.deliver(Delivery {
                to: id,
                message: message.clone(),
                descriptors: Vec::new(),
            });
        }
        harness.poll();
        assert_eq!(pipe.received(), told);
        assert!(harness.clients.map.contains_key(&id));
    }

    #[test]
    fn the_render_server_stays_when_many_windows_go_at_once() {
        let mut harness = Harness::new();
        let presenter = harness.render_server();
        let mut apps = Vec::new();
        for pid in 10..15 {
            let (_, app) = harness.app(pid);
            for _ in 0..64 {
                create_layers(&mut harness, &app, pid);
            }
            apps.push(app);
        }
        // Also if it is busy and reads later.
        for room in [usize::MAX, 0] {
            harness.poll();
            presenter.received();
            presenter.set_room(room);
            let going = apps.split_off(apps.len() - apps.len().div_ceil(2));
            for app in &going {
                app.hang_up();
            }
            let clients = harness.clients.map.len();
            harness.poll();
            presenter.set_room(usize::MAX);
            harness.poll();
            assert_eq!(harness.clients.map.len(), clients - going.len());
            let gone =
                |message: &ServerMessage| matches!(message, ServerMessage::WindowGone { .. });
            let received = presenter.received();
            assert!(received.iter().all(gone));
            assert_eq!(received.len(), 64 * going.len());
        }
    }

    #[test]
    fn a_render_server_that_was_busy_gets_the_last_layers_of_a_window() {
        let mut harness = Harness::new();
        let (_, app) = harness.app(10);
        let (_, wid) = create_layers(&mut harness, &app, 10);
        let presenter = harness.render_server();
        let mut show = |context| {
            let context = ContextId(context);
            harness.ask(&app, 10, &SetWindowLayerContext { wid, context });
        };
        // It has the start of one message, which stays as it is.
        presenter.set_room(3);
        for context in 100..=100 + 2 * QUEUE_LIMIT as u32 {
            show(context);
        }
        presenter.set_room(usize::MAX);
        harness.poll();
        let received = presenter.received().into_iter();
        let contexts: Vec<_> = received
            .map(|message| match message {
                ServerMessage::WindowLayers(layers) => layers.contexts[0].context.0,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(contexts, [100, 100 + 2 * QUEUE_LIMIT as u32]);
    }

    #[test]
    fn newer_layers_replace_unsent_ones_but_do_not_pass_what_depends_on_them() {
        let (wid, size) = (WindowId(5), PixelSize::new(1, 2));
        let buffers = [BufferId(1), BufferId(2)];
        let stays = [
            ServerMessage::WindowGone { wid },
            ServerMessage::BuffersDropped { wid, buffers },
            ServerMessage::WindowBuffers {
                wid,
                size,
                stride: Stride::packed(size.width),
                buffers,
            },
        ];
        for between in stays {
            let mut harness = Harness::new();
            let (to, pipe) = harness.connect();
            pipe.set_room(0);
            let told = [
                layers(5, 1),
                layers(6, 1),
                layers(5, 2),
                between.clone(),
                layers(5, 3),
                layers(6, 2),
                layers(5, 4),
            ];
            for message in told {
                harness.clients.deliver(Delivery {
                    to,
                    message,
                    descriptors: Vec::new(),
                });
            }
            pipe.set_room(usize::MAX);
            harness.poll();
            let expected = [layers(5, 2), layers(6, 2), between, layers(5, 4)];
            assert_eq!(pipe.received(), expected);
            // What was sent is not replaced.
            let message = layers(5, 5);
            harness.clients.deliver(Delivery {
                to,
                message: message.clone(),
                descriptors: Vec::new(),
            });
            harness.poll();
            assert_eq!(pipe.received(), [message]);
        }
    }

    #[test]
    fn the_session_is_over_once_the_render_server_hangs_up() {
        let mut harness = Harness::new();
        let claim = |harness: &mut Harness, peer| {
            let (_, pipe) = harness.connect_from(peer);
            pipe.write_in(&encoded(&ClientMessage::PresentLayerContexts));
            assert!(!harness.clients.poll(&mut harness.server).render_server_gone);
            pipe
        };
        let impostor = claim(&mut harness, Peer::Process(Pid(60)));
        assert_eq!(impostor.received(), [ServerMessage::PresenterRefused]);
        let real = claim(&mut harness, Peer::RenderServer(Pid(61)));
        assert!(matches!(
            real.received()[..],
            [ServerMessage::PresenterAttached { .. }]
        ));
        impostor.hang_up();
        assert!(!harness.clients.poll(&mut harness.server).render_server_gone);
        real.hang_up();
        assert!(harness.clients.poll(&mut harness.server).render_server_gone);
    }

    #[test]
    fn a_client_that_sends_what_is_no_message_is_disconnected_and_no_other() {
        // A length over the limit, and one byte that is no message.
        for bad in [&u32::MAX.to_le_bytes()[..], &[1, 0, 0, 0, 0xff]] {
            let mut harness = Harness::new();
            let (id, pipe) = harness.connect();
            let (other, fine) = harness.connect();
            pipe.write_in(bad);
            pipe.write_in(&bad_screenshot());
            fine.write_in(&bad_screenshot());
            harness.poll();
            assert!(!harness.clients.map.contains_key(&id));
            assert!(pipe.received().is_empty());
            assert!(harness.clients.map.contains_key(&other));
            let refused = ServerMessage::Screenshot(Err(ScreenshotError::Name));
            assert_eq!(fine.received(), [refused]);
        }
    }

    #[test]
    fn the_socket_accepts_and_answers() {
        let path = socket_path("answers");
        let mut ipc = IpcServer::bind(&path, None).expect("bind");
        let mut harness = Harness::new();
        let poller = ipc.readiness_fd().unwrap();
        let ready = || {
            let mut fds = [PollFd::new(&poller, PollFlags::IN)];
            poll(&mut fds, Some(&Timespec::default())).unwrap() == 1
        };
        assert!(!ready());
        let mut client = UnixStream::connect(&path).unwrap();
        assert!(ready());
        client.write_all(&get_session_port(10, 9)).unwrap();
        let _ = ipc.poll(&mut harness.server);
        assert!(!ready());
        let mut answer = [0; 4096];
        let len = client.read(&mut answer).unwrap();
        assert!(matches!(
            decoded(&answer[..len])[..],
            [ServerMessage::MachReply { token: Seq(9), .. }]
        ));

        // A client presents for the process that opened the socket, which is this one, and for no other.
        let own = std::process::id();
        let _apps = [own, own + 1].map(|pid| harness.app(pid));
        for (pid, accepted) in [(own + 1, false), (own, true)] {
            let present = encoded(&ClientMessage::Present { pid: Pid(pid) });
            client.write_all(&present).unwrap();
            let _ = ipc.poll(&mut harness.server);
            let len = client.read(&mut answer).unwrap();
            let answer = decoded(&answer[..len]);
            let attached = matches!(answer[..], [ServerMessage::PresenterAttached { .. }]);
            assert_eq!(attached, accepted, "{answer:?}");
        }
        drop(ipc);
        assert!(!path.exists());
    }

    #[test]
    fn the_event_loop_wakes_for_what_a_turn_left() {
        let (mut harness, mut ipc, mut client) = on_a_socket("turns");
        let poller = ipc.readiness_fd().unwrap();
        let ready = || {
            let mut fds = [PollFd::new(&poller, PollFlags::IN)];
            poll(&mut fds, Some(&Timespec::default())).unwrap() == 1
        };
        // One message more than there are in a turn, and only the last has an answer.
        let mut messages = get_session_port(10, 0).repeat(TURN_BUDGET / MESSAGE_COST);
        messages.extend(get_session_port(10, 9));
        client.write_all(&messages).unwrap();
        client.set_nonblocking(true).unwrap();
        let mut answer = [0; 4096];
        let _ = ipc.poll(&mut harness.server);
        let nothing = client.read(&mut answer).unwrap_err();
        assert_eq!(nothing.kind(), io::ErrorKind::WouldBlock);
        assert!(ready(), "the last message waits, and nothing more comes");
        let _ = ipc.poll(&mut harness.server);
        assert!(client.read(&mut answer).unwrap() > 0);
        assert!(!ready());
    }

    /// A message with descriptors, and the other ends of them: they read their end once every copy is closed.
    fn with_descriptors() -> (Delivery, [io::PipeReader; 2]) {
        let [(first, a), (second, b)] = [(); 2].map(|()| io::pipe().unwrap());
        let message = ServerMessage::WindowBuffers {
            wid: WindowId(100),
            size: PixelSize::new(1, 1),
            stride: Stride(4),
            buffers: [BufferId(1), BufferId(2)],
        };
        let delivery = Delivery {
            to: ConnectionId(0),
            message,
            descriptors: vec![a.into(), b.into()],
        };
        (delivery, [first, second])
    }

    #[test]
    fn descriptors_go_once_with_the_first_byte_of_their_message_and_are_closed_then() {
        let whole = {
            let mut bytes = Vec::new();
            encode(&with_descriptors().0.message, &mut bytes);
            bytes.len()
        };
        // However much the stream takes at first, and also if it is nothing.
        for room in 0..=whole {
            let mut harness = Harness::new();
            let (id, pipe) = harness.connect();
            pipe.write_in(&get_session_port(10, 1));
            harness.poll();
            let before = pipe.0.borrow().outgoing.len();
            pipe.set_room(room);
            let (delivery, ends) = with_descriptors();
            harness.clients.deliver(Delivery { to: id, ..delivery });
            assert_eq!(pipe.0.borrow().passed.len(), usize::from(room > 0));
            pipe.set_room(usize::MAX);
            pipe.write_in(&get_session_port(10, 2));
            harness.poll();

            let passed = std::mem::take(&mut pipe.0.borrow_mut().passed);
            let [(at, descriptors)] = &passed[..] else {
                panic!("{} times with room for {room}", passed.len());
            };
            assert_eq!((*at, descriptors.len()), (before, 2));
            let received = pipe.received();
            let buffers = |message: &ServerMessage| message.descriptors() == 2;
            assert_eq!(received.iter().filter(|one| buffers(one)).count(), 1);
            assert_eq!(received.len(), 3);
            // Only the client's are left.
            drop(passed);
            for mut end in ends {
                assert_eq!(end.read(&mut [0]).unwrap(), 0);
            }
        }
    }

    /// A path in `/tmp` whatever `TMPDIR` is: a socket's path is limited to about 100 bytes, and `TMPDIR` can be long.
    fn socket_path(name: &str) -> PathBuf {
        let pid = std::process::id();
        PathBuf::from(format!("/tmp/sugarplum-ipc-{name}-{pid}.sock"))
    }

    /// The server on a socket of its own, and a client of this process, connected but not accepted yet.
    fn on_a_socket(name: &str) -> (Harness, IpcServer, UnixStream) {
        let path = socket_path(name);
        let ipc = IpcServer::bind(&path, None).expect("bind");
        let client = UnixStream::connect(&path).unwrap();
        (Harness::new(), ipc, client)
    }

    #[test]
    fn the_server_takes_no_descriptors_from_a_client() {
        let (mut harness, mut ipc, client) = on_a_socket("takes-none");
        let (Delivery { descriptors, .. }, ends) = with_descriptors();
        let sent = send_with_descriptors(&client, &get_session_port(10, 9), &descriptors).unwrap();
        assert_eq!(sent, get_session_port(10, 9).len());
        drop(descriptors);
        let _ = ipc.poll(&mut harness.server);
        // The message counts, and the descriptors that came with it are closed.
        let mut answer = [0; 4096];
        let len = (&client).read(&mut answer).unwrap();
        assert!(matches!(
            decoded(&answer[..len])[..],
            [ServerMessage::MachReply { token: Seq(9), .. }]
        ));
        for mut end in ends {
            assert_eq!(end.read(&mut [0]).unwrap(), 0, "the server has it open");
        }
        assert_eq!(ipc.clients.map.len(), 1);
    }

    #[test]
    fn what_an_app_draws_into_its_buffers_becomes_its_windows_pixels() {
        let (mut harness, mut ipc, mut client) = on_a_socket("buffers");
        client.set_nonblocking(true).unwrap();
        let own = std::process::id();
        let (_, app) = harness.app(own);
        let key = create_window(&mut harness, &app, own);
        let size = PixelSize::new(100, 100);
        let mut stream = ServerStream::default();
        let mut ask = |harness: &mut Harness, message: &ClientMessage| {
            client.write_all(&encoded(message)).unwrap();
            let redraw = ipc.poll(&mut harness.server).redraw;
            // The answer is there at once, without another flush.
            stream.receive(&client).unwrap();
            let answer = stream.next_message().unwrap().unwrap();
            assert!(stream.next_message().unwrap().is_none());
            (answer, redraw)
        };
        let _ = ask(&mut harness, &ClientMessage::Present { pid: Pid(own) });
        let (answer, _) = ask(&mut harness, &request(key, size));
        let ServerMessage::WindowBuffers { buffers, .. } = answer.message else {
            panic!("{answer:?}");
        };
        let files = answer.buffers.unwrap();
        for (number, (file, buffer)) in (1..).zip(files.iter().zip(buffers)) {
            assert_eq!(rustix::io::pwrite(file, &[number; 40_000], 0), Ok(40_000));
            let frame = FrameNumber(number.into());
            let flush = ClientMessage::Flush {
                wid: key.1,
                buffer,
                frame,
                rows: Rows::all(size),
            };
            let (answer, redraw) = ask(&mut harness, &flush);
            let released = ServerMessage::BufferReleased {
                wid: key.1,
                buffer,
                frame,
                taken: true,
            };
            assert_eq!(answer.message, released);
            assert!(redraw && answer.buffers.is_none());
            let pixels = harness.server.backings().pixels(key).unwrap();
            assert_eq!(pixels, [number; 40_000]);
        }
    }
}
