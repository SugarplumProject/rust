//! The open connections: which process each is of, and what is kept for it.

mod app;

use std::collections::BTreeMap;

use rustc_hash::{FxHashMap, FxHashSet};
use sugarplum_ipc::Hello;
use sugarplum_models::{
    AppType, ConnectionId, MessageId, Pid, ProcessSerialNumber, ShowHideOperation,
};
use sugarplum_skylight_protocol::connection::{EventCaptureOptions, ServiceRequestId};
use sugarplum_skylight_protocol::session::{InterestOperation, NotificationKind};
use sugarplum_skylight_protocol::transaction::Opcode;

pub use app::{AppConnection, Application, ServiceRequest};

/// The first connection ID handed out.
const FIRST_CONNECTION: ConnectionId = ConnectionId(0x10001);

/// The process that opened a client's socket, as the transport found out. What the client says does not count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Peer {
    /// The transport could not tell.
    #[default]
    Unknown,
    /// Some process, by the pid that it has for itself.
    Process(Pid),
    /// The program that this session trusts to be its Mach relay, by the same pid.
    Relay(Pid),
    /// The program that this session trusts to be its render server, by the same pid.
    RenderServer(Pid),
}

impl Peer {
    /// The process, if the transport knows it.
    pub(crate) const fn pid(self) -> Option<Pid> {
        match self {
            Self::Unknown => None,
            Self::Process(pid) | Self::Relay(pid) | Self::RenderServer(pid) => Some(pid),
        }
    }
}

/// A process of which only the pid is known, or not even that.
impl From<Option<Pid>> for Peer {
    fn from(pid: Option<Pid>) -> Self {
        pid.map_or(Self::Unknown, Self::Process)
    }
}

/// One open connection: the relay's for an app or its control socket, the render server's or a tool's.
#[derive(Default)]
pub(crate) struct Connection {
    /// The process that opened the socket. The relay opens those of the apps.
    peer: Peer,
    /// Written only by [`Connections::register`].
    pid: Option<Pid>,
    /// What an app has said about itself, from its `NewConnectionPort` on.
    pub app: Option<AppConnection>,
    /// What kind of client it is, once its hello was accepted. Until then nothing else that it sends is handled. Written only by
    /// [`Connections::set_role`].
    role: Option<Hello>,
    /// Message ids of unhandled Mach routines already logged for it.
    unhandled: FxHashSet<MessageId>,
    /// Opcodes of transaction operations that are not read, already logged for it.
    unread: FxHashSet<Opcode>,
    /// The kinds of peer-triggered warning already logged for it.
    warned: FxHashSet<&'static str>,
}

/// The open connections.
pub(crate) struct Connections {
    /// In connection order, which is ID order.
    by_id: BTreeMap<ConnectionId, Connection>,
    next: ConnectionId,
    /// The next number for a show or hide request: they are counted across the session.
    next_service_request: u32,
    /// What kind of app each process is, as far as LaunchServices has said, until its last connection closes. The connection
    /// that registered the application can close before that.
    app_types: FxHashMap<Pid, AppType>,
}

impl Default for Connections {
    fn default() -> Self {
        Self {
            by_id: BTreeMap::new(),
            next: FIRST_CONNECTION,
            next_service_request: 1,
            app_types: FxHashMap::default(),
        }
    }
}

impl Connections {
    pub fn connect(&mut self, peer: Peer) -> Option<ConnectionId> {
        let id = self.next;
        self.next = ConnectionId(id.0.checked_add(1)?);
        let connection = Connection {
            peer,
            ..Connection::default()
        };
        self.by_id.insert(id, connection);
        Some(id)
    }

    /// Remove a client and return its process, if it has one.
    pub fn disconnect(&mut self, id: ConnectionId) -> Option<Pid> {
        let pid = self.by_id.remove(&id)?.pid?;
        if !self.is_connected(pid) {
            self.app_types.remove(&pid);
        }
        Some(pid)
    }

    /// Note what kind of app a process is. Returns whether that was not known, or was another kind.
    pub fn set_app_type(&mut self, pid: Pid, app_type: AppType) -> bool {
        self.app_types.insert(pid, app_type) != Some(app_type)
    }

    /// What kind of app a process is, if that is known.
    pub fn app_type(&self, pid: Pid) -> Option<AppType> {
        self.app_types.get(&pid).copied()
    }

    /// Whether a process is a regular app, which can own the menu bar. One whose type is not known counts as one, as on Big Sur.
    pub fn is_regular(&self, pid: Pid) -> bool {
        self.app_type(pid)
            .is_none_or(|app_type| app_type == AppType::Regular)
    }

    /// Whether a connection is open.
    pub fn contains(&self, id: ConnectionId) -> bool {
        self.by_id.contains_key(&id)
    }

    pub fn get_mut(&mut self, id: ConnectionId) -> Option<&mut Connection> {
        self.by_id.get_mut(&id)
    }

    /// Give a client its process. `false` if that is none, or if the client has one or does not exist.
    pub fn register(&mut self, id: ConnectionId, pid: Pid) -> bool {
        match self.by_id.get_mut(&id) {
            Some(connection) if connection.pid.is_none() && pid != Pid::default() => {
                connection.pid = Some(pid);
                true
            }
            _ => false,
        }
    }

    /// The oldest connection of a process, which gets its events.
    pub fn client_for(&self, pid: Pid) -> Option<ConnectionId> {
        self.by_id
            .iter()
            .find(|(_, connection)| connection.pid == Some(pid))
            .map(|(&id, _)| id)
    }

    /// The process that opened a connection's socket.
    pub fn peer_of(&self, id: ConnectionId) -> Peer {
        self.by_id.get(&id).map_or(Peer::Unknown, |open| open.peer)
    }

    pub fn pid_of(&self, id: ConnectionId) -> Option<Pid> {
        self.by_id.get(&id)?.pid
    }

    pub fn is_connected(&self, pid: Pid) -> bool {
        self.client_for(pid).is_some()
    }

    /// What an app has said about itself on a connection.
    pub fn app(&self, id: ConnectionId) -> Option<&AppConnection> {
        self.by_id.get(&id)?.app.as_ref()
    }

    /// What an app has said about itself on a connection, to change.
    pub fn app_mut(&mut self, id: ConnectionId) -> Option<&mut AppConnection> {
        self.by_id.get_mut(&id)?.app.as_mut()
    }

    /// Every connection of an app with its process and what the app has said, in connection order.
    pub fn apps(&self) -> impl Iterator<Item = (ConnectionId, Pid, &AppConnection)> {
        self.by_id
            .iter()
            .filter_map(|(&id, connection)| Some((id, connection.pid?, connection.app.as_ref()?)))
    }

    /// Take the list of a `SetProcessNotifyInterests` on each connection of process `pid`, oldest first. `false` if one does
    /// not take it, which leaves that one and those after it as they were.
    pub fn change_process_interests(
        &mut self,
        pid: Pid,
        operation: InterestOperation,
        kinds: &[NotificationKind],
    ) -> bool {
        self.by_id
            .values_mut()
            .filter(|connection| connection.pid == Some(pid))
            .filter_map(|connection| connection.app.as_mut())
            .all(|app| app.change_process_interests(operation, kinds))
    }

    /// The process serial number of the application a process registered.
    pub fn psn_of(&self, pid: Pid) -> Option<ProcessSerialNumber> {
        self.apps()
            .filter(|&(_, of, _)| of == pid)
            .find_map(|(_, _, app)| Some(app.application.as_ref()?.psn))
    }

    /// The connection and application registered under a process serial number.
    pub fn application(&self, psn: ProcessSerialNumber) -> Option<(ConnectionId, Pid)> {
        self.apps()
            .find(|(_, _, app)| {
                app.application
                    .as_ref()
                    .is_some_and(|registered| registered.psn == psn)
            })
            .map(|(id, pid, _)| (id, pid))
    }

    /// Whether a connection of process `pid` is to be woken for a notification of a kind: it named the kind itself, a
    /// connection of the process did so for all of them, or neither ever named any.
    pub fn wakes_for(&self, id: ConnectionId, pid: Pid, kind: NotificationKind) -> bool {
        let own = self.app(id).map(AppConnection::connection_interests);
        let of_process = self
            .apps()
            .filter(|&(_, of, _)| of == pid)
            .filter_map(|(_, _, app)| app.process_interests());
        let mut named = false;
        for interests in own.into_iter().chain(of_process) {
            if interests.contains(&kind) {
                return true;
            }
            named |= !interests.is_empty();
        }
        !named
    }

    /// Whether a connection other than `client` captures events and lets nobody else do so.
    pub fn events_are_captured_from(&self, client: ConnectionId) -> bool {
        self.apps()
            .filter(|&(id, _, _)| id != client)
            .filter_map(|(_, _, app)| app.event_capture)
            .any(|capture| capture.options.contains(EventCaptureOptions::EXCLUSIVE))
    }

    /// The id for a request to show or to hide that an app takes now.
    pub fn number_service_request(&mut self, op: ShowHideOperation) -> ServiceRequestId {
        let number = self.next_service_request;
        self.next_service_request = number.wrapping_add(1);
        ServiceRequestId::new(number, op)
    }

    /// Whether a process has hidden its app.
    pub fn is_hidden(&self, pid: Pid) -> bool {
        self.apps().any(|(_, of, app)| of == pid && app.hidden)
    }

    /// Whether a regular app other than that of process `pid` is visible, and was not asked to hide.
    pub fn another_is_visible(&self, pid: Pid) -> bool {
        self.apps().any(|(_, other, app)| {
            let hides = app
                .service_request
                .is_some_and(|asked| asked.waits && asked.op == ShowHideOperation::HIDE);
            other != pid
                && app.application.is_some()
                && self.is_regular(other)
                && !app.hidden
                && !hides
        })
    }

    /// Note what kind of client a connection is, for as long as it is open.
    pub fn set_role(&mut self, id: ConnectionId, role: Hello) {
        if let Some(connection) = self.by_id.get_mut(&id) {
            connection.role = Some(role);
        }
    }

    /// What kind of client a connection is, if its hello was accepted.
    pub fn role_of(&self, id: ConnectionId) -> Option<Hello> {
        self.by_id.get(&id)?.role
    }

    /// Whether the relay has a connection.
    pub fn has_relay(&self) -> bool {
        self.with_role(Hello::Relay).is_some()
    }

    /// The render server's connection, if it is attached.
    pub fn render_server(&self) -> Option<ConnectionId> {
        self.with_role(Hello::RenderServer)
    }

    /// The oldest connection of a kind.
    fn with_role(&self, role: Hello) -> Option<ConnectionId> {
        self.by_id
            .iter()
            .find(|(_, connection)| connection.role == Some(role))
            .map(|(&id, _)| id)
    }

    /// `true` the first time a connection calls an unhandled Mach routine.
    pub fn first_unhandled(&mut self, id: ConnectionId, msgh_id: MessageId) -> bool {
        self.by_id
            .get_mut(&id)
            .is_none_or(|connection| connection.unhandled.insert(msgh_id))
    }

    /// `true` the first time a connection sends a transaction operation with this opcode, which is not read.
    pub fn first_unread(&mut self, id: ConnectionId, opcode: Opcode) -> bool {
        self.by_id
            .get_mut(&id)
            .is_none_or(|connection| connection.unread.insert(opcode))
    }

    /// `true` the first time a connection triggers a warning of this kind, so a peer cannot fill the log by repeating it.
    pub fn first_warning(&mut self, id: ConnectionId, kind: &'static str) -> bool {
        self.by_id
            .get_mut(&id)
            .is_none_or(|connection| connection.warned.insert(kind))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_operation_that_is_not_read_is_new_once_for_each_connection() {
        let mut connections = Connections::default();
        let [a, b] = [(); 2].map(|()| connections.connect(Peer::Unknown).unwrap());
        let mut first = |id, opcode| connections.first_unread(id, Opcode(opcode));
        assert!(first(a, 0x50));
        assert!(!first(a, 0x50));
        assert!(first(a, 0x51));
        assert!(first(b, 0x50));
        assert!(!first(b, 0x50));
    }

    #[test]
    fn the_number_of_a_request_says_whether_it_is_one_to_hide() {
        let mut connections = Connections::default();
        let mut number = |op| connections.number_service_request(op).0;
        assert_eq!(number(ShowHideOperation::HIDE), 5);
        assert_eq!(number(ShowHideOperation::SHOW), 8);
        assert_eq!(number(ShowHideOperation::HIDE), 13);
        connections.next_service_request = u32::MAX;
        let mut number = |op| connections.number_service_request(op).0;
        assert_eq!(number(ShowHideOperation::HIDE), 0xffff_fffd);
        assert_eq!(number(ShowHideOperation::HIDE), 1);
    }
}
