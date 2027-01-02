//! Messages as bytes: round trips, how a stream is cut into messages, and the input that ends a connection.

use std::fmt::Debug;

use euclid::{Rect, point2, size2};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sugarplum_ipc::relay::{FromRelay, FrontAppOutcome, MAX_PAYLOAD_LEN, ToRelay};
use sugarplum_ipc::render_server::{FromRenderServer, ToRenderServer};
use sugarplum_ipc::tool::{FromTool, ToTool};
use sugarplum_ipc::{DecodeError, Hello, MAX_MESSAGE_LEN, MessageDecoder, encode};
use sugarplum_models::{
    AppType, BufferId, ContextArea, FrameNumber, LayerContextId, MemoryAccess, MessageId, Pid,
    PixelScale, PixelSize, PortHandle, PortKind, ProcessSerialNumber, ReturnCode, RowBytes, Rows,
    ScreenshotError, ScreenshotFlags, Seq, ShownContext, WindowId, WindowLayers,
};

const LARGEST: u32 = u32::MAX;

fn encoded(message: &impl Serialize) -> Vec<u8> {
    let mut bytes = Vec::new();
    encode(message, &mut bytes);
    bytes
}

fn decode<M: DeserializeOwned>(bytes: &[u8]) -> Result<Option<M>, DecodeError> {
    let mut decoder = MessageDecoder::default();
    decoder.push(bytes);
    decoder.next_message()
}

/// `body` with its length before it.
fn framed(body: &[u8]) -> Vec<u8> {
    [&(body.len() as u32).to_le_bytes(), body].concat()
}

/// Encode the messages one after the other, as a connection carries them, and read them back.
fn round_trip<M: Serialize + DeserializeOwned + PartialEq + Debug>(messages: &[M]) {
    let mut stream = Vec::new();
    for message in messages {
        encode(message, &mut stream);
    }
    let mut decoder = MessageDecoder::default();
    decoder.push(&stream);
    for message in messages {
        assert_eq!(decoder.next_message::<M>().unwrap().as_ref(), Some(message));
    }
    assert_eq!(decoder.next_message::<M>(), Ok(None));
}

const fn request(token: Option<Seq>, payload: Vec<u8>) -> FromRelay {
    FromRelay::Request {
        pid: Pid(LARGEST),
        token,
        port: PortKind::Connection,
        msgh_id: MessageId(i32::MIN),
        payload,
    }
}

const fn app_type_reported(app_type: AppType) -> FromRelay {
    FromRelay::AppTypeReported {
        psn: ProcessSerialNumber {
            high: 0,
            low: LARGEST,
        },
        app_type,
    }
}

#[test]
fn the_hellos_round_trip() {
    round_trip(&[Hello::Relay, Hello::RenderServer, Hello::Tool]);
}

#[test]
fn the_relays_messages_round_trip() {
    let bytes: Vec<u8> = (0..=255).collect();
    round_trip(&[
        request(None, Vec::new()),
        request(Some(Seq(LARGEST)), bytes.clone()),
        FromRelay::MemoryData {
            token: Seq(1),
            bytes: None,
        },
        FromRelay::MemoryData {
            token: Seq(1),
            bytes: Some(bytes),
        },
        FromRelay::FrontAppReported {
            token: Seq(2),
            outcome: FrontAppOutcome::Told(ReturnCode(-10810)),
        },
        FromRelay::FrontAppReported {
            token: Seq(2),
            outcome: FrontAppOutcome::Superseded,
        },
        FromRelay::FrontAppReported {
            token: Seq(2),
            outcome: FrontAppOutcome::Unavailable,
        },
        app_type_reported(AppType::Regular),
        app_type_reported(AppType::UiElement),
        app_type_reported(AppType::BackgroundOnly),
    ]);
    let handle = PortHandle(0x8000_0001);
    round_trip(&[
        ToRelay::Refused,
        ToRelay::Reply {
            token: Seq(9),
            payload: vec![0xff; 300],
        },
        ToRelay::MemoryCreate {
            handle,
            size: 4096,
            access: MemoryAccess::ReadOnly,
        },
        ToRelay::MemoryCreate {
            handle,
            size: 4096,
            access: MemoryAccess::ReadWrite,
        },
        ToRelay::MemoryWrite {
            handle,
            offset: LARGEST,
            bytes: vec![1, 2, 3],
        },
        ToRelay::MemoryRead {
            handle,
            offset: 4,
            len: 8,
            token: Seq(3),
        },
        ToRelay::MemoryDestroy { handle },
        ToRelay::Wake { port: handle },
        ToRelay::Signal { port: handle },
        ToRelay::FrontApp {
            psn: ProcessSerialNumber {
                high: 1,
                low: 0x2002,
            },
            token: Seq(4),
        },
        ToRelay::AppType {
            psn: ProcessSerialNumber {
                high: LARGEST,
                low: 0x2002,
            },
        },
    ]);
}

#[test]
fn the_render_servers_messages_round_trip() {
    round_trip(&[
        FromRenderServer::RequestBuffers {
            wid: WindowId(100),
            size: PixelSize::new(2560, 1600),
        },
        FromRenderServer::Flush {
            wid: WindowId(100),
            buffer: BufferId(u64::MAX),
            frame: FrameNumber(LARGEST),
            rows: Rows {
                first: 1599,
                count: LARGEST,
            },
        },
    ]);
    round_trip(&[
        ToRenderServer::Attached,
        ToRenderServer::Refused,
        ToRenderServer::WindowBuffers {
            wid: WindowId(100),
            size: PixelSize::new(2560, 1600),
            stride: RowBytes(10240),
            buffers: [BufferId(7), BufferId(u64::MAX)],
        },
        ToRenderServer::BuffersRefused {
            wid: WindowId(100),
            size: PixelSize::new(1, LARGEST),
        },
        ToRenderServer::BufferReleased {
            wid: WindowId(100),
            buffer: BufferId(7),
            frame: FrameNumber(3),
            taken: false,
        },
        ToRenderServer::BuffersDropped {
            wid: WindowId(100),
            buffers: [BufferId(7), BufferId(LARGEST.into())],
        },
        ToRenderServer::WindowGone { wid: WindowId(100) },
        ToRenderServer::WindowLayers(WindowLayers {
            wid: WindowId(100),
            size: PixelSize::new(464, 642),
            scale: PixelScale::new(2.0),
            contexts: vec![
                ShownContext {
                    context: LayerContextId(LARGEST),
                    area: ContextArea::Window,
                },
                ShownContext {
                    context: LayerContextId(1),
                    area: ContextArea::Surface(Rect::new(
                        point2(i32::MIN, -1),
                        size2(-300, i32::MAX),
                    )),
                },
            ],
        }),
    ]);
}

#[test]
fn a_tools_messages_round_trip() {
    round_trip(&[
        FromTool::Screenshot {
            name: "a-window-with-a-long-name.png".into(),
            flags: ScreenshotFlags::CURSOR | ScreenshotFlags::from_bits_retain(1 << 31),
        },
        FromTool::WindowList {
            name: "ünï.json".into(),
        },
    ]);
    round_trip(&[
        ToTool::Screenshot(Ok(PixelSize::new(2560, 1600))),
        ToTool::Screenshot(Err(ScreenshotError::Inactive)),
        ToTool::WindowList(Ok(12)),
        ToTool::WindowList(Err(ScreenshotError::Name)),
    ]);
}

#[test]
fn a_message_is_its_length_and_its_bytes_after_what_was_there() {
    let mut out = vec![7];
    let message = FromRenderServer::RequestBuffers {
        wid: WindowId(300),
        size: PixelSize::new(2, 129),
    };
    encode(&message, &mut out);
    assert_eq!(out, [7, 6, 0, 0, 0, 0, 0xac, 2, 2, 0x81, 1]);
}

/// The harness's impostors of the two programs have these bytes too (`harness/tests/sugarplum-vm-render-stop.sh`).
#[test]
fn what_the_impostors_send_and_are_answered_has_these_bytes() {
    let render_hello = encoded(&Hello::RenderServer);
    assert_eq!(render_hello, [1, 0, 0, 0, 1]);
    let render_attached = encoded(&ToRenderServer::Attached);
    assert_eq!(render_attached, [1, 0, 0, 0, 0]);
    let render_refused = encoded(&ToRenderServer::Refused);
    assert_eq!(render_refused, [1, 0, 0, 0, 1]);

    let relay_hello = encoded(&Hello::Relay);
    assert_eq!(relay_hello, [1, 0, 0, 0, 0]);
    // A request for a session port (29010) in the name of process 1: a bare Mach message of 24 bytes.
    let mut message = [0; 24];
    message[4] = 24;
    message[20..].copy_from_slice(&29010_u32.to_le_bytes());
    let relay_request = encoded(&FromRelay::Request {
        pid: Pid(1),
        token: Some(Seq(1)),
        port: PortKind::Session,
        msgh_id: MessageId(29010),
        payload: message.to_vec(),
    });
    assert_eq!(
        relay_request,
        [
            33, 0, 0, 0, 0, 1, 1, 1, 1, 164, 197, 3, 24, 0, 0, 0, 0, 24, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 82, 113, 0, 0
        ]
    );
    let relay_refused = encoded(&ToRelay::Refused);
    assert_eq!(relay_refused, [1, 0, 0, 0, 0]);
}

#[test]
fn a_frame_and_its_answer_have_these_bytes() {
    let frame = FromRenderServer::Flush {
        wid: WindowId(300),
        buffer: BufferId(5),
        frame: FrameNumber(LARGEST),
        rows: Rows {
            first: 2,
            count: 129,
        },
    };
    let body = [1, 0xac, 2, 5, 0xff, 0xff, 0xff, 0xff, 0x0f, 2, 0x81, 1];
    assert_eq!(encoded(&frame), framed(&body));

    let released = ToRenderServer::BufferReleased {
        wid: WindowId(300),
        buffer: BufferId(5),
        frame: FrameNumber(3),
        taken: true,
    };
    let body = [4, 0xac, 2, 5, 3, 1];
    assert_eq!(encoded(&released), framed(&body));
}

#[test]
fn messages_may_be_split_anywhere() {
    let messages = [
        request(Some(Seq(5)), b"hello".to_vec()),
        FromRelay::MemoryData {
            token: Seq(6),
            bytes: None,
        },
        request(None, vec![9; 1000]),
    ];
    let stream = messages.each_ref().map(encoded).concat();
    for size in [1, 3, 7, stream.len()] {
        let mut decoder = MessageDecoder::default();
        let mut received = Vec::new();
        for chunk in stream.chunks(size) {
            decoder.push(chunk);
            while let Some(message) = decoder.next_message::<FromRelay>().unwrap() {
                received.push(message);
            }
        }
        assert_eq!(received, messages, "{size} bytes at a time");
    }
}

#[test]
fn the_longest_payload_fits_and_a_length_over_the_limit_is_refused_before_its_bytes_come() {
    let longest = request(Some(Seq(LARGEST)), vec![1; MAX_PAYLOAD_LEN]);
    assert_eq!(decode(&encoded(&longest)), Ok(Some(longest)));

    let length = |length: usize| decode::<FromRelay>(&(length as u32).to_le_bytes());
    assert_eq!(length(MAX_MESSAGE_LEN), Ok(None));
    for over in [MAX_MESSAGE_LEN + 1, LARGEST as usize] {
        assert_eq!(length(over), Err(DecodeError::TooLong(over)));
    }
}

#[test]
fn bytes_that_are_no_message_are_refused() {
    let refused = |body: &[u8]| {
        assert!(
            matches!(
                decode::<FromRelay>(&framed(body)),
                Err(DecodeError::Invalid(_))
            ),
            "{body:?}"
        );
    };
    // Every way to cut a message short, down to one of no bytes.
    let whole = encoded(&request(Some(Seq(5)), b"hello".to_vec()));
    let body = &whole[4..];
    for end in 0..body.len() {
        refused(&body[..end]);
    }
    // A variant that does not exist, and a port kind that does not.
    refused(&[200]);
    refused(&[0, 1, 0, 9, 0, 0]);
    // A payload whose length says more than there is, and a name that is not text.
    refused(&[0, 1, 0, 1, 0, 200, 1, 1]);
    assert!(matches!(
        decode::<FromTool>(&framed(&[0, 1, 0xff])),
        Err(DecodeError::Invalid(_))
    ));

    let longer = framed(&[body, &[0, 0]].concat());
    assert_eq!(decode::<FromRelay>(&longer), Err(DecodeError::Trailing(2)));
}
