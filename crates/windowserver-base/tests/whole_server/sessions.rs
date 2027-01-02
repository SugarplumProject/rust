//! Which process a connection is of.

use sugarplum_models::{Pid, PortKind};

use crate::client::new_connection;
use crate::support::{Client, connect, open, register, send_on, server};

#[test]
fn a_connection_is_of_one_process_for_good() {
    let mut server = server();
    let Client { id, pid } = open(&mut server, 10);
    assert_eq!(server.pid_of(id), None);
    assert!(!server.is_connected(pid));
    assert!(!register(
        &mut server,
        Client {
            id,
            pid: Pid::default()
        }
    ));
    assert!(register(&mut server, Client { id, pid }));
    for again in [pid, Pid(11)] {
        assert!(!register(&mut server, Client { id, pid: again }));
    }
    assert_eq!(server.pid_of(id), Some(pid));

    // The process is connected for as long as it has a connection.
    let second = connect(&mut server, 10);
    let _ = server.disconnect(id);
    // A connection that closed takes nothing more.
    let request = new_connection("com.apple.calculator");
    let outcome = send_on(&mut server, Client { id, pid }, PortKind::Session, &request);
    assert!(outcome.reply.is_none());
    assert_eq!(server.pid_of(id), None);
    assert!(server.is_connected(pid));
    let _ = server.disconnect(second.id);
    assert!(!server.is_connected(pid));
}
