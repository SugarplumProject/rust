//! The event stream `GetPortStreamOutofline` returns: what WindowServer queues for a client between two wakeups.
//!
//! Decoded from the 238 stream replies of `goal27-mig-paired-3` (467 records, all of which parse exactly;
//! `harness/macos-probe/event-stream.py` prints the same decoding). A stream is a sequence of records, all
//! little-endian except where noted:
//!
//! ```text
//! record = u32 kind, u32 len, then `len` bytes
//! kind 0 = an event:        a u32 format word (3 in every sample, stored big-endian), then fields to the end
//! kind 1 = a notification:  a u32 notification type, a u32 sequence number, a u32 0, then its payload
//! field  = u32 key (id = key & 0xfff, type = key >> 12 & 0xf, count = key >> 16), then `count` values
//!          type 0: 8-byte integers   type 1: bytes   type 4: 4-byte integers   type 0xc: 4-byte big-endian IEEE floats
//! ```
//!
//! Type 1 is only in the scroll events of `scroll-wheel-1`, which a mouse wheel made; every event of the other recording was
//! posted by a program or made by the server. The other types never occur, so a record that has one cannot be decoded (its
//! width is unknown) and the stream is refused. A record's fields keep their order: [`EventRecord`] is an ordered list, and
//! `encode(decode(bytes)) == bytes` holds for every stream that decodes (the unit tests check it over the recorded
//! streams and over arbitrary bytes).
//!
//! [`FieldId`] says what each field means.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/event_stream/generated.rs"));
}
#[cfg(any(test, feature = "test-support"))]
pub mod shapes;

use sugarplum_models::{DesktopSize, EventType, WindowId};
use sugarplum_skylight_protocol_session::{NotifyKind, ProcessNotificationMask};

/// The record kinds of a stream.
const KIND_EVENT: u32 = 0;
const KIND_NOTIFICATION: u32 = 1;

/// The most values one field can hold (the count is 16 bits).
pub const MAX_FIELD_VALUES: usize = 0xffff;

/// The largest field id (the id is 12 bits).
pub const MAX_FIELD_ID: FieldId = FieldId(0xfff);

/// The format word every recorded event starts with.
pub const EVENT_FORMAT: u32 = 3;

/// The id of an event's field.
///
/// The constants are all the fields of the definition ([`Event.toml`]) and come from it. What our server writes into them is in
/// the `event_queue` module of `sugarplum-windowserver-base`.
///
/// [`Event.toml`]: https://github.com/SugarplumProject/skylight-protocol/blob/main/definitions/formats/Event.toml
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, derive_more::Display)]
#[repr(transparent)]
pub struct FieldId(pub u16);

/// Why an app became active or inactive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct ActivationReason(pub u32);

impl ActivationReason {
    /// What a deactivation ([`EventType::PROCESS_DEACTIVATED`]) has in the reason's place, when another app took over.
    pub const NONE: Self = Self(0);
    /// The app activated itself: `data1` of one of the two samples of [`KitEvent::Activated`], TextEdit's first, and
    /// the reason in the [`EventType::PROCESS_ACTIVATED`] event of an app's own `SetFrontProcess`.
    pub const SELF_ACTIVATED: Self = Self(8);
    /// A click activated the app: the reason in the [`EventType::PROCESS_ACTIVATED`] event, and `data1` of the other of those
    /// samples.
    pub const CLICK: Self = Self(9);
}

/// What a process notification ([`EventType::PROCESS_NOTIFICATION`]) is about (`CPSNotificationCode`). There are more; the names
/// of these are ours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct ProcessNotification(pub u32);

impl ProcessNotification {
    /// The receiver lost the keys to another connection for good.
    pub const KEY_FOCUS_DISPLACED: Self = Self(0x1000);
    /// The receiver lost the keys to another connection, until that releases them.
    pub const KEY_FOCUS_TAKEN: Self = Self(0x4000);
    /// The receiver has the keys back.
    pub const KEY_FOCUS_RETURNED: Self = Self(0x8000);
    /// The receiver gained (1) or lost (0) the typing focus.
    pub const TYPING_FOCUS_CHANGED: Self = Self(0xf105);

    /// The bit of the connection's notification word
    /// ([`SetNotifications`](sugarplum_skylight_protocol_session::SetNotifications)) without which it is not sent, read from
    /// the server's binary: the same number, and for the kinds from `0xf100` up the bits from `0x10000` on.
    #[must_use]
    pub const fn interest(self) -> ProcessNotificationMask {
        let bit = match self.0.checked_sub(0xf100) {
            Some(kind) => 0x1_0000_u32.checked_shl(kind),
            None => Some(self.0),
        };
        match bit {
            Some(bit) => ProcessNotificationMask::from_bits_retain(bit),
            None => ProcessNotificationMask::empty(),
        }
    }
}

/// What an AppKit-defined event ([`EventType::KIT_DEFINED`]) says: its subtype and its data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KitEvent {
    /// Subtype 1, `NSApplicationActivatedEventType`: the app became active. Two samples, with the reasons 8 and 9.
    Activated {
        /// Why, in `data1`.
        reason: ActivationReason,
    },
    /// Subtype 4, `NSWindowMovedEventType`: WindowServer moved the window. Sent for status items in
    /// `goal27-mig-status-items`.
    WindowMoved {
        /// The window's size, whose width and height are in `data1` and `data2` as the bits of an `f32`.
        size: DesktopSize,
    },
}

impl KitEvent {
    /// The subtype ([`FieldId::SUBTYPE`]).
    #[must_use]
    pub const fn subtype(self) -> u32 {
        match self {
            Self::Activated { .. } => 1,
            Self::WindowMoved { .. } => 4,
        }
    }

    /// The 15 integers of [`FieldId::KIT_DATA`]. Those the event does not use are 0, as in the samples.
    #[must_use]
    pub const fn data(self) -> [u32; 15] {
        let mut data = [0; 15];
        match self {
            Self::Activated { reason } => data[0] = reason.0,
            Self::WindowMoved { size } => {
                data[0] = (size.width as f32).to_bits();
                data[1] = (size.height as f32).to_bits();
            }
        }
        data
    }
}

/// The values of one field, by its wire type.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    /// Type 0: 8-byte integers.
    Wide(Vec<u64>),
    /// Type 1: bytes, which are the value of a single thing.
    Bytes(Vec<u8>),
    /// Type 4: 4-byte integers.
    Int(Vec<u32>),
    /// Type 0xc: 4-byte floats, big-endian on the wire.
    Float(Vec<f32>),
}

impl FieldValue {
    const fn wire_type(&self) -> u32 {
        match self {
            Self::Wide(_) => 0,
            Self::Bytes(_) => 1,
            Self::Int(_) => 4,
            Self::Float(_) => 0xc,
        }
    }

    /// How many values there are, or bytes.
    #[must_use]
    pub const fn len(&self) -> usize {
        match self {
            Self::Wide(values) => values.len(),
            Self::Bytes(bytes) => bytes.len(),
            Self::Int(values) => values.len(),
            Self::Float(values) => values.len(),
        }
    }

    /// Whether there are no values.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// One field of an event: an id and its values.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// The id, at most [`MAX_FIELD_ID`].
    pub id: FieldId,
    /// The values.
    pub value: FieldValue,
}

/// An event record: the format word and the fields in the order they have on the wire.
#[derive(Clone, Debug, PartialEq)]
pub struct EventRecord {
    /// The format word, [`EVENT_FORMAT`] in every sample.
    pub format: u32,
    /// The fields in wire order.
    pub fields: Vec<Field>,
}

impl Default for EventRecord {
    fn default() -> Self {
        Self::new()
    }
}

impl EventRecord {
    /// An event with no fields.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            format: EVENT_FORMAT,
            fields: Vec::new(),
        }
    }

    /// Append a field.
    pub fn push(&mut self, id: FieldId, value: FieldValue) -> &mut Self {
        self.fields.push(Field { id, value });
        self
    }

    /// Append a one-integer field.
    pub fn int(&mut self, id: FieldId, value: u32) -> &mut Self {
        self.push(id, FieldValue::Int(vec![value]))
    }

    /// Append a one-value 8-byte field.
    pub fn wide(&mut self, id: FieldId, value: u64) -> &mut Self {
        self.push(id, FieldValue::Wide(vec![value]))
    }

    /// Append a field of 4-byte integers.
    pub fn ints(&mut self, id: FieldId, values: &[u32]) -> &mut Self {
        self.push(id, FieldValue::Int(values.to_vec()))
    }

    /// Append a field of floats.
    pub fn floats(&mut self, id: FieldId, values: &[f32]) -> &mut Self {
        self.push(id, FieldValue::Float(values.to_vec()))
    }

    /// The first field with this id.
    #[must_use]
    pub fn get(&self, id: FieldId) -> Option<&FieldValue> {
        self.fields
            .iter()
            .find(|field| field.id == id)
            .map(|field| &field.value)
    }

    /// The first value of the first 4-byte integer field with this id.
    #[must_use]
    pub fn get_int(&self, id: FieldId) -> Option<u32> {
        match self.get(id)? {
            FieldValue::Int(values) => values.first().copied(),
            _ => None,
        }
    }

    /// The first value of the first 8-byte field with this id.
    #[must_use]
    pub fn get_wide(&self, id: FieldId) -> Option<u64> {
        match self.get(id)? {
            FieldValue::Wide(values) => values.first().copied(),
            _ => None,
        }
    }

    /// The event type (field 55).
    #[must_use]
    pub fn event_type(&self) -> Option<EventType> {
        self.get_int(FieldId::TYPE).map(EventType)
    }
}

/// A notification record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationRecord {
    /// Its type.
    pub kind: NotifyKind,
    /// Its number, counted across the session: a notification has the same one for every connection.
    pub sequence: u32,
    /// What is after the number and a word that is 0 in every sample, by type: empty for 1507 and 1508.
    pub payload: Vec<u8>,
}

impl NotificationRecord {
    /// The menu bar has room for the status item `wid` now (`shown`), or no more.
    #[must_use]
    pub fn status_item(wid: WindowId, shown: bool, sequence: u32) -> Self {
        Self {
            kind: if shown {
                NotifyKind::STATUS_ITEM_SHOWN
            } else {
                NotifyKind::STATUS_ITEM_HIDDEN
            },
            sequence,
            payload: wid.0.to_le_bytes().to_vec(),
        }
    }

    /// `at` is where the record starts in the stream, which errors name.
    fn decode(body: &[u8], at: usize) -> Result<Self, StreamError> {
        let word = |index: usize| u32_at(body, 4 * index).ok_or(StreamError::ShortRecord { at });
        let (kind, sequence, zero) = (word(0)?, word(1)?, word(2)?);
        if zero != 0 {
            return Err(StreamError::NotificationWord { at, word: zero });
        }
        Ok(Self {
            kind: NotifyKind(kind),
            sequence,
            payload: body[12..].to_vec(),
        })
    }

    /// The bytes after the record's header.
    fn encode(&self) -> Vec<u8> {
        let mut body: Vec<u8> = [self.kind.0, self.sequence, 0]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        body.extend(&self.payload);
        body
    }
}

/// One record of a stream.
#[derive(Clone, Debug, PartialEq)]
pub enum StreamRecord {
    /// An input or system event.
    Event(EventRecord),
    /// A connection notification.
    Notification(NotificationRecord),
}

/// Why a stream does not decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StreamError {
    /// Fewer than 8 bytes where a record header should be.
    #[error("a record header is cut off at offset {at}")]
    ShortHeader {
        /// Where the record starts.
        at: usize,
    },
    /// A record's length runs past the end of the stream.
    #[error("the record at offset {at} claims {len} bytes and the stream ends first")]
    RecordPastEnd {
        /// Where the record starts.
        at: usize,
        /// The length it states.
        len: u32,
    },
    /// A record kind other than event and notification.
    #[error("unknown record kind {kind} at offset {at}")]
    UnknownKind {
        /// Where the record starts.
        at: usize,
        /// The kind.
        kind: u32,
    },
    /// An event shorter than its format word, or a notification shorter than its three words.
    #[error("the record at offset {at} is too short for its kind")]
    ShortRecord {
        /// Where the record starts.
        at: usize,
    },
    /// A notification whose third word, 0 in every sample, is something else.
    #[error("the notification at offset {at} has {word} after its sequence number")]
    NotificationWord {
        /// Where the record starts.
        at: usize,
        /// The word.
        word: u32,
    },
    /// A field key with fewer than 4 bytes left.
    #[error("a field key is cut off at offset {at}")]
    ShortKey {
        /// Where the key starts.
        at: usize,
    },
    /// A field of a type whose value width is not known.
    #[error("field {id} has the unknown type {wire_type}")]
    UnknownFieldType {
        /// The field id.
        id: FieldId,
        /// The type bits.
        wire_type: u32,
    },
    /// A field whose values run past the end of its record.
    #[error("field {id} wants {count} values past the end of its record")]
    FieldPastEnd {
        /// The field id.
        id: FieldId,
        /// The count it states.
        count: u32,
    },
}

/// Why a record cannot be encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EncodeError {
    /// A field id that does not fit in 12 bits.
    #[error("field id {0} is over {MAX_FIELD_ID}")]
    FieldId(FieldId),
    /// A field with more values than the 16-bit count holds.
    #[error("a field holds {0} values, at most {MAX_FIELD_VALUES} fit")]
    TooManyValues(usize),
    /// A record longer than a 32-bit length.
    #[error("a record is longer than 4 GiB")]
    TooLong,
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// `at` is where the record starts in the stream, which errors name.
fn decode_event(body: &[u8], at: usize) -> Result<EventRecord, StreamError> {
    let format = body
        .get(..4)
        .and_then(|word| <[u8; 4]>::try_from(word).ok())
        .map(u32::from_be_bytes)
        .ok_or(StreamError::ShortRecord { at })?;
    let mut fields = Vec::new();
    let mut cursor = 4;
    while cursor < body.len() {
        let key = u32_at(body, cursor).ok_or(StreamError::ShortKey {
            at: at + 8 + cursor,
        })?;
        cursor += 4;
        let id = FieldId((key & 0xfff) as u16);
        let wire_type = (key >> 12) & 0xf;
        let count = key >> 16;
        let width = match wire_type {
            0 => 8,
            1 => 1,
            4 | 0xc => 4,
            _ => return Err(StreamError::UnknownFieldType { id, wire_type }),
        };
        let size = (count as usize) * width;
        let values = cursor
            .checked_add(size)
            .and_then(|end| body.get(cursor..end))
            .ok_or(StreamError::FieldPastEnd { id, count })?;
        cursor += size;
        let value = match wire_type {
            0 => FieldValue::Wide(
                values
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .map(|chunk| u64::from_le_bytes(*chunk))
                    .collect(),
            ),
            1 => FieldValue::Bytes(values.to_vec()),
            4 => FieldValue::Int(
                values
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|chunk| u32::from_le_bytes(*chunk))
                    .collect(),
            ),
            _ => FieldValue::Float(
                values
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|chunk| f32::from_bits(u32::from_be_bytes(*chunk)))
                    .collect(),
            ),
        };
        fields.push(Field { id, value });
    }
    Ok(EventRecord { format, fields })
}

impl StreamRecord {
    /// Decode a whole stream.
    ///
    /// # Errors
    ///
    /// Returns the first thing wrong with the bytes; nothing is returned of a stream that has a malformed record.
    pub fn decode_stream(bytes: &[u8]) -> Result<Vec<Self>, StreamError> {
        let mut records = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            let (kind, len) = match (u32_at(bytes, at), u32_at(bytes, at + 4)) {
                (Some(kind), Some(len)) => (kind, len),
                _ => return Err(StreamError::ShortHeader { at }),
            };
            let start = at + 8;
            let body = usize::try_from(len)
                .ok()
                .and_then(|len| start.checked_add(len))
                .and_then(|end| bytes.get(start..end))
                .ok_or(StreamError::RecordPastEnd { at, len })?;
            records.push(match kind {
                KIND_EVENT => Self::Event(decode_event(body, at)?),
                KIND_NOTIFICATION => Self::Notification(NotificationRecord::decode(body, at)?),
                kind => return Err(StreamError::UnknownKind { at, kind }),
            });
            at = start + body.len();
        }
        Ok(records)
    }

    /// The record's bytes, header included.
    ///
    /// # Errors
    ///
    /// Returns an error for a field id or count that does not fit its bits, or a record over 4 GiB.
    pub fn encode(&self) -> Result<Vec<u8>, EncodeError> {
        let mut body = Vec::new();
        let kind = match self {
            Self::Event(event) => {
                body.extend(event.format.to_be_bytes());
                for field in &event.fields {
                    if field.id > MAX_FIELD_ID {
                        return Err(EncodeError::FieldId(field.id));
                    }
                    let count = field.value.len();
                    if count > MAX_FIELD_VALUES {
                        return Err(EncodeError::TooManyValues(count));
                    }
                    let key = u32::from(field.id.0)
                        | (field.value.wire_type() << 12)
                        | ((count as u32) << 16);
                    body.extend(key.to_le_bytes());
                    match &field.value {
                        FieldValue::Wide(values) => {
                            body.extend(values.iter().flat_map(|value| value.to_le_bytes()));
                        }
                        FieldValue::Bytes(bytes) => body.extend(bytes),
                        FieldValue::Int(values) => {
                            body.extend(values.iter().flat_map(|value| value.to_le_bytes()));
                        }
                        FieldValue::Float(values) => {
                            body.extend(
                                values
                                    .iter()
                                    .flat_map(|value| value.to_bits().to_be_bytes()),
                            );
                        }
                    }
                }
                KIND_EVENT
            }
            Self::Notification(notification) => {
                body = notification.encode();
                KIND_NOTIFICATION
            }
        };
        let len = u32::try_from(body.len()).map_err(|_| EncodeError::TooLong)?;
        let mut bytes = Vec::with_capacity(8 + body.len());
        bytes.extend(kind.to_le_bytes());
        bytes.extend(len.to_le_bytes());
        bytes.extend(body);
        Ok(bytes)
    }

    /// The event, if this record is one.
    #[must_use]
    pub const fn as_event(&self) -> Option<&EventRecord> {
        match self {
            Self::Event(event) => Some(event),
            Self::Notification(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The streams of the recording `goal27-mig-paired-3` (WindowServer's replies to `GetPortStreamOutofline`, the
    /// out-of-line region): one reply per line as hex, written by `harness/macos-probe/event-stream.py --fixture`.
    const RECORDED: &str = include_str!("recorded/event-streams-paired-3.txt");

    /// Some streams with scroll events of the recording `scroll-wheel-1`, in which the wheel of the VM's emulated mouse was
    /// turned over TextEdit. Written in the same way, with `--streams`.
    const RECORDED_SCROLLS: &str = include_str!("recorded/event-streams-scroll-wheel-1.txt");

    fn recorded() -> Vec<Vec<u8>> {
        streams(RECORDED)
    }

    /// The streams of a file, one per line as hex.
    fn streams(text: &str) -> Vec<Vec<u8>> {
        text.lines()
            .filter(|line| !line.starts_with('#') && !line.is_empty())
            .map(|line| {
                (0..line.len())
                    .step_by(2)
                    .map(|at| u8::from_str_radix(&line[at..at + 2], 16).unwrap())
                    .collect()
            })
            .collect()
    }

    #[test]
    fn a_process_notification_is_asked_for_with_its_bit() {
        type Kind = ProcessNotification;
        type Mask = ProcessNotificationMask;
        for (kind, bit) in [
            (Kind::KEY_FOCUS_DISPLACED, Mask::KEY_FOCUS_DISPLACED),
            (Kind::KEY_FOCUS_TAKEN, Mask::KEY_FOCUS_TAKEN),
            (Kind::KEY_FOCUS_RETURNED, Mask::KEY_FOCUS_RETURNED),
            (Kind::TYPING_FOCUS_CHANGED, Mask::TYPING_FOCUS_CHANGED),
        ] {
            assert_eq!(kind.interest(), bit);
        }
        // A kind past the last bit cannot be asked for.
        assert_eq!(ProcessNotification(0xf110).interest(), Mask::empty());
    }

    #[test]
    fn every_recorded_stream_decodes_and_encodes_back_to_the_same_bytes() {
        let streams = recorded();
        assert_eq!(streams.len(), 238);
        let mut events = 0;
        let mut notifications = 0;
        for stream in &streams {
            let records = shapes::decode_stream(stream);
            let again: Vec<u8> = records
                .iter()
                .flat_map(|record| record.encode().unwrap())
                .collect();
            assert_eq!(&again, stream);
            for record in &records {
                match record {
                    StreamRecord::Event(event) => {
                        events += 1;
                        assert_eq!(event.format, EVENT_FORMAT);
                        assert!(event.event_type().is_some());
                    }
                    StreamRecord::Notification(_) => notifications += 1,
                }
            }
        }
        assert_eq!((events, notifications), (292, 175));
    }

    #[test]
    fn a_recorded_mouse_down_reads_back_as_its_fields() {
        let down = recorded()
            .iter()
            .flat_map(|stream| StreamRecord::decode_stream(stream).unwrap())
            .filter_map(|record| record.as_event().cloned())
            .find(|event| event.event_type() == Some(EventType::LEFT_MOUSE_DOWN))
            .unwrap();
        assert_eq!(
            down.get(FieldId::LOCATION),
            Some(&FieldValue::Float(vec![956.0, 68.0]))
        );
        assert_eq!(down.get_int(FieldId::MOUSE_PRESSURE), Some(255));
        assert_eq!(down.get_int(FieldId::DISPLAY_HEIGHT), Some(800));
    }

    #[test]
    fn recorded_scrolls_decode_and_encode_back_to_the_same_bytes() {
        let streams = streams(RECORDED_SCROLLS);
        let mut scrolls = Vec::new();
        for stream in &streams {
            let records = shapes::decode_stream(stream);
            let again: Vec<u8> = records
                .iter()
                .flat_map(|record| record.encode().unwrap())
                .collect();
            assert_eq!(&again, stream);
            let events = records.iter().filter_map(StreamRecord::as_event);
            scrolls.extend(
                events
                    .filter(|event| event.event_type() == Some(EventType::SCROLL_WHEEL))
                    .cloned(),
            );
        }
        let signed = |event: &EventRecord, id| event.get_int(id).unwrap().cast_signed();
        let amounts = |lines, fixed, points| -> Vec<[i32; 3]> {
            let read = |event: &EventRecord| [lines, fixed, points].map(|id| signed(event, id));
            scrolls.iter().map(read).collect()
        };
        // Slow notches down and up, two of fast runs down and up, a notch right and left, and one down behind Calculator.
        assert_eq!(
            amounts(
                FieldId::SCROLL_LINES_VERTICAL,
                FieldId::SCROLL_FIXED_LINES_VERTICAL,
                FieldId::SCROLL_POINTS_VERTICAL
            ),
            [
                [1, 6554, 1],
                [-1, -6554, -1],
                [3, 238_763, 37],
                [-8, -586_832, -90],
                [0, 0, 0],
                [0, 0, 0],
                [1, 6554, 1],
            ]
        );
        assert_eq!(
            amounts(
                FieldId::SCROLL_LINES_HORIZONTAL,
                FieldId::SCROLL_FIXED_LINES_HORIZONTAL,
                FieldId::SCROLL_POINTS_HORIZONTAL
            )[4..6],
            [[1, 6554, 1], [-1, -6554, -1]]
        );
        for scroll in &scrolls {
            let Some(FieldValue::Bytes(device_event)) = scroll.get(FieldId::HID_EVENT) else {
                panic!("no bytes in {scroll:?}")
            };
            assert_eq!(device_event.len(), 236);
            // It starts with the time of the event.
            let time = scroll.get_wide(FieldId::TIMESTAMP).unwrap();
            assert_eq!(device_event[..8], time.to_le_bytes());
            assert_eq!(scroll.get_int(FieldId::SCROLL_CONTINUOUS), Some(0));
            assert_eq!(scroll.get_int(FieldId::SCROLL_INVERTED), Some(1));
        }
    }

    #[test]
    fn built_records_encode_the_documented_layout() {
        let mut event = EventRecord::new();
        event
            .int(FieldId::TYPE, 1)
            .floats(FieldId::LOCATION, &[956.0, 68.0])
            .wide(FieldId::TIMESTAMP, 0x0102_0304_0506)
            .ints(FieldId::KIT_DATA, &[7, 8])
            .push(FieldId::HID_EVENT, FieldValue::Bytes(vec![1, 2, 3, 4, 5]));
        let bytes = StreamRecord::Event(event.clone()).encode().unwrap();
        let mut expected = vec![0, 0, 0, 0];
        expected.extend(((4 + 8 + 12 + 12 + 12 + 9) as u32).to_le_bytes());
        expected.extend([0, 0, 0, 3]);
        expected.extend((55u32 | (1 << 16) | (4 << 12)).to_le_bytes());
        expected.extend(1u32.to_le_bytes());
        expected.extend((56u32 | (2 << 16) | (0xc << 12)).to_le_bytes());
        expected.extend([0x44, 0x6f, 0, 0, 0x42, 0x88, 0, 0]);
        expected.extend((58u32 | (1 << 16)).to_le_bytes());
        expected.extend(0x0102_0304_0506_u64.to_le_bytes());
        expected.extend((84u32 | (2 << 16) | (4 << 12)).to_le_bytes());
        expected.extend(7u32.to_le_bytes());
        expected.extend(8u32.to_le_bytes());
        // Bytes have no padding.
        expected.extend((109u32 | (5 << 16) | (1 << 12)).to_le_bytes());
        expected.extend([1, 2, 3, 4, 5]);
        assert_eq!(bytes, expected);
        assert_eq!(
            StreamRecord::decode_stream(&bytes).unwrap(),
            vec![StreamRecord::Event(event)]
        );
    }

    #[test]
    fn a_kit_event_is_its_subtype_and_fifteen_words() {
        let activated = KitEvent::Activated {
            reason: ActivationReason::SELF_ACTIVATED,
        };
        assert_eq!(activated.subtype(), 1);
        assert_eq!(
            activated.data(),
            [8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        let moved = KitEvent::WindowMoved {
            size: DesktopSize::new(38, 24),
        };
        assert_eq!(moved.subtype(), 4);
        // 38.0 and 24.0.
        assert_eq!(
            moved.data(),
            [
                0x4218_0000,
                0x41c0_0000,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0
            ]
        );
    }

    #[test]
    fn a_notification_keeps_its_type_number_and_payload() {
        for (kind, payload) in [(1508, vec![]), (912, vec![0x44, 0, 0, 0])] {
            let record = StreamRecord::Notification(NotificationRecord {
                kind: NotifyKind(kind),
                sequence: 0x86,
                payload,
            });
            let bytes = record.encode().unwrap();
            let length = (bytes.len() - 8) as u32;
            assert_eq!(
                bytes[..20],
                [1, length, kind, 0x86, 0].map(u32::to_le_bytes).concat()
            );
            assert_eq!(StreamRecord::decode_stream(&bytes).unwrap(), vec![record]);
        }
    }

    #[test]
    fn an_empty_stream_has_no_records() {
        assert_eq!(StreamRecord::decode_stream(&[]).unwrap(), vec![]);
    }

    #[test]
    fn malformed_streams_are_refused_with_the_place_and_reason() {
        let decode = StreamRecord::decode_stream;
        // A header cut short, at the start and after a whole record.
        assert_eq!(decode(&[0, 0, 0]), Err(StreamError::ShortHeader { at: 0 }));
        let whole = StreamRecord::Notification(NotificationRecord {
            kind: NotifyKind(1),
            sequence: 0,
            payload: vec![],
        })
        .encode()
        .unwrap();
        let mut two = whole.clone();
        two.extend([0, 0, 0, 0, 1, 0]);
        assert_eq!(decode(&two), Err(StreamError::ShortHeader { at: 20 }));
        // A length past the end, also the largest one.
        assert_eq!(
            decode(&[1, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0]),
            Err(StreamError::RecordPastEnd { at: 0, len: 9 })
        );
        assert_eq!(
            decode(&[1, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]),
            Err(StreamError::RecordPastEnd {
                at: 0,
                len: u32::MAX
            })
        );
        // Kinds that are neither event nor notification.
        assert_eq!(
            decode(&[2, 0, 0, 0, 0, 0, 0, 0]),
            Err(StreamError::UnknownKind { at: 0, kind: 2 })
        );
        // Too short for the kind: an event with no format word, a notification with only a type and part of a number.
        assert_eq!(
            decode(&[0, 0, 0, 0, 2, 0, 0, 0, 0, 0]),
            Err(StreamError::ShortRecord { at: 0 })
        );
        assert_eq!(
            decode(&[1, 0, 0, 0, 7, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7]),
            Err(StreamError::ShortRecord { at: 0 })
        );
        let mut odd = whole;
        odd[16] = 1;
        assert_eq!(
            decode(&odd),
            Err(StreamError::NotificationWord { at: 0, word: 1 })
        );
        // A field key with fewer than four bytes left.
        assert_eq!(
            decode(&[0, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 3, 55, 0]),
            Err(StreamError::ShortKey { at: 12 })
        );
        // A count past the end of the record: three 4-byte values with room for one.
        let mut body = vec![0, 0, 0, 3];
        body.extend((55u32 | (3 << 16) | (4 << 12)).to_le_bytes());
        body.extend(1u32.to_le_bytes());
        let mut stream = vec![0, 0, 0, 0];
        stream.extend((body.len() as u32).to_le_bytes());
        stream.extend(&body);
        assert_eq!(
            decode(&stream),
            Err(StreamError::FieldPastEnd {
                id: FieldId(55),
                count: 3
            })
        );
        // The largest count and the widest type cannot overflow the arithmetic.
        let mut body = vec![0, 0, 0, 3];
        body.extend((0xfffu32 | (0xffff << 16)).to_le_bytes());
        let mut stream = vec![0, 0, 0, 0];
        stream.extend((body.len() as u32).to_le_bytes());
        stream.extend(&body);
        assert_eq!(
            decode(&stream),
            Err(StreamError::FieldPastEnd {
                id: MAX_FIELD_ID,
                count: 0xffff
            })
        );
        // Nobody knows the width of the other types.
        for wire_type in (0..16).filter(|wire_type| ![0, 1, 4, 0xc].contains(wire_type)) {
            let mut body = vec![0, 0, 0, 3];
            body.extend((7u32 | (wire_type << 12) | (1 << 16)).to_le_bytes());
            body.extend(0u64.to_le_bytes());
            let mut stream = vec![0, 0, 0, 0];
            stream.extend((body.len() as u32).to_le_bytes());
            stream.extend(&body);
            assert_eq!(
                decode(&stream),
                Err(StreamError::UnknownFieldType {
                    id: FieldId(7),
                    wire_type
                })
            );
        }
    }

    #[test]
    fn unknown_field_ids_and_empty_fields_round_trip() {
        let mut event = EventRecord::new();
        event
            .int(MAX_FIELD_ID, 1)
            .ints(FieldId(200), &[])
            .push(FieldId(201), FieldValue::Wide(vec![]))
            .push(FieldId(202), FieldValue::Float(vec![]))
            .push(FieldId(204), FieldValue::Bytes(vec![]))
            .wide(FieldId(203), u64::MAX);
        let record = StreamRecord::Event(event);
        let bytes = record.encode().unwrap();
        assert_eq!(StreamRecord::decode_stream(&bytes).unwrap(), vec![record]);
    }

    #[test]
    fn float_bits_survive_even_when_they_are_not_numbers() {
        // A NaN with a payload, a negative zero and an infinity: bytes in, the same bytes out.
        let mut body = vec![0, 0, 0, 3];
        body.extend((56u32 | (0xc << 12) | (3 << 16)).to_le_bytes());
        body.extend([0x7f, 0xc0, 0x12, 0x34, 0x80, 0, 0, 0, 0xff, 0x80, 0, 0]);
        let mut stream = vec![0, 0, 0, 0];
        stream.extend((body.len() as u32).to_le_bytes());
        stream.extend(&body);
        let records = StreamRecord::decode_stream(&stream).unwrap();
        assert_eq!(records[0].encode().unwrap(), stream);
    }

    #[test]
    fn records_that_cannot_be_encoded_say_why() {
        let mut event = EventRecord::new();
        event.int(FieldId(0x1000), 1);
        assert_eq!(
            StreamRecord::Event(event).encode(),
            Err(EncodeError::FieldId(FieldId(0x1000)))
        );
        let mut event = EventRecord::new();
        event.push(FieldId(1), FieldValue::Int(vec![0; MAX_FIELD_VALUES + 1]));
        assert_eq!(
            StreamRecord::Event(event).encode(),
            Err(EncodeError::TooManyValues(MAX_FIELD_VALUES + 1))
        );
    }

    /// Any prefix, suffix or single-byte change of a recorded stream either decodes to records that encode back to
    /// the bytes that were read, or is refused: it never panics and never loses a byte.
    #[test]
    fn hostile_bytes_never_panic_and_decoded_prefixes_round_trip() {
        fn check(sample: &[u8]) {
            for cut in 0..sample.len() {
                let bytes = &sample[..cut];
                if let Ok(records) = StreamRecord::decode_stream(bytes) {
                    let again: Vec<u8> = records.iter().flat_map(|r| r.encode().unwrap()).collect();
                    assert_eq!(again, bytes);
                }
            }
            for at in (0..sample.len()).step_by(7) {
                for flip in [0x01u8, 0x80, 0xff] {
                    let mut bytes = sample.to_vec();
                    bytes[at] ^= flip;
                    if let Ok(records) = StreamRecord::decode_stream(&bytes) {
                        let again: Vec<u8> = records
                            .iter()
                            .flat_map(|record| record.encode().unwrap())
                            .collect();
                        assert_eq!(again, bytes);
                    }
                }
            }
        }

        let longest = |streams: Vec<Vec<u8>>| streams.into_iter().max_by_key(Vec::len).unwrap();
        for sample in [longest(recorded()), longest(streams(RECORDED_SCROLLS))] {
            check(&sample);
        }
    }
}
