//! The events of Apple's SkyLight clients: what the server queues for a connection, and how it wakes the client.
//!
//! A client of Apple's SkyLight does not get input as messages. WindowServer queues records (events and connection
//! notifications) for each connection and sends a bare wakeup message to the event port the client named in
//! `NewConnectionPort`; the client then fetches the queue with `GetPortStreamOutofline` (see
//! [`sugarplum_skylight_protocol::connection::event_stream`] for the record format). This module is that queue and
//! the translation of what the session's state machine reports ([`Event`](crate::Event)) into records.
//!
//! The queue holds what happened, with the values that can change as they were then. The records are only made when the client
//! fetches. What a key types is worked out when it is queued, with the session's keyboard layout
//! ([`sugarplum_keyboard::KeyTranslation`]).
//!
//! A record is queued where its event is handled ([`WindowServer::tell_clients`]), and one [`ServerMessage::MachWake`] is added
//! when the connection has none pending.
//!
//! Every record is built from what the server knows and from constants that the recordings of Big Sur's own
//! WindowServer show (`goal27-mig-paired-3`, read with `harness/macos-probe/event-stream.py`). Each constant says
//! below which. A field that was seen only in events posted by the probe's `CGEventPost` (the poster's pid, uid and
//! gid, and its audit token) is left out or zero, as it is in the events WindowServer made itself.

use std::collections::VecDeque;

use euclid::Length;
use sugarplum_ipc::ServerMessage;
use sugarplum_keyboard::{Key, KeyCharacters};
use sugarplum_models::{
    ConnectionId, Desktop, DesktopPoint, DesktopRect, EventFlags, EventNumber, EventType, HostTime,
    InputSnapshot, KEYBOARD_TYPE, MouseButton, Pid, ProcessSerialNumber, ShowHideOperation,
    VirtualKeycode, WindowId, WindowPoint,
};
use sugarplum_skylight_protocol::connection::event_stream::{
    ActivationReason, EventRecord, FieldId, FieldValue, KitEvent, NotificationRecord,
    ProcessNotification, StreamRecord,
};

use crate::limits::{MAX_QUEUED_EVENT_BYTES, MAX_QUEUED_EVENTS};
use crate::{
    AppConnection, Backings, Delivery, InputAction, InputEvent, Outgoing, Scroll, WindowKey,
    WindowServer,
};

/// Field 53, 3 in all 289 events of `goal27-mig-paired-3`.
const CONSTANT_3: u32 = 3;
/// Field 63 of entered and exited events, 5 in all 34 samples (0 on mouse events).
const TRACKING_63: u32 = 5;
/// Pressure of a held button, field 2: 255 on every press and drag in 56 samples, 0 on releases and moves.
const PRESSURE_HELD: u32 = 255;
/// Flags (field 59) of the activation shapes: 64 in all 13 samples of kit subtype 1 and types 19 and 20.
const ACTIVATION_FLAGS: EventFlags = EventFlags::from_bits_retain(64);
/// Field 65 of a process event, 64 in all 18 samples of types 19 and 20.
const PROCESS_65: u32 = 64;
/// Field 75 of an event of type 21, 3 in all 24 samples of `goal27-mig-status-items` and in every request to hide or to show.
const NOTIFICATION_75: u32 = 3;
/// Field 70 of a request to hide, and of one to show.
const HIDE_70: u32 = 100;
const SHOW_70: u32 = 101;

/// What waits for a connection, which becomes one record of its stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Queued {
    Event(QueuedEvent),
    Notification(NotificationRecord),
}

impl Queued {
    /// The record for the connection `to` of process `pid`, in whose queue this is.
    fn to_record(&self, to: ConnectionId, pid: Pid) -> StreamRecord {
        match self {
            Self::Event(event) => StreamRecord::Event(event.to_record(to, pid)),
            Self::Notification(notification) => StreamRecord::Notification(notification.clone()),
        }
    }

    /// How many bytes of a client's this holds.
    const fn payload_len(&self) -> usize {
        match self {
            Self::Event(_) => 0,
            Self::Notification(notification) => notification.rest.len(),
        }
    }

    /// What takes the place of this and the record right after it, if they can be one.
    fn merged(&self, later: &Self) -> Option<Self> {
        match (self, later) {
            (Self::Event(event), Self::Event(newer)) => event.merged(newer).map(Self::Event),
            _ => None,
        }
    }

    /// Whether this is a scroll that neither begins nor ends a gesture.
    const fn is_only_an_amount(&self) -> bool {
        matches!(
            self,
            Self::Event(QueuedEvent {
                kind: EventKind::Scroll { scroll, .. },
                ..
            }) if scroll.is_only_an_amount()
        )
    }
}

/// The records waiting for one connection, and whether it has been woken for them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct EventQueue {
    records: VecDeque<Queued>,
    /// The bytes of the notifications' payloads.
    payload_bytes: usize,
    /// A wakeup was sent and the client has not fetched since.
    pub(crate) wake_pending: bool,
    /// How many records were dropped to make room, in all.
    dropped: u64,
}

impl EventQueue {
    /// An empty queue, with no wakeup pending.
    pub(crate) const fn new() -> Self {
        Self {
            records: VecDeque::new(),
            payload_bytes: 0,
            wake_pending: false,
            dropped: 0,
        }
    }

    /// Whether nothing is queued.
    pub(crate) fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Queue a record. Returns whether this drops one that is worth a warning (the first, then every thousandth).
    ///
    /// A queue with too many records first merges the oldest two consecutive moves or scrolls for the same window. If there are
    /// none it loses its oldest scroll, since an app can do without a part of the way, but not without a release or the start
    /// of a gesture. Then it loses its oldest record. A queue with too many bytes of payload loses the oldest notifications
    /// that have one, but keeps the one that is new, whatever its size.
    pub(crate) fn push(&mut self, record: Queued) -> bool {
        let payload = record.payload_len();
        self.payload_bytes += payload;
        self.records.push_back(record);
        let mut warn = false;
        // A record without a payload takes no room from the others, also after one that is over the limit by itself.
        while payload > 0 && self.payload_bytes > MAX_QUEUED_EVENT_BYTES {
            let older = self.records.len() - 1;
            let mut older = self.records.iter().take(older);
            let Some(oldest) = older.position(|record| record.payload_len() > 0) else {
                break;
            };
            warn |= self.drop_at(oldest);
        }
        if self.records.len() > MAX_QUEUED_EVENTS && !self.coalesce() {
            let scroll = self.records.iter().position(Queued::is_only_an_amount);
            warn |= self.drop_at(scroll.unwrap_or(0));
        }
        warn
    }

    /// Queue every record of `later` after these. Returns what [`Self::push`] does, for all of them.
    pub(crate) fn append(&mut self, later: Self) -> bool {
        let mut warn = false;
        for record in later.records {
            warn |= self.push(record);
        }
        warn
    }

    /// Make one record of the oldest two consecutive ones that can be, in the place of the newer. Returns whether there were
    /// any.
    fn coalesce(&mut self) -> bool {
        let found = (1..self.records.len()).find_map(|next| {
            let merged = self.records[next - 1].merged(&self.records[next])?;
            Some((next, merged))
        });
        let Some((next, merged)) = found else {
            return false;
        };
        // Only events merge, which have no payload.
        self.records[next] = merged;
        self.records.remove(next - 1);
        true
    }

    /// Lose a record to make room. Returns whether that is worth a warning.
    fn drop_at(&mut self, at: usize) -> bool {
        if let Some(old) = self.records.remove(at) {
            self.payload_bytes -= old.payload_len();
        }
        self.dropped += 1;
        self.dropped == 1 || self.dropped.is_multiple_of(1000)
    }

    /// Take the records of the connection `to` of process `pid`, whose queue this is, oldest first, until the next would take
    /// the stream over `max` bytes (one is always taken). Returns the stream and how many records it holds. One that cannot be
    /// encoded is lost.
    pub(crate) fn take(&mut self, max: usize, to: ConnectionId, pid: Pid) -> (Vec<u8>, usize) {
        let mut stream = Vec::new();
        let mut taken = 0;
        while let Some(front) = self.records.front() {
            match front.to_record(to, pid).encode() {
                Ok(bytes) => {
                    if taken > 0 && stream.len() + bytes.len() > max {
                        break;
                    }
                    stream.extend(bytes);
                    taken += 1;
                }
                Err(error) => {
                    tracing::warn!(%error, cid = to.0, "an event record could not be encoded");
                }
            }
            self.payload_bytes -= front.payload_len();
            self.records.pop_front();
        }
        (stream, taken)
    }
}

/// An event for a connection as it was when it was queued, so that a client that fetches late is told of nothing newer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QueuedEvent {
    at: Snapshot,
    kind: EventKind,
}

/// What every event says of the server's state, which can change before the client fetches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Snapshot {
    timestamp: HostTime,
    /// The receiver's.
    psn: ProcessSerialNumber,
    display_height: Length<u32, Desktop>,
}

/// What happened, with the data that only such an event has.
#[derive(Clone, Debug, PartialEq, Eq)]
enum EventKind {
    /// A button went down or up, or the pointer moved.
    Mouse {
        place: Place,
        action: MouseAction,
        event_number: EventNumber,
    },
    /// The pointer entered or left the shape of the app's background events.
    Crossing { place: Place, entered: bool },
    /// Something scrolled.
    Scroll { place: Place, scroll: Scroll },
    /// A key that is no modifier went down or up. What it types was worked out when it was queued: that changes the dead-key
    /// state, and the layout can be another one by the time of the fetch.
    Key {
        key: KeyPress,
        down: bool,
        characters: KeyCharacters,
    },
    /// A modifier key went down or up.
    FlagsChanged { key: KeyPress, flags: EventFlags },
    /// The app became active: the AppKit-defined event of subtype 1 that the first activation of TextEdit received in
    /// `goal27-mig-paired-3` (flags 64, no window, the receiver's own connection as owner), which AppKit has as
    /// `NSApplicationActivated`. Big Sur's other recorded shape for the same moment is the [`EventType::PROCESS_ACTIVATED`]
    /// process event, laid out like that of [`Self::Deactivated`], which this server does not send.
    Activated,
    /// The app is not active any more: a process event (types 19 and 20, which share their layout) with flags 64, the
    /// receiver's own connection as owner, and fields 64 to 75 of which only the process serial number (67) and the reason
    /// (69) are not constant.
    Deactivated,
    /// The server put a status item in another place: the AppKit-defined event of subtype 4, with the window's new origin as
    /// location and its size as data. The layout is that of the samples of windows 66 and 69 in
    /// `goal27-mig-status-items`.
    WindowMoved { window: WindowId, rect: DesktopRect },
    /// A key focus event of type 21, about the process `subject` that has now what the event is about. The shape is that of
    /// the recorded ones of `goal27-mig-status-items`, which have no flags. [`ProcessNotification::KEY_FOCUS_DISPLACED`] is in
    /// no recording: that it has the same shape is inferred, as they are all made in one place.
    KeyFocus {
        change: ProcessNotification,
        value: bool,
        subject: (ProcessSerialNumber, Pid),
    },
    /// The app is asked to hide or to show itself: an event of type 21 about the app `subject` itself, as Big Sur's
    /// `sendServiceRequestToProcess` makes it. It has no flags.
    ShowOrHide {
        operation: ShowHideOperation,
        subject: (ProcessSerialNumber, Pid),
    },
}

/// Where an event is and the window it is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Place {
    position: DesktopPoint,
    /// `position` in the window, zero without one.
    in_window: WindowPoint,
    window: WindowId,
    /// The connection that has the window (field 52). An event that is for no window can name one too.
    owner: ConnectionId,
    /// Field 106.
    window_height: Length<u32, Desktop>,
    /// Field 59.
    flags: EventFlags,
}

/// What the pointer did, from which the event's type, pressure and whether a button is held follow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MouseAction {
    Button {
        button: MouseButton,
        down: bool,
        clicks: u32,
    },
    /// A move with `button` held, the lowest if there are several.
    Dragged {
        button: MouseButton,
        clicks: u32,
    },
    Moved,
}

impl MouseAction {
    const fn event_type(self) -> EventType {
        match self {
            Self::Button { button, down, .. } => EventType::button(button, down),
            Self::Dragged { button, .. } => EventType::motion(Some(button)),
            Self::Moved => EventType::motion(None),
        }
    }
}

/// A key that went down or up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct KeyPress {
    code: VirtualKeycode,
    /// Where the pointer is.
    position: DesktopPoint,
    /// The connection that gets the key.
    owner: ConnectionId,
}

impl KeyPress {
    fn place(self, flags: EventFlags) -> Place {
        Place {
            position: self.position,
            owner: self.owner,
            flags,
            ..Place::default()
        }
    }
}

impl QueuedEvent {
    /// The record of this event for the connection `to` of process `pid`, in whose queue it is.
    fn to_record(&self, to: ConnectionId, pid: Pid) -> EventRecord {
        /// The fields of a press, a release or a move.
        fn add_mouse(
            event: &mut EventRecord,
            action: MouseAction,
            event_number: EventNumber,
            window: WindowId,
        ) {
            let (button, clicks, held) = match action {
                MouseAction::Button {
                    button,
                    down,
                    clicks,
                } => (button.into(), clicks, down),
                MouseAction::Dragged { button, clicks } => (button.into(), clicks, true),
                MouseAction::Moved => (0, 0, false),
            };
            event
                .int(FieldId::MOUSE_SUBTYPE, 0)
                .int(FieldId::EVENT_NUMBER, event_number.0)
                .int(FieldId::CLICK_STATE, clicks)
                .int(
                    FieldId::MOUSE_PRESSURE,
                    if held { PRESSURE_HELD } else { 0 },
                )
                .int(FieldId::MOUSE_BUTTON, button)
                .int(FieldId::MOUSE_DELTA_X, 0)
                .int(FieldId::MOUSE_DELTA_Y, 0)
                .int(FieldId::INSTANT_MOUSER, 0)
                .int(FieldId::UNKNOWN_89, 0)
                .int(FieldId::UNKNOWN_90, 0)
                .int(FieldId::WINDOW_AGAIN, window.0)
                .int(FieldId::WINDOW_ONCE_MORE, window.0)
                .int(FieldId::IS_BUTTON_HELD, u32::from(held))
                .int(FieldId::UNKNOWN_60, 0)
                .wide(FieldId::TRACKING_REGION, 0)
                .wide(FieldId::UNKNOWN_62, 0)
                .int(FieldId::UNKNOWN_63, 0);
        }

        /// The fields of a scroll, in the layout of the recorded ones of a mouse wheel (`scroll-wheel-1`).
        ///
        /// Those also have field 109 before the others here ([`FieldId::DEVICE_EVENT`]), the device's event as IOKit serializes it.
        /// It is left out: there is no such event here, and nothing is known to read it.
        fn add_scroll(event: &mut EventRecord, scroll: Scroll) {
            let Scroll {
                lines,
                fixed_lines: fixed,
                points,
                continuous,
                inverted,
                phase,
            } = scroll;
            for (id, value) in [
                (FieldId::SCROLL_LINES, lines.y.cast_unsigned()),
                (FieldId::SCROLL_LINES_HORIZONTAL, lines.x.cast_unsigned()),
                (FieldId::SCROLL_LINES_THIRD, 0),
                (FieldId::IS_SCROLL_CONTINUOUS, continuous.into()),
                (FieldId::IS_SCROLL_INVERTED, inverted.into()),
                (FieldId::SCROLL_FIXED_LINES, fixed.y.0.cast_unsigned()),
                (
                    FieldId::SCROLL_FIXED_LINES_HORIZONTAL,
                    fixed.x.0.cast_unsigned(),
                ),
                (FieldId::SCROLL_FIXED_LINES_THIRD, 0),
                (FieldId::SCROLL_POINTS, points.y.cast_unsigned()),
                (FieldId::SCROLL_POINTS_HORIZONTAL, points.x.cast_unsigned()),
                (FieldId::SCROLL_POINTS_THIRD, 0),
                // Nothing makes scrolling go on after a gesture.
                (FieldId::SCROLL_MOMENTUM_PHASE, 0),
                (FieldId::SCROLL_PHASE, phase as u32),
                (FieldId::SCROLL_COUNT, 0),
            ] {
                event.int(id, value);
            }
        }

        let mut event = self.start(to, pid);
        match self.kind {
            EventKind::Mouse {
                place,
                action,
                event_number,
            } => add_mouse(&mut event, action, event_number, place.window),
            EventKind::Crossing { .. } => {
                event
                    .int(FieldId::UNKNOWN_60, 0)
                    .wide(FieldId::TRACKING_REGION, 0)
                    .wide(FieldId::UNKNOWN_62, 0)
                    .int(FieldId::UNKNOWN_63, TRACKING_63);
            }
            EventKind::Scroll { scroll, .. } => add_scroll(&mut event, scroll),
            EventKind::Key {
                key,
                ref characters,
                ..
            } => add_key(&mut event, key.code, characters),
            EventKind::FlagsChanged { key, flags } => {
                add_key(&mut event, key.code, &KeyCharacters::none(flags));
            }
            EventKind::Activated => {
                let reason = ActivationReason::SELF_ACTIVATED;
                add_kit(&mut event, KitEvent::Activated { reason });
            }
            EventKind::Deactivated => ProcessFields {
                kind: 0,
                unknown_65: PROCESS_65,
                psn: self.at.psn,
                value: ActivationReason::NONE.0,
                unknown_70: 0,
                pid: Pid::default(),
                unknown_75: 0,
            }
            .add_to(&mut event),
            EventKind::WindowMoved { rect, .. } => {
                add_kit(&mut event, KitEvent::WindowMoved { size: rect.size });
            }
            EventKind::KeyFocus {
                change,
                value,
                subject: (psn, pid),
            } => ProcessFields {
                kind: change.0,
                unknown_65: 0,
                psn,
                value: value.into(),
                unknown_70: 0,
                pid,
                unknown_75: NOTIFICATION_75,
            }
            .add_to(&mut event),
            EventKind::ShowOrHide {
                operation,
                subject: (psn, pid),
            } => ProcessFields {
                kind: ProcessNotification::SHOW_OR_HIDE.0,
                unknown_65: 0,
                psn,
                value: operation.0,
                unknown_70: if operation == ShowHideOperation::HIDE {
                    HIDE_70
                } else {
                    SHOW_70
                },
                pid,
                unknown_75: NOTIFICATION_75,
            }
            .add_to(&mut event),
        }
        event
    }

    /// What takes the place of this and the event right after it, if they can be one: the newer of two moves or drags of the
    /// same type for the same window, or [one scroll](Scroll::merged), at the later's time and place, of two for the same
    /// window with the same modifiers.
    fn merged(&self, later: &Self) -> Option<Self> {
        match (&self.kind, &later.kind) {
            (EventKind::Mouse { place, .. }, EventKind::Mouse { place: newer, .. }) => {
                let kind = self.event_type();
                let alike = (kind, place.window) == (later.event_type(), newer.window);
                (alike && kind.is_pointer_motion()).then(|| later.clone())
            }
            (
                EventKind::Scroll { place, scroll },
                &EventKind::Scroll {
                    place: newer,
                    scroll: more,
                },
            ) => {
                let whose = |place: &Place| (place.window, place.owner, place.flags);
                if whose(place) != whose(&newer) {
                    return None;
                }
                let kind = EventKind::Scroll {
                    place: newer,
                    scroll: scroll.merged(more)?,
                };
                Some(Self { at: later.at, kind })
            }
            _ => None,
        }
    }

    /// Field 55.
    const fn event_type(&self) -> EventType {
        match self.kind {
            EventKind::Mouse { action, .. } => action.event_type(),
            EventKind::Crossing { entered: true, .. } => EventType::MOUSE_ENTERED,
            EventKind::Crossing { entered: false, .. } => EventType::MOUSE_EXITED,
            EventKind::Scroll { .. } => EventType::SCROLL_WHEEL,
            EventKind::Key { down: true, .. } => EventType::KEY_DOWN,
            EventKind::Key { down: false, .. } => EventType::KEY_UP,
            EventKind::FlagsChanged { .. } => EventType::FLAGS_CHANGED,
            EventKind::Activated | EventKind::WindowMoved { .. } => EventType::KIT_DEFINED,
            EventKind::Deactivated => EventType::PROCESS_DEACTIVATED,
            EventKind::KeyFocus { .. } | EventKind::ShowOrHide { .. } => {
                EventType::PROCESS_NOTIFICATION
            }
        }
    }

    /// Where the event is. One that has no place of its own names the connection `to` that gets it as owner.
    fn place(&self, to: ConnectionId) -> Place {
        let own = Place {
            owner: to,
            ..Place::default()
        };
        match self.kind {
            EventKind::Mouse { place, .. }
            | EventKind::Crossing { place, .. }
            | EventKind::Scroll { place, .. } => place,
            EventKind::Key {
                key,
                ref characters,
                ..
            } => key.place(characters.flags),
            EventKind::FlagsChanged { key, flags } => key.place(flags),
            EventKind::Activated | EventKind::Deactivated => Place {
                flags: ACTIVATION_FLAGS,
                ..own
            },
            EventKind::WindowMoved { window, rect } => Place {
                position: rect.origin,
                window,
                window_height: Length::new(rect.size.height),
                ..own
            },
            EventKind::KeyFocus { .. } | EventKind::ShowOrHide { .. } => own,
        }
    }

    /// The fields every event starts with, in the order Big Sur sends them (the layout of its entered and exited events,
    /// which WindowServer makes itself).
    fn start(&self, to: ConnectionId, pid: Pid) -> EventRecord {
        let Snapshot {
            timestamp,
            psn,
            display_height,
        } = self.at;
        let Place {
            position,
            in_window,
            window,
            owner,
            window_height,
            flags,
        } = self.place(to);
        let mut event = EventRecord::new();
        event
            .int(FieldId::UNKNOWN_53, CONSTANT_3)
            .int(FieldId::UNKNOWN_54, 0)
            .int(FieldId::TYPE, self.event_type().0)
            .floats(FieldId::LOCATION, &position.to_f32().to_array())
            .floats(FieldId::LOCATION_IN_WINDOW, &in_window.to_f32().to_array())
            .wide(FieldId::TIMESTAMP, timestamp.as_nanos())
            .int(FieldId::MODIFIERS, flags.bits())
            .int(FieldId::WINDOW, window.0)
            .int(FieldId::WINDOW_OWNER, owner.0)
            .wide(FieldId::TIMESTAMP_AGAIN, timestamp.as_nanos())
            // The poster's pid, uid and gid, which an event WindowServer makes itself leaves 0.
            .int(FieldId::POSTER_PID, 0)
            .int(FieldId::POSTER_UID, 0)
            .int(FieldId::POSTER_GID, 0)
            .int(FieldId::UNKNOWN_101, 0)
            .wide(FieldId::USER_DATA, 0)
            .int(FieldId::SOURCE_STATE, 0)
            .int(FieldId::UNKNOWN_102, 0)
            .int(FieldId::UNKNOWN_103, 0)
            .int(FieldId::UNKNOWN_104, 0)
            .wide(FieldId::DEVICE, 0)
            .int(FieldId::RECEIVER_PID, pid.0)
            .ints(FieldId::RECEIVER_PSN, &[psn.low, psn.high])
            .int(FieldId::RECEIVER, to.0)
            .int(
                FieldId::IS_BACKGROUND,
                u32::from(owner != to && owner.0 != 0),
            )
            .int(FieldId::WINDOW_HEIGHT, window_height.get())
            .int(FieldId::DISPLAY_HEIGHT, display_height.get());
        event
    }
}

/// The fields of a key-down, key-up or flags-changed event, which share their layout.
fn add_key(event: &mut EventRecord, code: VirtualKeycode, characters: &KeyCharacters) {
    event
        .int(FieldId::KEY_CODE, code.0.into())
        // Nothing makes repeats yet.
        .int(FieldId::AUTOREPEAT, 0)
        .int(FieldId::KEYBOARD_TYPE, KEYBOARD_TYPE.0)
        .int(FieldId::IS_TRANSLATED, characters.character_set.into())
        .int(FieldId::CHARACTER, characters.character.into())
        .int(
            FieldId::PLAIN_CHARACTER,
            i32::from(characters.plain_character.cast_signed()).cast_unsigned(),
        )
        .int(FieldId::UNKNOWN_79, 0)
        .int(FieldId::KEY_FLAGS, characters.contents.bits())
        .int(FieldId::DEAD_KEY_STATE, characters.dead_state.0)
        .int(FieldId::UNKNOWN_127, 0)
        .int(FieldId::UNKNOWN_128, 0)
        .push(
            FieldId::KEY_TEXT,
            FieldValue::Int(characters.text.iter().copied().map(u32::from).collect()),
        );
}

/// The fields of an event that AppKit defines.
fn add_kit(event: &mut EventRecord, kit: KitEvent) {
    event
        .int(FieldId::KIT_SUBTYPE, kit.subtype())
        .ints(FieldId::KIT_DATA, &kit.data());
}

/// The fields 64 to 75 of a process event that are not always 0.
struct ProcessFields {
    kind: u32,
    unknown_65: u32,
    psn: ProcessSerialNumber,
    value: u32,
    unknown_70: u32,
    pid: Pid,
    unknown_75: u32,
}

impl ProcessFields {
    fn add_to(self, event: &mut EventRecord) {
        for (id, value) in [
            (FieldId::PROCESS_NOTIFICATION, self.kind),
            (FieldId::UNKNOWN_65, self.unknown_65),
            (FieldId::UNKNOWN_66, 0),
            (FieldId::PROCESS_PSN_LOW, self.psn.low),
            (FieldId::PROCESS_PSN_HIGH, self.psn.high),
            (FieldId::UNKNOWN_69, self.value),
            (FieldId::UNKNOWN_70, self.unknown_70),
            (FieldId::UNKNOWN_71, 0),
            (FieldId::UNKNOWN_72, 0),
            (FieldId::PROCESS_PID, self.pid.0),
            (FieldId::UNKNOWN_74, 0),
            (FieldId::UNKNOWN_75, self.unknown_75),
        ] {
            event.int(id, value);
        }
    }
}

/// Log that a full queue lost records.
pub(crate) fn warn_dropped(to: ConnectionId, pid: Pid) {
    tracing::warn!(
        cid = to.0,
        pid = pid.0,
        "a Mach client does not fetch its events: the oldest are dropped"
    );
}

impl<B: Backings> WindowServer<B> {
    /// Where an input event is, with the window's height as it is now.
    fn place_of(&self, event: &InputEvent) -> Place {
        // The window belongs to the connection `event.owner`, or is the bar.
        let window_height = if event.wid == WindowId::MENU_BAR {
            self.menu_bar().rect.size.height
        } else {
            self.pid_of(event.owner)
                .and_then(|pid| self.window((pid, event.wid)))
                .map_or(0, |win| win.rect().size.height)
        };
        Place {
            position: event.position,
            in_window: if event.wid == WindowId::NONE {
                WindowPoint::zero()
            } else {
                event.window_position
            },
            window: event.wid,
            owner: event.owner,
            window_height: Length::new(window_height),
            flags: event.modifiers.event_flags(),
        }
    }

    /// Queue keyboard or pointer input for a connection.
    pub(crate) fn queue_input(
        &mut self,
        to: ConnectionId,
        pid: Pid,
        event: &InputEvent,
        out: &mut Vec<Delivery>,
    ) {
        let InputSnapshot {
            timestamp,
            event_number,
            click_count: clicks,
            ..
        } = event.snapshot;
        let kind = match event.action {
            InputAction::Key { code, down } => {
                let Some(key) = code.evdev().and_then(Key::from_evdev) else {
                    tracing::debug!(
                        cid = to.0,
                        code = code.0,
                        "a key with no Mac key code is dropped"
                    );
                    return;
                };
                let flags = event.modifiers.event_flags();
                let press = KeyPress {
                    code: key.code,
                    position: event.position,
                    owner: event.owner,
                };
                if key.modifier.is_some() {
                    EventKind::FlagsChanged { key: press, flags }
                } else {
                    EventKind::Key {
                        key: press,
                        down,
                        characters: self.keyboard.translation().translate(&key, down, flags),
                    }
                }
            }
            InputAction::Scroll(scroll) => EventKind::Scroll {
                place: self.place_of(event),
                scroll,
            },
            InputAction::Entered | InputAction::Exited => EventKind::Crossing {
                place: self.place_of(event),
                entered: event.action == InputAction::Entered,
            },
            InputAction::Button { button, down } => EventKind::Mouse {
                place: self.place_of(event),
                action: MouseAction::Button {
                    button,
                    down,
                    clicks,
                },
                event_number,
            },
            InputAction::Motion => EventKind::Mouse {
                place: self.place_of(event),
                action: match event.snapshot.first_pressed() {
                    Some(button) => MouseAction::Dragged { button, clicks },
                    None => MouseAction::Moved,
                },
                event_number,
            },
        };
        self.queue_event((to, pid), timestamp, kind, out);
    }

    /// Queue for the connection `to` that its app is in front now, or is not any more.
    pub(crate) fn queue_activation(
        &mut self,
        to: ConnectionId,
        pid: Pid,
        active: bool,
        out: &mut Vec<Delivery>,
    ) {
        // An activation or deactivation ends the wait of the app that was in front until now.
        self.release_held(out);
        if active {
            self.report_front_app(to, pid, out);
        }
        let kind = if active {
            EventKind::Activated
        } else {
            EventKind::Deactivated
        };
        self.queue_event((to, pid), self.clock, kind, out);
    }

    /// Queue for a status item's connection where the server put it.
    pub(crate) fn queue_window_moved(
        &mut self,
        (pid, window): WindowKey,
        owner: ConnectionId,
        rect: DesktopRect,
        out: &mut Vec<Delivery>,
    ) {
        let kind = EventKind::WindowMoved { window, rect };
        self.queue_event((owner, pid), self.clock, kind, out);
    }

    /// Queue a key focus event for the connection `to` of process `pid`, about the process `subject`.
    pub(crate) fn queue_process_notification(
        &mut self,
        (to, pid): (ConnectionId, Pid),
        change: ProcessNotification,
        value: bool,
        subject: (ProcessSerialNumber, Pid),
        out: &mut Vec<Delivery>,
    ) {
        tracing::debug!(
            cid = to.0,
            pid = pid.0,
            kind = format_args!("{:#x}", change.0),
            value,
            subject = subject.1.0,
            "key focus event"
        );
        let kind = EventKind::KeyFocus {
            change,
            value,
            subject,
        };
        self.queue_event((to, pid), self.clock, kind, out);
    }

    /// Tell the app `psn`, on its connection `to` of process `pid`, that a request to hide or to show itself waits for it. Big
    /// Sur tells every connection of the app. Only the one that registered it can collect the request here, so only that one is
    /// told.
    pub(crate) fn queue_show_or_hide(
        &mut self,
        (to, pid): (ConnectionId, Pid),
        operation: ShowHideOperation,
        psn: ProcessSerialNumber,
        out: &mut Vec<Delivery>,
    ) {
        let interest = ProcessNotification::SHOW_OR_HIDE.interest();
        let wants = |app: &AppConnection| app.notifications.intersects(interest);
        if !self.connections.app(to).is_some_and(wants) {
            return;
        }
        tracing::debug!(
            cid = to.0,
            pid = pid.0,
            op = operation.0,
            "show or hide event"
        );
        let kind = EventKind::ShowOrHide {
            operation,
            subject: (psn, pid),
        };
        self.queue_event((to, pid), self.clock, kind, out);
    }

    /// Queue an event of `timestamp` for a connection, with the state as it is now, and push the wakeup if it needs one.
    fn queue_event(
        &mut self,
        (to, pid): (ConnectionId, Pid),
        timestamp: HostTime,
        kind: EventKind,
        out: &mut Vec<Delivery>,
    ) {
        let at = Snapshot {
            timestamp,
            psn: self.connections.psn_of(pid).unwrap_or_default(),
            display_height: Length::new(self.desktop().height),
        };
        let event = Queued::Event(QueuedEvent { at, kind });
        if self.hold_record(to, pid, event) {
            self.wake_for_events(to, pid, out);
        }
    }

    /// Queue one record for a connection. Returns whether the connection can be woken for it: the records of an app
    /// whose activation waits for LaunchServices are held instead ([`crate::front_report`]).
    fn hold_record(&mut self, to: ConnectionId, pid: Pid, record: Queued) -> bool {
        let Some(app) = self.connections.app_mut(to) else {
            return false;
        };
        let held = self.front_reports.queue_of(to);
        let holding = held.is_some();
        if held.unwrap_or(&mut app.events).push(record) {
            warn_dropped(to, pid);
        }
        !holding
    }

    /// Queue a notification for every connection. Only those that want its kind are woken for it. The others find it when
    /// they next fetch their events.
    pub(crate) fn queue_notification(
        &mut self,
        notification: &NotificationRecord,
        out: &mut Vec<Delivery>,
    ) {
        let clients: Vec<_> = self
            .connections
            .apps()
            .map(|(id, pid, _)| (id, pid))
            .collect();
        for (to, pid) in clients {
            self.queue_notification_for(to, pid, notification.clone(), out);
        }
    }

    /// Queue a notification for one connection, and wake it if it wants the kind.
    pub(crate) fn queue_notification_for(
        &mut self,
        to: ConnectionId,
        pid: Pid,
        notification: NotificationRecord,
        out: &mut Vec<Delivery>,
    ) {
        let kind = notification.kind;
        let record = Queued::Notification(notification);
        if self.hold_record(to, pid, record) && self.connections.wakes_for(to, pid, kind) {
            self.wake_for_events(to, pid, out);
        }
    }

    /// Wake a connection whose interests changed for what waits in its queue, which it may now want.
    pub(crate) fn wake_for_waiting(&mut self, to: ConnectionId, pid: Pid, fx: &mut Outgoing) {
        if self
            .connections
            .app(to)
            .is_some_and(|app| !app.events.is_empty())
        {
            self.wake_for_events(to, pid, &mut fx.deliveries);
        }
    }

    /// Push a wakeup for what is queued for a connection, unless it has one pending.
    pub(crate) fn wake_for_events(&mut self, to: ConnectionId, pid: Pid, out: &mut Vec<Delivery>) {
        let Some(app) = self.connections.app_mut(to) else {
            return;
        };
        if !app.events.wake_pending {
            app.events.wake_pending = true;
            // One line per wakeup, which the apple-skylight runner counts.
            tracing::debug!("mach event wake pid={} cid={}", pid.0, to.0);
            let port = app.event_port;
            out.push(Delivery::new(to, ServerMessage::MachWake { port }));
        }
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{Modifiers, MouseButtons};
    use sugarplum_skylight_protocol::connection::event_stream::shapes;
    use sugarplum_skylight_protocol::session::NotificationKind;

    use super::*;
    use crate::ScrollPhase;
    use crate::skylight::request::tests::{new_client, server};

    fn button_field(action: InputAction, buttons: MouseButtons) -> u32 {
        let mut server = server();
        let (to, pid) = (new_client(&mut server, 7), Pid(7));
        let input = InputEvent {
            wid: WindowId(100),
            owner: to,
            position: DesktopPoint::new(5, 6),
            window_position: WindowPoint::new(5, 6),
            modifiers: Modifiers::empty(),
            action,
            snapshot: InputSnapshot {
                buttons,
                click_count: 1,
                ..Default::default()
            },
        };
        server.queue_input(to, pid, &input, &mut Vec::new());
        let queue = &mut server.connections.app_mut(to).unwrap().events;
        let (stream, _) = queue.take(usize::MAX, to, pid);
        let records = shapes::decode_stream(&stream);
        let [StreamRecord::Event(event)] = &records[..] else {
            panic!("{records:?}")
        };
        event
            .get_int(FieldId::MOUSE_BUTTON)
            // The entered and exited layout has no such field.
            .unwrap_or(0)
    }

    #[test]
    fn the_button_number_follows_the_button_and_is_zero_for_moves_and_crossings() {
        let button = |button, down| InputAction::Button { button, down };
        // Press and release name their button: Quartz's numbering.
        for (pressed, number) in [
            (MouseButton::Left, 0),
            (MouseButton::Right, 1),
            (MouseButton::Center, 2),
            (MouseButton::Side, 3),
            (MouseButton::Task, 7),
        ] {
            assert_eq!(button_field(button(pressed, true), pressed.mask()), number);
            assert_eq!(
                button_field(button(pressed, false), MouseButtons::empty()),
                number
            );
        }
        // A drag carries the lowest held button, a move and the crossings none.
        let held = MouseButton::Right.mask() | MouseButton::Center.mask();
        assert_eq!(button_field(InputAction::Motion, held), 1);
        assert_eq!(
            button_field(InputAction::Motion, MouseButton::Center.mask()),
            2
        );
        assert_eq!(button_field(InputAction::Motion, MouseButtons::empty()), 0);
        assert_eq!(button_field(InputAction::Entered, held), 0);
        assert_eq!(button_field(InputAction::Exited, MouseButtons::empty()), 0);
    }

    const TO: ConnectionId = ConnectionId(0x10001);
    const PID: Pid = Pid(7);

    /// An event that is told from others by its `tag`, which is its time.
    fn event(tag: u32, kind: EventKind) -> Queued {
        let at = Snapshot {
            timestamp: HostTime::from_nanos(tag.into()),
            psn: ProcessSerialNumber::default(),
            display_height: Length::new(800),
        };
        Queued::Event(QueuedEvent { at, kind })
    }

    fn mouse(tag: u32, action: MouseAction, window: u32) -> Queued {
        let place = Place {
            window: WindowId(window),
            ..Place::default()
        };
        let kind = EventKind::Mouse {
            place,
            action,
            event_number: EventNumber(1),
        };
        event(tag, kind)
    }

    fn moved(tag: u32, window: u32) -> Queued {
        mouse(tag, MouseAction::Moved, window)
    }

    fn pressed(tag: u32) -> Queued {
        let action = MouseAction::Button {
            button: MouseButton::Left,
            down: true,
            clicks: 1,
        };
        mouse(tag, action, 1)
    }

    fn scrolled(tag: u32, place: Place, lines: i32, phase: ScrollPhase) -> Queued {
        let scroll = Scroll {
            lines: euclid::vec2(0, lines),
            phase,
            ..Scroll::default()
        };
        event(tag, EventKind::Scroll { place, scroll })
    }

    /// A notification that has its `tag` as its number.
    fn notification(tag: u32, payload: usize) -> Queued {
        Queued::Notification(NotificationRecord {
            kind: NotificationKind::DOCK_RECT,
            sequence: tag,
            rest: vec![0; payload],
        })
    }

    /// What is queued, oldest first.
    fn tags(queue: &EventQueue) -> Vec<u64> {
        let tag = |record: &Queued| match record {
            Queued::Event(event) => event.at.timestamp.as_nanos(),
            Queued::Notification(notification) => notification.sequence.into(),
        };
        queue.records.iter().map(tag).collect()
    }

    fn queue_of(records: impl IntoIterator<Item = Queued>) -> EventQueue {
        let mut queue = EventQueue::new();
        for record in records {
            assert!(!queue.push(record));
        }
        queue
    }

    #[test]
    fn records_come_out_in_order_and_in_batches_under_the_cap() {
        // Each is 100 bytes, 20 of them its headers.
        let mut queue = queue_of((1..=6).map(|tag| notification(tag, 80)));
        for (max, left) in [(299, vec![3, 4, 5, 6]), (200, vec![5, 6])] {
            let (stream, taken) = queue.take(max, TO, PID);
            assert_eq!((stream.len(), taken), (200, 2));
            assert_eq!(tags(&queue), left);
        }
        // A record bigger than the cap is still taken alone, so a stream always moves.
        let (alone, taken) = queue.take(10, TO, PID);
        assert_eq!((alone.len(), taken), (100, 1));
        // Behind another it waits for its turn.
        queue.push(notification(7, 5000));
        assert_eq!(queue.take(1000, TO, PID).1, 1);
        assert_eq!(tags(&queue), [7]);
        assert_eq!(queue.take(1000, TO, PID).0.len(), 5020);
        assert!(queue.is_empty());
        assert_eq!(queue.payload_bytes, 0);
    }

    #[test]
    fn a_record_that_cannot_be_encoded_is_skipped() {
        // More text than the count of a field can say.
        let endless = |tag| {
            let characters = KeyCharacters {
                text: vec![0; 0x1_0000],
                ..KeyCharacters::default()
            };
            let key = KeyPress {
                code: VirtualKeycode(0),
                position: DesktopPoint::zero(),
                owner: TO,
            };
            let kind = EventKind::Key {
                key,
                down: true,
                characters,
            };
            event(tag, kind)
        };
        let mut queue = queue_of([endless(1), pressed(2), endless(3), pressed(4), endless(5)]);
        let (stream, taken) = queue.take(usize::MAX, TO, PID);
        let times: Vec<_> = shapes::decode_stream(&stream)
            .iter()
            .map(|record| record.as_event()?.get_wide(FieldId::TIMESTAMP))
            .collect();
        assert_eq!((taken, times), (2, vec![Some(2), Some(4)]));
        assert!(queue.is_empty());
        assert_eq!(queue_of([endless(1)]).take(10, TO, PID), (Vec::new(), 0));
    }

    #[test]
    fn a_move_or_drag_becomes_the_next_one_of_the_same_type_and_window() {
        let dragged = |tag, button| mouse(tag, MouseAction::Dragged { button, clicks: 1 }, 1);
        let (left, right) = (MouseButton::Left, MouseButton::Right);
        for (one, newer) in [
            (moved(1, 1), moved(2, 1)),
            (dragged(1, left), dragged(2, left)),
            // Every button but the left and the right one has the same type.
            (
                dragged(1, MouseButton::Center),
                dragged(2, MouseButton::Side),
            ),
        ] {
            assert_eq!(one.merged(&newer), Some(newer));
        }
        let amount = scrolled(2, Place::default(), 1, ScrollPhase::None);
        for (one, other) in [
            (moved(1, 1), moved(2, 2)),
            (moved(1, 1), dragged(2, left)),
            (dragged(1, left), dragged(2, right)),
            (pressed(1), pressed(2)),
            (moved(1, 0), amount),
            (notification(1, 0), notification(1, 0)),
        ] {
            assert_eq!(one.merged(&other), None);
        }
    }

    #[test]
    fn scrolls_add_up_at_the_time_and_place_of_the_later_one() {
        let place = Place {
            window: WindowId(1),
            owner: TO,
            window_height: Length::new(50),
            ..Place::default()
        };
        let one = scrolled(1, place, 2, ScrollPhase::Changed);
        let later = Place {
            position: DesktopPoint::new(3, 4),
            window_height: Length::new(60),
            ..place
        };
        assert_eq!(
            one.merged(&scrolled(2, later, 5, ScrollPhase::Changed)),
            Some(scrolled(2, later, 7, ScrollPhase::Changed))
        );
        let elsewhere = [
            Place {
                window: WindowId(2),
                ..place
            },
            Place {
                owner: ConnectionId(1),
                ..place
            },
            Place {
                flags: EventFlags::SHIFT,
                ..place
            },
        ];
        for other in elsewhere {
            assert_eq!(
                one.merged(&scrolled(2, other, 5, ScrollPhase::Changed)),
                None
            );
        }
        let end = scrolled(2, place, 0, ScrollPhase::Ended);
        assert_eq!(one.merged(&end), None);
    }

    #[test]
    fn a_full_queue_merges_consecutive_moves_for_one_window_before_dropping_anything() {
        // A press, and then moves of one window and of another.
        let moves = (1..MAX_QUEUED_EVENTS as u32).map(|tag| moved(tag, 1 + tag / 100));
        let mut queue = queue_of(std::iter::once(pressed(0)).chain(moves));
        assert_eq!(queue.records.len(), MAX_QUEUED_EVENTS);
        // One more: the oldest of two consecutive moves for window 1 goes, nothing else, and no warning.
        assert!(!queue.push(pressed(1000)));
        assert_eq!((queue.records.len(), queue.dropped), (MAX_QUEUED_EVENTS, 0));
        assert_eq!(tags(&queue)[..3], [0, 2, 3]);
        assert_eq!(tags(&queue).last(), Some(&1000));
    }

    #[test]
    fn a_full_queue_that_cannot_merge_drops_its_oldest_amount_of_a_scroll_and_then_its_oldest_record()
     {
        let count = MAX_QUEUED_EVENTS as u32;
        let scroll = |tag, phase| scrolled(tag, Place::default(), 1, phase);
        // A move for window 1, 2, 1, 2 ...: no two consecutive ones match.
        let mut queue = queue_of((0..count).map(|tag| match tag {
            1 => scroll(tag, ScrollPhase::Began),
            2 => pressed(tag),
            3 => scroll(tag, ScrollPhase::Changed),
            _ => moved(tag, 1 + tag % 2),
        }));
        assert!(
            queue.push(pressed(1000)),
            "the first drop is worth a warning"
        );
        assert_eq!(tags(&queue)[..4], [0, 1, 2, 4]);
        assert!(!queue.push(pressed(1001)), "later drops are quiet");
        assert_eq!(tags(&queue)[..3], [1, 2, 4]);
        assert_eq!((queue.records.len(), queue.dropped), (MAX_QUEUED_EVENTS, 2));
    }

    #[test]
    fn too_many_bytes_of_payload_cost_the_oldest_notifications_that_have_one() {
        const HALF: usize = MAX_QUEUED_EVENT_BYTES / 2;
        let mut queue = queue_of([
            pressed(0),
            notification(1, 0),
            notification(2, HALF),
            moved(3, 1),
            notification(4, HALF),
        ]);
        assert!(queue.push(notification(5, 1)));
        assert_eq!(tags(&queue), [0, 1, 3, 4, 5]);
        assert_eq!(queue.payload_bytes, HALF + 1);
        // One that is over the limit by itself takes the place of all others.
        assert!(!queue.push(notification(6, MAX_QUEUED_EVENT_BYTES + 1)));
        assert_eq!(tags(&queue), [0, 1, 3, 6]);
        assert_eq!(queue.dropped, 3);
        // What needs no room leaves it alone.
        queue.push(pressed(7));
        queue.push(notification(8, 0));
        assert_eq!(tags(&queue), [0, 1, 3, 6, 7, 8]);
        queue.push(notification(9, 1));
        assert_eq!(tags(&queue), [0, 1, 3, 7, 8, 9]);
        assert_eq!((queue.payload_bytes, queue.dropped), (1, 4));
    }

    #[test]
    fn records_are_appended_in_order_and_under_the_same_limits() {
        const HALF: usize = MAX_QUEUED_EVENT_BYTES / 2;
        let mut queue = queue_of([pressed(0), notification(1, HALF)]);
        let later = queue_of([pressed(2), notification(3, HALF + 1), moved(4, 1)]);
        assert!(queue.append(later));
        assert_eq!(tags(&queue), [0, 2, 3, 4]);
        // A move at the end merges with one that is appended.
        let count = MAX_QUEUED_EVENTS as u32;
        assert!(!queue.append(queue_of((5..count + 2).map(|tag| moved(tag, 1)))));
        assert_eq!((queue.records.len(), queue.dropped), (MAX_QUEUED_EVENTS, 1));
        assert_eq!(tags(&queue)[..5], [0, 2, 3, 5, 6]);
    }

    #[test]
    fn a_drop_warns_the_first_time_and_then_every_thousandth() {
        let mut queue = queue_of((0..MAX_QUEUED_EVENTS as u32).map(pressed));
        let warnings = (0..2100).filter(|_| queue.push(pressed(0))).count();
        assert_eq!(warnings, 3, "drops 1, 1000 and 2000");
    }
}
