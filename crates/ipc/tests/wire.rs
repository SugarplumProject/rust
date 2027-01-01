//! Messages as bytes: round trips, how a stream is cut into messages, and the input that ends a connection.

use std::fmt::Debug;

use euclid::{Rect, point2, size2};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sugarplum_ipc::mach::{FrontAppOutcome, MAX_PAYLOAD_LEN};
use sugarplum_ipc::{
    ClientMessage, DecodeError, MAX_MESSAGE_LEN, MessageDecoder, ServerMessage, encode,
};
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

const fn request(token: Option<Seq>, payload: Vec<u8>) -> ClientMessage {
    ClientMessage::MachRequest {
        pid: Pid(LARGEST),
        token,
        port: PortKind::Connection,
        msgh_id: MessageId(i32::MIN),
        payload,
    }
}

const fn app_type_reported(app_type: AppType) -> ClientMessage {
    ClientMessage::MachAppTypeReported {
        psn: ProcessSerialNumber {
            high: 0,
            low: LARGEST,
        },
        app_type,
    }
}

#[test]
fn client_messages_round_trip() {
    let bytes: Vec<u8> = (0..=255).collect();
    round_trip(&[
        ClientMessage::PresentLayerContexts,
        ClientMessage::RequestBuffers {
            wid: WindowId(100),
            size: PixelSize::new(2560, 1600),
        },
        ClientMessage::Flush {
            wid: WindowId(100),
            buffer: BufferId(u64::MAX),
            frame: FrameNumber(LARGEST),
            rows: Rows {
                first: 1599,
                count: LARGEST,
            },
        },
        request(None, Vec::new()),
        request(Some(Seq(LARGEST)), bytes.clone()),
        ClientMessage::MachMemoryData {
            token: Seq(1),
            bytes: None,
        },
        ClientMessage::MachMemoryData {
            token: Seq(1),
            bytes: Some(bytes),
        },
        ClientMessage::MachFrontAppReported {
            token: Seq(2),
            outcome: FrontAppOutcome::Told(ReturnCode(-10810)),
        },
        ClientMessage::MachFrontAppReported {
            token: Seq(2),
            outcome: FrontAppOutcome::Superseded,
        },
        ClientMessage::MachFrontAppReported {
            token: Seq(2),
            outcome: FrontAppOutcome::Unavailable,
        },
        app_type_reported(AppType::Regular),
        app_type_reported(AppType::UiElement),
        app_type_reported(AppType::BackgroundOnly),
        ClientMessage::Screenshot {
            name: "a-window-with-a-long-name.png".into(),
            flags: ScreenshotFlags::CURSOR | ScreenshotFlags::from_bits_retain(1 << 31),
        },
        ClientMessage::WindowList {
            name: "ünï.json".into(),
        },
    ]);
}

#[test]
fn server_messages_round_trip() {
    let handle = PortHandle(0x8000_0001);
    round_trip(&[
        ServerMessage::PresenterAttached,
        ServerMessage::PresenterRefused,
        ServerMessage::MachReply {
            token: Seq(9),
            payload: vec![0xff; 300],
        },
        ServerMessage::MachMemoryCreate {
            handle,
            size: 4096,
            access: MemoryAccess::ReadOnly,
        },
        ServerMessage::MachMemoryCreate {
            handle,
            size: 4096,
            access: MemoryAccess::ReadWrite,
        },
        ServerMessage::MachMemoryWrite {
            handle,
            offset: LARGEST,
            bytes: vec![1, 2, 3],
        },
        ServerMessage::MachMemoryRead {
            handle,
            offset: 4,
            len: 8,
            token: Seq(3),
        },
        ServerMessage::MachMemoryDestroy { handle },
        ServerMessage::MachWake { port: handle },
        ServerMessage::MachSignal { port: handle },
        ServerMessage::MachFrontApp {
            psn: ProcessSerialNumber {
                high: 1,
                low: 0x2002,
            },
            token: Seq(4),
        },
        ServerMessage::MachAppType {
            psn: ProcessSerialNumber {
                high: LARGEST,
                low: 0x2002,
            },
        },
        ServerMessage::WindowBuffers {
            wid: WindowId(100),
            size: PixelSize::new(2560, 1600),
            stride: RowBytes(10240),
            buffers: [BufferId(7), BufferId(u64::MAX)],
        },
        ServerMessage::BuffersRefused {
            wid: WindowId(100),
            size: PixelSize::new(1, LARGEST),
        },
        ServerMessage::BufferReleased {
            wid: WindowId(100),
            buffer: BufferId(7),
            frame: FrameNumber(3),
            taken: false,
        },
        ServerMessage::BuffersDropped {
            wid: WindowId(100),
            buffers: [BufferId(7), BufferId(LARGEST.into())],
        },
        ServerMessage::WindowGone { wid: WindowId(100) },
        ServerMessage::Screenshot(Ok(PixelSize::new(2560, 1600))),
        ServerMessage::Screenshot(Err(ScreenshotError::Inactive)),
        ServerMessage::WindowList(Ok(12)),
        ServerMessage::WindowList(Err(ScreenshotError::Name)),
        ServerMessage::WindowLayers(WindowLayers {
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
fn a_message_is_its_length_and_its_bytes_after_what_was_there() {
    let mut out = vec![7];
    let message = ClientMessage::RequestBuffers {
        wid: WindowId(300),
        size: PixelSize::new(2, 129),
    };
    encode(&message, &mut out);
    assert_eq!(out, [7, 6, 0, 0, 0, 1, 0xac, 2, 2, 0x81, 1]);
}

/// The harness's impostor of the render server has these bytes too (`harness/tests/sugarplum-vm-render-restart.sh`).
#[test]
fn a_render_servers_hello_and_its_answers_have_these_bytes() {
    let hello = encoded(&ClientMessage::PresentLayerContexts);
    assert_eq!(hello, [1, 0, 0, 0, 0]);
    let attached = encoded(&ServerMessage::PresenterAttached);
    assert_eq!(attached, [1, 0, 0, 0, 0]);
    let refused = encoded(&ServerMessage::PresenterRefused);
    assert_eq!(refused, [1, 0, 0, 0, 1]);
}

#[test]
fn a_frame_and_its_answer_have_these_bytes() {
    let frame = ClientMessage::Flush {
        wid: WindowId(300),
        buffer: BufferId(5),
        frame: FrameNumber(LARGEST),
        rows: Rows {
            first: 2,
            count: 129,
        },
    };
    let body = [2, 0xac, 2, 5, 0xff, 0xff, 0xff, 0xff, 0x0f, 2, 0x81, 1];
    assert_eq!(encoded(&frame), framed(&body));

    let released = ServerMessage::BufferReleased {
        wid: WindowId(300),
        buffer: BufferId(5),
        frame: FrameNumber(3),
        taken: true,
    };
    let body = [13, 0xac, 2, 5, 3, 1];
    assert_eq!(encoded(&released), framed(&body));
}

#[test]
fn messages_may_be_split_anywhere() {
    let messages = [
        request(Some(Seq(5)), b"hello".to_vec()),
        ClientMessage::PresentLayerContexts,
        request(None, vec![9; 1000]),
    ];
    let stream = messages.each_ref().map(encoded).concat();
    for size in [1, 3, 7, stream.len()] {
        let mut decoder = MessageDecoder::default();
        let mut received = Vec::new();
        for chunk in stream.chunks(size) {
            decoder.push(chunk);
            while let Some(message) = decoder.next_message::<ClientMessage>().unwrap() {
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

    let length = |length: usize| decode::<ClientMessage>(&(length as u32).to_le_bytes());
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
                decode::<ClientMessage>(&framed(body)),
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
    refused(&[3, 1, 0, 9, 0, 0]);
    // A payload whose length says more than there is, and a name that is not text.
    refused(&[3, 1, 0, 1, 0, 200, 1, 1]);
    refused(&[7, 1, 0xff]);

    let longer = framed(&[body, &[0, 0]].concat());
    assert_eq!(
        decode::<ClientMessage>(&longer),
        Err(DecodeError::Trailing(2))
    );
}
