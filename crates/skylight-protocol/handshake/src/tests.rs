use sugarplum_models::{ConnectionId, MessageId, Pid, PortHandle};
use sugarplum_skylight_protocol_base::message::Message;
use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage, Routine};

use super::*;

#[test]
fn every_routine_is_in_the_table_under_its_name() {
    let name = |routine: Option<&Routine>| routine.map(|routine| routine.name);
    assert_eq!(name(GetSessionPort::routine()), Some("GetSessionPort"));
    assert_eq!(
        name(GetCoreGraphicsServerVersion::routine()),
        Some("GetCoreGraphicsServerVersion")
    );
    assert_eq!(
        name(NewConnectionPort::routine()),
        Some("NewConnectionPort")
    );
    assert_eq!(
        name(ConnectionGetPidAndVersion::routine()),
        Some("ConnectionGetPIDAndVersion")
    );
}

#[test]
fn replies_carry_their_requests_id_plus_100() {
    let id = |reply: Vec<u8>| Message::parse(&reply).unwrap().header.id;
    assert_eq!(
        id(ReplyMessage::encode(&GetSessionPortReply {
            session: PortHandle::SESSION
        })),
        MessageId(29110)
    );
    assert_eq!(
        id(ReplyMessage::encode(&NewConnectionPortReply {
            connection: PortHandle::CONNECTION,
            id: ConnectionId(1)
        })),
        MessageId(29900)
    );
}

#[test]
fn every_field_of_a_reply_has_its_own_place() {
    fn body(reply: &impl ReplyMessage) -> Vec<u8> {
        Message::parse(&reply.encode()).unwrap().body[8..].to_vec()
    }
    assert_eq!(
        body(&GetCoreGraphicsServerVersionReply {
            session: PortHandle::SESSION,
            version: ServerVersion(0x0403_0201),
            unknown_52: 0x0807_0605,
            unknown_56: 9,
        }),
        [1, 2, 3, 4, 5, 6, 7, 8, 9, 0, 0, 0]
    );
    assert_eq!(
        body(&NewConnectionPortReply {
            connection: PortHandle::CONNECTION,
            id: ConnectionId(0x0403_0201)
        }),
        [1, 2, 3, 4]
    );
    assert_eq!(
        body(&ConnectionGetPidAndVersionReply {
            pid: Pid(0x0403_0201),
            unknown_40: 0x0807_0605,
        }),
        [0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]
    );
}

#[test]
fn whole_replies_name_the_relays_ports() {
    fn payload<const N: usize>(words: [u32; N]) -> Vec<u8> {
        words.map(u32::to_le_bytes).concat()
    }
    // `PortHandle::SESSION` and `CONNECTION`, sent with `MAKE_SEND`.
    let (complex, make_send) = (0x8000_0000, 0x14_0000);
    let (session, connection) = (0xffff_fffe, 0xffff_ffff);
    let version = GetCoreGraphicsServerVersionReply {
        session: PortHandle::SESSION,
        version: ServerVersion(2),
        unknown_52: 3,
        unknown_56: 4,
    };
    #[rustfmt::skip]
    let expected = [
        complex, 60, 0, 0, 0, 29100, 1,
        session, 0, make_send,
        0, 1, 2, 3, 4,
    ];
    assert_eq!(version.encode(), payload(expected));
    let port = NewConnectionPortReply {
        connection: PortHandle::CONNECTION,
        id: ConnectionId(2),
    };
    #[rustfmt::skip]
    let expected = [
        complex, 52, 0, 0, 0, 29900, 1,
        connection, 0, make_send,
        0, 1, 2,
    ];
    assert_eq!(port.encode(), payload(expected));
    let pid = ConnectionGetPidAndVersionReply {
        pid: Pid(2),
        unknown_40: 3,
    };
    let expected = [0, 44, 0, 0, 0, 29901, 0, 1, 0, 2, 3];
    assert_eq!(pid.encode(), payload(expected));
}
