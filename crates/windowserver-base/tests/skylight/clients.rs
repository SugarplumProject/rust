//! Who may send what on the socket: what kind of client a connection is, and that it sends the messages of that kind only.

use sugarplum_ipc::Hello;
use sugarplum_ipc::relay::{FromRelay, FrontAppOutcome, ToRelay};
use sugarplum_ipc::render_server::{FromRenderServer, ToRenderServer};
use sugarplum_ipc::tool::FromTool;
use sugarplum_models::{
    AppType, ConnectionId, FrontOptions, Pid, PixelSize, PortKind, ProcessSerialNumber, ReturnCode,
    Seq, WindowId,
};
use sugarplum_skylight_protocol::handshake::{GetSessionPort, NewConnectionPort};
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::session::SetFrontProcess;
use sugarplum_windowserver_base::{FromClient, Outgoing, Peer, ToClient, WindowServer};

use crate::client::new_connection;
use crate::support::{
    SharedMemory, application, client_with_window, connect, psn, relay_socket, render_server, send,
    server,
};

/// What a client is sent when it says hello on a new connection, and the connection.
fn greet(
    server: &mut WindowServer<SharedMemory>,
    peer: Peer,
    hello: Hello,
) -> (ConnectionId, Outgoing) {
    let socket = server.connect(peer).unwrap();
    let fx = server.handle(socket, hello);
    (socket, fx)
}

/// Check that the server did nothing with a message but to have its sender's connection closed.
fn assert_refused(fx: &Outgoing, sender: ConnectionId) {
    assert!(fx.deliveries.is_empty(), "{:?}", fx.deliveries);
    assert!(fx.screenshots.is_empty() && fx.window_lists.is_empty() && !fx.redraw);
    assert_eq!(fx.close, Some(sender));
}

/// A session in which each message of the relay would change something: the app with the pid 1000 has come to the front, which
/// the relay has not reported yet, and the one that was there before is behind it.
struct Session {
    server: WindowServer<SharedMemory>,
    relay: ConnectionId,
    token: Seq,
}

impl Session {
    const FRONT: ProcessSerialNumber = psn(0x1000);

    fn new() -> Self {
        let mut server = server();
        let relay = relay_socket(&mut server);
        let ask = GetSessionPort.encode();
        let _ = send(&mut server, relay, 60, 1, PortKind::Session, &ask);
        let front = connect(&mut server, 1000, "com.apple.calculator");
        application(&mut server, front, 1000, Self::FRONT.low);
        let (other, _) = client_with_window(&mut server, 1001);
        application(&mut server, other, 1001, 0x1001);
        let request = SetFrontProcess {
            process: ProcessSerialNumber::CURRENT_PROCESS,
            options: FrontOptions::empty(),
            window: WindowId::NONE,
        };
        let request = request.encode();
        let port = PortKind::Connection;
        let _ = send(&mut server, other, 1001, 1, port, &request);
        let fx = send(&mut server, front, 1000, 1, port, &request);
        let mut sent = fx.deliveries.iter();
        let token = sent.find_map(|sent| match sent.message {
            ToClient::Relay(ToRelay::FrontApp { token, .. }) => Some(token),
            _ => None,
        });
        let token = token.expect("the relay is asked to report the front app");
        Self {
            server,
            relay,
            token,
        }
    }

    /// Each message of the relay, with what makes it count.
    fn messages(&self) -> [FromRelay; 4] {
        [
            FromRelay::Request {
                pid: Pid(1002),
                token: Some(Seq(1)),
                port: PortKind::Session,
                msgh_id: NewConnectionPort::ID,
                payload: new_connection("com.apple.textedit").encode(),
            },
            FromRelay::MemoryData {
                token: Seq(1),
                bytes: Some(vec![0xff; 64]),
            },
            FromRelay::FrontAppReported {
                token: self.token,
                outcome: FrontAppOutcome::Told(ReturnCode::SUCCESS),
            },
            FromRelay::AppTypeReported {
                psn: Self::FRONT,
                app_type: AppType::BackgroundOnly,
            },
        ]
    }

    /// Check that no message of the relay has done anything.
    fn assert_unchanged(&self) {
        assert!(!self.server.is_connected(Pid(1002)));
        assert!(self.server.awaits_front_report());
        assert_eq!(self.server.active_pid(), Some(Pid(1000)));
    }
}

#[test]
fn only_the_relay_sends_mach_requests_and_the_answers_of_the_relay() {
    let mut session = Session::new();
    let messages = session.messages();
    // The process of the relay too, if it does not run the relay, and the session's own render server.
    for peer in [
        Peer::Unknown,
        Peer::Process(Pid(800)),
        Peer::Process(Pid(1000)),
        Peer::RenderServer(Pid(900)),
    ] {
        for message in &messages {
            // One that says that it is the relay, one that says nothing first, and one that says that it is a tool.
            let (claiming, fx) = greet(&mut session.server, peer, Hello::Relay);
            let [refusal] = &fx.deliveries[..] else {
                panic!("one answer expected: {:?}", fx.deliveries)
            };
            assert_eq!(refusal.to, claiming);
            assert_eq!(refusal.message, ToClient::Relay(ToRelay::Refused));
            assert_eq!(fx.close, Some(claiming));
            let silent = session.server.connect(peer).unwrap();
            let (tool, fx) = greet(&mut session.server, peer, Hello::Tool);
            assert_eq!(fx.close, None);
            for sender in [claiming, silent, tool] {
                assert_refused(&session.server.handle(sender, message.clone()), sender);
                assert_eq!(session.server.pid_of(sender), None);
                session.assert_unchanged();
            }
        }
    }

    // The relay may send each of them.
    let [request, memory_data, front_app, app_type] = messages;
    let relay = session.relay;
    let server = &mut session.server;
    let socket = relay_socket(server);
    let fx = server.handle(socket, request);
    assert!(matches!(
        fx.deliveries[0].message,
        ToClient::Relay(ToRelay::Reply { token: Seq(1), .. })
    ));
    assert_eq!(server.pid_of(socket), Some(Pid(1002)));
    assert_eq!(server.handle(socket, memory_data).close, None);
    let _ = server.handle(relay, front_app);
    assert!(!server.awaits_front_report());
    let _ = server.handle(relay, app_type);
    assert_eq!(server.active_pid(), Some(Pid(1001)));
}

#[test]
fn a_client_sends_the_messages_of_its_own_kind_only_and_says_hello_once() {
    let mut server = server();
    let (app, wid) = client_with_window(&mut server, 1000);
    let presenting = render_server(&mut server);
    let (tool, _) = greet(&mut server, Peer::Unknown, Hello::Tool);
    let messages: [(Option<ConnectionId>, FromClient); 6] = [
        (None, Hello::Relay.into()),
        (None, Hello::RenderServer.into()),
        (None, Hello::Tool.into()),
        (
            Some(app),
            FromRelay::MemoryData {
                token: Seq(1),
                bytes: None,
            }
            .into(),
        ),
        (
            Some(presenting),
            FromRenderServer::RequestBuffers {
                wid,
                size: PixelSize::new(1, 1),
            }
            .into(),
        ),
        (
            Some(tool),
            FromTool::WindowList {
                name: "w.json".into(),
            }
            .into(),
        ),
    ];
    for (of, message) in messages {
        for sender in [app, presenting, tool] {
            let fx = server.handle(sender, message.clone());
            if of == Some(sender) {
                assert_eq!(fx.close, None, "{message:?}");
            } else {
                assert_refused(&fx, sender);
            }
        }
    }
    assert!(server.is_render_server(presenting));
}

#[test]
fn any_process_may_be_a_tool_and_the_relay_is_no_render_server() {
    let mut server = server();
    for peer in [
        Peer::Unknown,
        Peer::Process(Pid(1)),
        Peer::Relay(Pid(800)),
        Peer::RenderServer(Pid(900)),
    ] {
        let (_, fx) = greet(&mut server, peer, Hello::Tool);
        assert!(fx.deliveries.is_empty() && fx.close.is_none());
    }
    let (relay, fx) = greet(&mut server, Peer::Relay(Pid(800)), Hello::RenderServer);
    assert_eq!(
        fx.deliveries[0].message,
        ToClient::RenderServer(ToRenderServer::Refused)
    );
    assert_eq!(fx.close, Some(relay));
}
