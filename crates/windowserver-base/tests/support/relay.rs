//! A connection of the Mach relay, for the tests that send what an app asks for.

use sugarplum_ipc::Hello;
use sugarplum_models::{ConnectionId, Pid};
use sugarplum_windowserver_base::{Backings, Peer, WindowServer};

/// A new connection of the session's relay, which has said hello.
pub(crate) fn relay_socket<B: Backings>(server: &mut WindowServer<B>) -> ConnectionId {
    let socket = server.connect(Peer::Relay(Pid(800))).unwrap();
    let fx = server.handle(socket, Hello::Relay);
    assert!(fx.deliveries.is_empty() && fx.close.is_none());
    socket
}
