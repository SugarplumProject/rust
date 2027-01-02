//! What an app of Apple's SkyLight sends the server and reads from it, for the tests of the whole server and of its requests.

use sugarplum_ipc::relay::{FromRelay, ToRelay};
use sugarplum_models::{ConnectionId, Pid, PortHandle, PortKind, Seq};
use sugarplum_skylight_protocol::connection::GetPortStreamOutofline;
use sugarplum_skylight_protocol::connection::event_stream::{StreamRecord, shapes};
use sugarplum_skylight_protocol::handshake::NewConnectionPort;
use sugarplum_skylight_protocol::message::Message;
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_windowserver_base::{Backings, Outgoing, ToClient, WindowServer};

pub(crate) fn send<B: Backings>(
    server: &mut WindowServer<B>,
    client: ConnectionId,
    pid: u32,
    token: u32,
    port: PortKind,
    payload: &[u8],
) -> Outgoing {
    let message = FromRelay::Request {
        pid: Pid(pid),
        token: (token != 0).then_some(Seq(token)),
        port,
        msgh_id: Message::parse(payload).unwrap().header.id,
        payload: payload.to_vec(),
    };
    server.handle(client, message)
}

/// The Mach reply in the effects.
pub(crate) fn reply(fx: &Outgoing) -> Vec<u8> {
    let replies: Vec<_> = fx
        .deliveries
        .iter()
        .filter(|delivery| matches!(delivery.message, ToClient::Relay(ToRelay::Reply { .. })))
        .collect();
    let [delivery] = replies[..] else {
        panic!("expected one reply in {:?}", fx.deliveries)
    };
    let ToClient::Relay(ToRelay::Reply { payload, .. }) = &delivery.message else {
        unreachable!("only replies were kept")
    };
    payload.clone()
}

/// The status of a reply. A failure is always the 36-byte status reply, with the code after the NDR record. A successful
/// reply that returns values has no status word (a complex reply such as `CreateWindow`'s goes from the NDR record straight to
/// its first value), so it counts as 0 here.
pub(crate) fn retcode(reply: &[u8]) -> i32 {
    let message = Message::parse(reply).unwrap();
    if message.header.complex() {
        return 0;
    }
    i32::from_le_bytes(reply[32..36].try_into().unwrap())
}

pub(crate) fn word(reply: &[u8], at: usize) -> u32 {
    let body = Message::parse(reply).unwrap().body;
    u32::from_le_bytes(body[at..at + 4].try_into().unwrap())
}

/// The first request of an app on its connection, which says whose it is.
pub(crate) fn new_connection(bundle: &str) -> NewConnectionPort {
    NewConnectionPort {
        event_port: PortHandle(3),
        bundle: bundle.into(),
        unknown_56: 0,
        unknown_60: 0,
        unknown_64: 1,
    }
}

pub(crate) fn ask<B: Backings>(
    server: &mut WindowServer<B>,
    client: ConnectionId,
    pid: u32,
    token: u32,
    request: &[u8],
) -> Vec<u8> {
    reply(&send(
        server,
        client,
        pid,
        token,
        PortKind::Connection,
        request,
    ))
}

/// The connections that a request's effects wake.
pub(crate) fn woken(fx: &Outgoing) -> Vec<ConnectionId> {
    let wakes = |message: &ToClient| matches!(message, ToClient::Relay(ToRelay::Wake { .. }));
    let wakes = fx.deliveries.iter().filter(|sent| wakes(&sent.message));
    wakes.map(|sent| sent.to).collect()
}

/// The records that a connection finds in its event stream.
pub(crate) fn fetch<B: Backings>(
    server: &mut WindowServer<B>,
    client: ConnectionId,
    pid: u32,
) -> Vec<StreamRecord> {
    let answer = ask(server, client, pid, 5, &GetPortStreamOutofline.encode());
    let message = Message::parse(&answer).unwrap();
    shapes::decode_stream(message.region(0).unwrap_or(&[]))
}
