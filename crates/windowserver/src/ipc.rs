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
use sugarplum_ipc::relay::ToRelay;
use sugarplum_ipc::render_server::{FromRenderServer, ToRenderServer};
use sugarplum_ipc::tool::ToTool;
use sugarplum_ipc::{DecodeError, Hello, MessageDecoder, encode, send_with_descriptors};
use sugarplum_models::{ConnectionId, PortHandle, WindowId};
use sugarplum_windowserver_base::{
    Backings, Delivery, FromClient, Outgoing, ToClient, WindowServer,
};

use crate::peer::{self, Trusted};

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
    const fn written_by(message: &ToClient) -> Option<Self> {
        match message {
            ToClient::Relay(ToRelay::MemoryWrite {
                handle,
                offset,
                bytes,
            }) => Some(Self {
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
    /// What the client said that it is. That decides how the rest of its stream is read, also while the server has not accepted
    /// it yet.
    claimed: Option<Hello>,
    /// The messages that were read and not handled yet.
    received: VecDeque<FromClient>,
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
    /// The client left too much unread, or the server refused it. Nothing it sent is handled any more, and the next poll
    /// disconnects it.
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
                match self.decode() {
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

    /// The next message in what was read: the hello, and then messages of the kind of client that it names.
    fn decode(&mut self) -> Result<Option<FromClient>, DecodeError> {
        let Some(claimed) = self.claimed else {
            self.claimed = self.decoder.next_message()?;
            return Ok(self.claimed.map(FromClient::Hello));
        };
        Ok(match claimed {
            Hello::Relay => self.decoder.next_message()?.map(FromClient::Relay),
            Hello::RenderServer => self.decoder.next_message()?.map(FromClient::RenderServer),
            Hello::Tool => self.decoder.next_message()?.map(FromClient::Tool),
        })
    }

    /// The next message to handle.
    fn next_message(&mut self) -> Option<FromClient> {
        if self.closed {
            return None;
        }
        self.received.pop_front()
    }

    /// The answer to a request for buffers of a client that has not even read the ones it got. Each unsent message keeps the
    /// memory of its buffers, whether the server still needs them or not. An honest client asks again.
    fn refuse_buffers(&self, message: &FromClient) -> Option<ToRenderServer> {
        let &FromClient::RenderServer(FromRenderServer::RequestBuffers { wid, size }) = message
        else {
            return None;
        };
        let mut unsent = self.outgoing.iter();
        let waiting = unsent.any(|unsent| !unsent.descriptors.is_empty());
        waiting.then_some(ToRenderServer::BuffersRefused { wid, size })
    }

    fn queue(&mut self, message: &ToClient, descriptors: Vec<OwnedFd>) {
        if self.closed {
            return;
        }
        let mut bytes = Vec::new();
        match message {
            ToClient::Relay(message) => encode(message, &mut bytes),
            ToClient::RenderServer(message) => encode(message, &mut bytes),
            ToClient::Tool(message) => encode(message, &mut bytes),
        }
        if let Some(older) = self.replaced_by(message) {
            older.bytes = bytes;
            return;
        }
        if self.outgoing.len() >= self.limit {
            // Much can be queued between two flushes, also for a client that reads. If this fails, nothing gets shorter.
            let _ = self.flush();
        }
        if self.outgoing.len() >= self.limit {
            self.close();
            return;
        }
        match message {
            ToClient::RenderServer(ToRenderServer::Attached) => {
                self.limit = RENDER_SERVER_QUEUE_LIMIT;
            }
            ToClient::RenderServer(ToRenderServer::WindowLayers(layers)) => {
                let number = self.sent + self.outgoing.len() as u64;
                self.window_layers.insert(layers.wid, number);
            }
            // What the client does with these depends on the layers that it was told of before.
            ToClient::RenderServer(
                ToRenderServer::WindowGone { wid }
                | ToRenderServer::BuffersDropped { wid, .. }
                | ToRenderServer::WindowBuffers { wid, .. },
            ) => {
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

    /// End the connection of a client that the server refused. It can still read what it was sent: an answer to a hello is the first
    /// message on its stream, which always has room for that.
    fn refuse(&mut self) {
        // If this fails the client is gone already.
        let _ = self.flush();
        self.close();
    }

    /// Stop the stream, and handle nothing that came on it any more.
    fn close(&mut self) {
        self.closed = true;
        self.received.clear();
        // The event loop hears of it, and polls.
        self.stream.close();
    }

    /// The unsent message that a newer one makes pointless, and whose place that takes. One that is partly written is none.
    fn replaced_by(&mut self, message: &ToClient) -> Option<&mut Unsent> {
        let at = match message {
            ToClient::Relay(ToRelay::MemoryWrite { .. }) => {
                let same = self.outgoing.back()?.writes == MemoryPart::written_by(message);
                same.then(|| self.outgoing.len() - 1)?
            }
            ToClient::RenderServer(ToRenderServer::WindowLayers(layers)) => {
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
                claimed: None,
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
            ToClient::Relay(ToRelay::Refused | ToRelay::Reply { .. })
                | ToClient::RenderServer(
                    ToRenderServer::Attached
                        | ToRenderServer::Refused
                        | ToRenderServer::WindowBuffers { .. }
                        | ToRenderServer::BuffersRefused { .. }
                        | ToRenderServer::BufferReleased { .. }
                )
                | ToClient::Tool(ToTool::Screenshot(_) | ToTool::WindowList(_))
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
                        message: refusal.into(),
                        descriptors: Vec::new(),
                    });
                    effects
                },
            );
            used += MESSAGE_COST + effects.copied;
            self.apply(effects, result);
        }
    }

    /// Deliver an event's messages, close the client that it refuses, and add the rest of its effects to `result`.
    fn apply(&mut self, effects: Outgoing, result: &mut Outgoing) {
        for delivery in effects.deliveries {
            self.deliver(delivery);
        }
        if let Some(client) = effects.close.and_then(|refused| self.map.get_mut(&refused)) {
            client.refuse();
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
    /// The programs that are trusted to be the Mach relay and the render server ([`peer::identify`]).
    trusted: Trusted,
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
    pub fn bind(socket_path: &Path, trusted: Trusted) -> io::Result<Self> {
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
            trusted,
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
                            let peer = peer::identify(&stream, &self.trusted);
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
    use sugarplum_ipc::ServerStream;
    use sugarplum_ipc::relay::FromRelay;
    use sugarplum_ipc::render_server::BUFFERS_PER_WINDOW;
    use sugarplum_ipc::tool::FromTool;
    use sugarplum_models::{
        BackingType, BufferId, DesktopPoint, DesktopSize, DisplayScale, FrameNumber, HostTime,
        LayerContextId, OrderMode, Pid, PixelScale, PixelSize, PortKind, RowBytes, Rows,
        ScreenshotError, ScreenshotFlags, Seq, WindowBox, WindowId, WindowLayers, WindowTags,
    };
    use sugarplum_skylight_protocol::formats::region::Region;
    use sugarplum_skylight_protocol::handshake::{
        GetSessionPort, GetSessionPortReply, NewConnectionPort,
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
    fn encoded(message: impl Into<FromClient>) -> Vec<u8> {
        let mut bytes = Vec::new();
        match message.into() {
            FromClient::Hello(message) => encode(&message, &mut bytes),
            FromClient::Relay(message) => encode(&message, &mut bytes),
            FromClient::RenderServer(message) => encode(&message, &mut bytes),
            FromClient::Tool(message) => encode(&message, &mut bytes),
        }
        bytes
    }

    /// The messages in what the server wrote to a client that says it is this.
    fn decoded(hello: Hello, bytes: &[u8]) -> Vec<ToClient> {
        let mut decoder = MessageDecoder::default();
        decoder.push(bytes);
        std::iter::from_fn(|| match hello {
            Hello::Relay => decoder.next_message().unwrap().map(ToClient::Relay),
            Hello::RenderServer => decoder.next_message().unwrap().map(ToClient::RenderServer),
            Hello::Tool => decoder.next_message().unwrap().map(ToClient::Tool),
        })
        .collect()
    }

    /// A Mach request as the relay forwards it. A token of 0 stands for none.
    fn mach_request(pid: u32, token: u32, port: PortKind, request: &[u8]) -> Vec<u8> {
        encoded(FromRelay::Request {
            pid: Pid(pid),
            token: (token != 0).then_some(Seq(token)),
            port,
            msgh_id: Message::parse(request).unwrap().header.id,
            payload: request.to_vec(),
        })
    }

    /// A request that is answered on any connection of the relay.
    fn get_session_port(pid: u32, token: u32) -> Vec<u8> {
        let request = RequestMessage::encode(&GetSessionPort);
        mach_request(pid, token, PortKind::Service, &request)
    }

    fn new_connection_port(pid: u32, token: u32) -> Vec<u8> {
        let request = NewConnectionPort {
            event_port: PortHandle(7),
            bundle: "com.apple.calculator".into(),
            unknown_56: 0,
            unknown_60: 0,
            unknown_64: 1,
        };
        mach_request(pid, token, PortKind::Session, &request.encode())
    }

    /// A request of a tool that is refused at once.
    fn bad_screenshot() -> Vec<u8> {
        encoded(FromTool::Screenshot {
            name: "../a.png".into(),
            flags: ScreenshotFlags::empty(),
        })
    }

    #[derive(Default)]
    struct Buffers {
        /// What the client has said that it is.
        hello: Option<Hello>,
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

        /// Say what the client is.
        fn greet(&self, hello: Hello) {
            self.0.borrow_mut().hello = Some(hello);
            self.write_in(&encoded(hello));
        }

        fn set_room(&self, room: usize) {
            self.0.borrow_mut().room = room;
        }

        fn hang_up(&self) {
            self.0.borrow_mut().closed = true;
        }

        /// What has been written so far, taking it off the pipe.
        fn received(&self) -> Vec<ToClient> {
            let mut pipe = self.0.borrow_mut();
            let bytes = std::mem::take(&mut pipe.outgoing);
            decoded(pipe.hello.expect("a client says hello first"), &bytes)
        }

        /// The Mach replies among what has been written, by token.
        fn mach_replies(&self) -> Vec<(Seq, Vec<u8>)> {
            self.received()
                .into_iter()
                .filter_map(|message| match message {
                    ToClient::Relay(ToRelay::Reply { token, payload }) => Some((token, payload)),
                    _ => None,
                })
                .collect()
        }

        /// The pointer positions among what has been written.
        fn positions(&self) -> Vec<[f32; 2]> {
            self.received()
                .into_iter()
                .filter_map(|message| match message {
                    ToClient::Relay(ToRelay::MemoryWrite {
                        offset: 0, bytes, ..
                    }) => {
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

        /// A connection of the relay, which reads everything it is sent.
        fn connect(&mut self) -> (ConnectionId, Pipe) {
            self.greet_from(Peer::Relay(Pid(5)), Hello::Relay)
        }

        /// A connection of a tool.
        fn tool(&mut self) -> Pipe {
            self.greet_from(Peer::Unknown, Hello::Tool).1
        }

        /// A connection of a process that says what it is, which the server has handled.
        fn greet_from(&mut self, peer: Peer, hello: Hello) -> (ConnectionId, Pipe) {
            let (id, pipe) = self.connect_from(peer);
            pipe.greet(hello);
            self.poll();
            (id, pipe)
        }

        /// A connection of a process that the transport found out about, which has said nothing yet.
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
        pub(crate) fn render_server(&mut self) -> Pipe {
            let (id, pipe) = self.greet_from(Peer::RenderServer(Pid(6)), Hello::RenderServer);
            assert!(self.server.is_render_server(id));
            // What the windows show goes out on the next poll.
            self.poll();
            pipe.received();
            pipe
        }

        /// Get a window shared buffers.
        pub(crate) fn buffers(
            &mut self,
            render_server: &Pipe,
            window: WindowKey,
            size: PixelSize,
        ) -> Drawing {
            render_server.write_in(&encoded(request(window, size)));
            self.poll();
            let received = render_server.received();
            let Some(&ToClient::RenderServer(ToRenderServer::WindowBuffers { buffers, .. })) =
                received.last()
            else {
                panic!("no buffers: {received:?}");
            };
            let (_, files) = render_server.0.borrow_mut().passed.pop().unwrap();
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

        /// Attach the render server, and give an app a window that is on screen and has a frame.
        fn window(&mut self, app: &Pipe, pid: u32) -> WindowKey {
            let key = create_window(self, app, pid);
            let render_server = self.render_server();
            let drawing = self.buffers(&render_server, key, FRAME);
            render_server.write_in(&drawing.flush(0, 1, Rows::all(FRAME)));
            self.poll();
            self.server.mark_presented(key);
            // Whatever that queued goes out on the next poll.
            self.poll();
            app.received();
            key
        }
    }

    /// The shared buffers of a window, as the render server has them.
    pub(crate) struct Drawing {
        window: WindowKey,
        size: PixelSize,
        buffers: [BufferId; BUFFERS_PER_WINDOW],
        files: Vec<OwnedFd>,
    }

    impl Drawing {
        /// Fill rows of a buffer with one byte.
        pub(crate) fn fill(&self, buffer: usize, rows: Rows, byte: u8) {
            let range = rows.bytes(RowBytes::packed(self.size.width));
            let bytes = vec![byte; range.len()];
            let written = rustix::io::pwrite(&self.files[buffer], &bytes, range.start as u64);
            assert_eq!(written, Ok(bytes.len()));
        }

        /// The message that presents rows of a buffer.
        pub(crate) fn flush(&self, buffer: usize, frame: u32, rows: Rows) -> Vec<u8> {
            encoded(FromRenderServer::Flush {
                wid: self.window.1,
                buffer: self.buffers[buffer],
                frame: FrameNumber(frame),
                rows,
            })
        }
    }

    const fn request((_, wid): WindowKey, size: PixelSize) -> FromRenderServer {
        FromRenderServer::RequestBuffers { wid, size }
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
            backing: BackingType::BUFFERED,
            shape: Region::from_box(bounds).cast_unit(),
            flags: 0,
            tags: WindowTags::empty(),
            unknown_72: 0,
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
            window: wid,
            mode: OrderMode::ABOVE,
            against: WindowId::NONE,
        };
        app.write_in(&mach_request(pid, 0, PortKind::Connection, &order.encode()));
        harness.poll();
        let context = SetWindowLayerContext {
            window: wid,
            context: LayerContextId(pid),
        };
        harness.ask(app, pid, &context);
        (Pid(pid), wid)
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
        let want = ReplyMessage::encode(&GetSessionPortReply {
            session: PortHandle::SESSION,
        });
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

    /// The render server with the buffers of an app's window.
    fn drawing_app() -> (Harness, Pipe, Drawing) {
        let mut harness = Harness::new();
        let (_, app) = harness.app(10);
        let window = create_window(&mut harness, &app, 10);
        let presenter = harness.render_server();
        let drawing = harness.buffers(&presenter, window, FRAME);
        (harness, presenter, drawing)
    }

    /// The numbers of the frames that a presenter was answered for, all of which were taken.
    fn answered(presenter: &Pipe) -> Vec<u32> {
        let received = presenter.received().into_iter();
        received
            .map(|message| match message {
                ToClient::RenderServer(ToRenderServer::BufferReleased {
                    frame,
                    taken: true,
                    ..
                }) => frame.0,
                other => panic!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn a_client_that_sends_much_has_its_turn_and_then_the_others_have_theirs() {
        let (mut harness, presenter, drawing) = drawing_app();
        let other = harness.tool();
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
            windows.push(harness.buffers(&renderer, window, size));
            apps.push(app);
        }
        let other = harness.tool();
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
            presenter.write_in(&encoded(request(window, FRAME)));
        }
        harness.poll();
        presenter.set_room(usize::MAX);
        harness.poll();
        let received = presenter.received();
        let refused = ToClient::RenderServer(ToRenderServer::BuffersRefused {
            wid: window.1,
            size: FRAME,
        });
        assert!(matches!(
            received[0],
            ToClient::RenderServer(ToRenderServer::WindowBuffers { .. })
        ));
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
        let want = ReplyMessage::encode(&GetSessionPortReply {
            session: PortHandle::SESSION,
        });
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
        use sugarplum_ipc::relay::FrontAppOutcome;
        use sugarplum_models::{FrontOptions, ProcessSerialNumber, ReturnCode};
        use sugarplum_skylight_protocol::session::{
            AuditSessionId, CreateApplication, ProcessNotificationMask, SetFrontProcess,
        };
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
            process: psn,
            pid: Pid(50),
            name: "Calculator".into(),
            session: AuditSessionId(0x186a6),
            unknown_44: 0x2030,
            unknown_48: 3,
            for_other: false,
            connection: ConnectionId(0),
            notifications: ProcessNotificationMask::from_bits_retain(0x10),
        };
        let front = SetFrontProcess {
            process: psn,
            options: FrontOptions::empty(),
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
            [
                ToClient::Relay(ToRelay::AppType { psn: asked }),
                ToClient::Relay(ToRelay::FrontApp { psn: sent, token }),
            ] if asked == psn && sent == psn => token,
            ref other => panic!("{other:?}"),
        };
        // The two requests are answered meanwhile.
        assert_eq!(app.mach_replies().len(), 2);
        let outcome = FrontAppOutcome::Told(ReturnCode::SUCCESS);
        control.write_in(&encoded(FromRelay::FrontAppReported { token, outcome }));
        harness.poll();
        assert!(!harness.server.awaits_front_report());
        harness.clients.flush(|_, _| {});
        let got = app.received();
        assert!(
            got.iter()
                .any(|message| matches!(message, ToClient::Relay(ToRelay::Wake { .. }))),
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

    /// The layers of a window, told apart by its width.
    fn layers(wid: u32, width: u32) -> ToClient {
        ToClient::RenderServer(ToRenderServer::WindowLayers(WindowLayers {
            wid: WindowId(wid),
            size: PixelSize::new(width, 2),
            scale: PixelScale::new(1.0),
            contexts: Vec::new(),
        }))
    }

    #[test]
    fn a_client_that_reads_may_be_told_more_at_once_than_it_may_leave_unread() {
        let mut harness = Harness::new();
        let (id, pipe) = harness.connect();
        let told: Vec<_> = (0..=2 * QUEUE_LIMIT as u32)
            .map(|port| {
                ToClient::Relay(ToRelay::Wake {
                    port: PortHandle(port),
                })
            })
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
                create_window(&mut harness, &app, pid);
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
            let gone = |message: &ToClient| {
                matches!(
                    message,
                    ToClient::RenderServer(ToRenderServer::WindowGone { .. })
                )
            };
            let received = presenter.received();
            assert!(received.iter().all(gone));
            assert_eq!(received.len(), 64 * going.len());
        }
    }

    #[test]
    fn a_render_server_that_was_busy_gets_the_last_layers_of_a_window() {
        let mut harness = Harness::new();
        let (_, app) = harness.app(10);
        let (_, wid) = create_window(&mut harness, &app, 10);
        let presenter = harness.render_server();
        let mut show = |context| {
            let context = LayerContextId(context);
            harness.ask(
                &app,
                10,
                &SetWindowLayerContext {
                    window: wid,
                    context,
                },
            );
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
                ToClient::RenderServer(ToRenderServer::WindowLayers(layers)) => {
                    layers.contexts[0].context.0
                }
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
            ToClient::RenderServer(ToRenderServer::WindowGone { wid }),
            ToClient::RenderServer(ToRenderServer::BuffersDropped { wid, buffers }),
            ToClient::RenderServer(ToRenderServer::WindowBuffers {
                wid,
                size,
                stride: RowBytes::packed(size.width),
                buffers,
            }),
        ];
        for between in stays {
            let mut harness = Harness::new();
            let (to, pipe) = harness.greet_from(Peer::RenderServer(Pid(6)), Hello::RenderServer);
            pipe.received();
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
            pipe.greet(Hello::RenderServer);
            assert!(!harness.clients.poll(&mut harness.server).render_server_gone);
            pipe
        };
        let impostor = claim(&mut harness, Peer::Process(Pid(60)));
        assert_eq!(
            impostor.received(),
            [ToClient::RenderServer(ToRenderServer::Refused)]
        );
        let real = claim(&mut harness, Peer::RenderServer(Pid(61)));
        assert_eq!(
            real.received(),
            [ToClient::RenderServer(ToRenderServer::Attached)]
        );
        impostor.hang_up();
        assert!(!harness.clients.poll(&mut harness.server).render_server_gone);
        real.hang_up();
        assert!(harness.clients.poll(&mut harness.server).render_server_gone);
    }

    #[test]
    fn a_client_that_sends_what_is_no_message_is_disconnected_and_no_other() {
        // A length over the limit, and one byte that is no message. As the first message and after the hello.
        for bad in [&u32::MAX.to_le_bytes()[..], &[1, 0, 0, 0, 0xff]] {
            for greets in [false, true] {
                let mut harness = Harness::new();
                let (id, pipe) = harness.connect_from(Peer::Unknown);
                let fine = harness.tool();
                if greets {
                    pipe.greet(Hello::Tool);
                }
                pipe.write_in(bad);
                pipe.write_in(&bad_screenshot());
                fine.write_in(&bad_screenshot());
                harness.poll();
                assert!(!harness.clients.map.contains_key(&id));
                assert!(pipe.0.borrow().outgoing.is_empty());
                assert_eq!(harness.clients.map.len(), 1);
                let refused = ToClient::Tool(ToTool::Screenshot(Err(ScreenshotError::Name)));
                assert_eq!(fine.received(), [refused]);
            }
        }
    }

    #[test]
    fn a_message_of_another_kind_of_client_or_a_second_hello_ends_the_connection() {
        let relay = (Peer::Relay(Pid(5)), Hello::Relay);
        let render_server = (Peer::RenderServer(Pid(6)), Hello::RenderServer);
        let tool = (Peer::Unknown, Hello::Tool);
        for ((peer, hello), message) in [
            (relay, bad_screenshot()),
            (relay, encoded(Hello::Relay)),
            (render_server, new_connection_port(10, 1)),
            (render_server, encoded(Hello::RenderServer)),
            (tool, new_connection_port(10, 1)),
            (tool, encoded(Hello::Relay)),
        ] {
            let mut harness = Harness::new();
            let (id, pipe) = harness.greet_from(peer, hello);
            pipe.received();
            pipe.write_in(&message);
            harness.poll();
            assert!(!harness.clients.map.contains_key(&id), "{hello:?}");
            assert!(pipe.received().is_empty());
            assert!(!harness.server.is_connected(Pid(10)));
        }
    }

    #[test]
    fn a_client_that_is_not_what_it_says_is_told_so_and_closed_with_the_rest_unhandled() {
        for (hello, refusal, rest) in [
            (
                Hello::Relay,
                ToClient::Relay(ToRelay::Refused),
                new_connection_port(10, 1),
            ),
            (
                Hello::RenderServer,
                ToClient::RenderServer(ToRenderServer::Refused),
                encoded(request((Pid(10), WindowId(1)), FRAME)),
            ),
        ] {
            let mut harness = Harness::new();
            let (id, pipe) = harness.connect_from(Peer::Process(Pid(60)));
            pipe.greet(hello);
            pipe.write_in(&rest);
            harness.poll();
            assert_eq!(pipe.received(), [refusal]);
            assert!(pipe.0.borrow().closed);
            assert!(!harness.clients.has_unhandled());
            assert!(!harness.server.is_connected(Pid(10)));
            harness.poll();
            assert!(!harness.clients.map.contains_key(&id));
        }
    }

    #[test]
    fn the_socket_accepts_and_answers() {
        let path = socket_path("answers");
        let mut ipc = IpcServer::bind(&path, Trusted::default()).expect("bind");
        let mut harness = Harness::new();
        let poller = ipc.readiness_fd().unwrap();
        let ready = || {
            let mut fds = [PollFd::new(&poller, PollFlags::IN)];
            poll(&mut fds, Some(&Timespec::default())).unwrap() == 1
        };
        assert!(!ready());
        let mut client = UnixStream::connect(&path).unwrap();
        assert!(ready());
        client.write_all(&encoded(Hello::Tool)).unwrap();
        client.write_all(&bad_screenshot()).unwrap();
        let _ = ipc.poll(&mut harness.server);
        assert!(!ready());
        let mut answer = [0; 4096];
        let len = client.read(&mut answer).unwrap();
        let refused = ToClient::Tool(ToTool::Screenshot(Err(ScreenshotError::Name)));
        assert_eq!(decoded(Hello::Tool, &answer[..len]), [refused]);

        // The process of a client is the one that opened the socket, which is this one and neither the relay nor the render server.
        // It can read why it is refused, and then the end of the stream.
        for (hello, refusal, rest) in [
            (
                Hello::Relay,
                ToClient::Relay(ToRelay::Refused),
                new_connection_port(10, 1),
            ),
            (
                Hello::RenderServer,
                ToClient::RenderServer(ToRenderServer::Refused),
                encoded(request((Pid(10), WindowId(1)), FRAME)),
            ),
        ] {
            let mut client = UnixStream::connect(&path).unwrap();
            let sent = [encoded(hello), rest].concat();
            client.write_all(&sent).unwrap();
            let _ = ipc.poll(&mut harness.server);
            // The event loop comes again for the end of the connection.
            assert!(ready());
            let _ = ipc.poll(&mut harness.server);
            assert!(!ready());
            assert_eq!(ipc.clients.map.len(), 1);
            let mut answer = Vec::new();
            client.read_to_end(&mut answer).unwrap();
            assert_eq!(decoded(hello, &answer), [refusal]);
        }
        assert!(!harness.server.is_connected(Pid(10)));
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
        // One message more than there are in a turn, with the hello, and only the last has an answer at once.
        let screenshot = encoded(FromTool::Screenshot {
            name: "a.png".into(),
            flags: ScreenshotFlags::empty(),
        });
        let mut messages = encoded(Hello::Tool);
        messages.extend(screenshot.repeat(TURN_BUDGET / MESSAGE_COST - 1));
        messages.extend(bad_screenshot());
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

    const BUFFERS: ToRenderServer = ToRenderServer::WindowBuffers {
        wid: WindowId(100),
        size: PixelSize::new(1, 1),
        stride: RowBytes(4),
        buffers: [BufferId(1), BufferId(2)],
    };

    /// A message with descriptors, and the other ends of them: they read their end once every copy is closed.
    fn with_descriptors() -> (Delivery, [io::PipeReader; 2]) {
        let [(first, a), (second, b)] = [(); 2].map(|()| io::pipe().unwrap());
        let delivery = Delivery {
            to: ConnectionId(0),
            message: BUFFERS.into(),
            descriptors: vec![a.into(), b.into()],
        };
        (delivery, [first, second])
    }

    #[test]
    fn descriptors_go_once_with_the_first_byte_of_their_message_and_are_closed_then() {
        let whole = {
            let mut bytes = Vec::new();
            encode(&BUFFERS, &mut bytes);
            bytes.len()
        };
        // However much the stream takes at first, and also if it is nothing.
        for room in 0..=whole {
            let mut harness = Harness::new();
            let (id, pipe) = harness.greet_from(Peer::RenderServer(Pid(6)), Hello::RenderServer);
            let before = pipe.0.borrow().outgoing.len();
            pipe.set_room(room);
            let (delivery, ends) = with_descriptors();
            harness.clients.deliver(Delivery { to: id, ..delivery });
            assert_eq!(pipe.0.borrow().passed.len(), usize::from(room > 0));
            pipe.set_room(usize::MAX);
            // The answer to this, that there is no such window, goes out on the next poll.
            pipe.write_in(&encoded(request((Pid(10), WindowId(1)), FRAME)));
            harness.poll();
            harness.poll();

            let passed = std::mem::take(&mut pipe.0.borrow_mut().passed);
            let [(at, descriptors)] = &passed[..] else {
                panic!("{} times with room for {room}", passed.len());
            };
            assert_eq!((*at, descriptors.len()), (before, 2));
            let received = pipe.received();
            let buffers = |message: &ToClient| message.descriptors() == 2;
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
        let ipc = IpcServer::bind(&path, Trusted::default()).expect("bind");
        let client = UnixStream::connect(&path).unwrap();
        (Harness::new(), ipc, client)
    }

    #[test]
    fn the_server_takes_no_descriptors_from_a_client() {
        let (mut harness, mut ipc, client) = on_a_socket("takes-none");
        let (Delivery { descriptors, .. }, ends) = with_descriptors();
        let messages = [encoded(Hello::Tool), bad_screenshot()].concat();
        let sent = send_with_descriptors(&client, &messages, &descriptors).unwrap();
        assert_eq!(sent, messages.len());
        drop(descriptors);
        let _ = ipc.poll(&mut harness.server);
        // The messages count, and the descriptors that came with them are closed.
        let mut answer = [0; 4096];
        let len = (&client).read(&mut answer).unwrap();
        assert_eq!(decoded(Hello::Tool, &answer[..len]).len(), 1);
        for mut end in ends {
            assert_eq!(end.read(&mut [0]).unwrap(), 0, "the server has it open");
        }
        assert_eq!(ipc.clients.map.len(), 1);
    }

    #[test]
    fn what_the_render_server_draws_into_a_windows_buffers_becomes_its_pixels() {
        let mut harness = Harness::new();
        // This process is not the render server for a listening socket, so its connection is made here.
        let (mut client, stream) = UnixStream::pair().unwrap();
        for end in [&client, &stream] {
            end.set_nonblocking(true).unwrap();
        }
        let mut clients = Clients::default();
        let render_server = Peer::RenderServer(Pid(6));
        clients.add(harness.server.connect(render_server).unwrap(), stream);
        let (_, app) = harness.app(10);
        let key = create_window(&mut harness, &app, 10);
        let size = PixelSize::new(100, 100);
        let mut stream = ServerStream::default();
        client.write_all(&encoded(Hello::RenderServer)).unwrap();
        let _ = clients.poll(&mut harness.server);
        clients.flush(|_, _| ());
        stream.receive(&client).unwrap();
        // That it is attached, and what the window shows.
        for _ in 0..2 {
            assert!(stream.next_message().unwrap().is_some());
        }
        let mut ask = |harness: &mut Harness, message: FromRenderServer| {
            client.write_all(&encoded(message)).unwrap();
            let redraw = clients.poll(&mut harness.server).redraw;
            // The answer is there at once, without another flush.
            stream.receive(&client).unwrap();
            let answer = stream.next_message().unwrap().unwrap();
            assert!(stream.next_message().unwrap().is_none());
            (answer, redraw)
        };
        let (answer, _) = ask(&mut harness, request(key, size));
        let ToRenderServer::WindowBuffers { buffers, .. } = answer.message else {
            panic!("{answer:?}");
        };
        let files = answer.buffers.unwrap();
        for (number, (file, buffer)) in (1..).zip(files.iter().zip(buffers)) {
            assert_eq!(rustix::io::pwrite(file, &[number; 40_000], 0), Ok(40_000));
            let frame = FrameNumber(number.into());
            let flush = FromRenderServer::Flush {
                wid: key.1,
                buffer,
                frame,
                rows: Rows::all(size),
            };
            let (answer, redraw) = ask(&mut harness, flush);
            let released = ToRenderServer::BufferReleased {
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
