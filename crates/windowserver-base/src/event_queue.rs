//! The events of Apple's SkyLight clients: what the server queues for a connection, and how it wakes the client.
//!
//! A client of Apple's SkyLight does not get input as messages. WindowServer queues records (events and connection
//! notifications) for each connection and sends a bare wakeup message to the event port the client named in
//! `NewConnectionPort`; the client then fetches the queue with `GetPortStreamOutofline` (see
//! [`sugarplum_skylight_protocol::connection::event_stream`] for the record format). This module is that queue and
//! the translation of what the session's state machine reports ([`Event`](crate::Event)) into records.
//! What a key types is worked out here, with the session's keyboard layout ([`sugarplum_keyboard::KeyTranslation`]).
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
    ConnectionId, Desktop, DesktopPoint, DesktopRect, EventFlags, EventType, HostTime,
    InputSnapshot, KEYBOARD_TYPE, MouseButton, Pid, ProcessSerialNumber, VirtualKeycode, WindowId,
    WindowPoint,
};
use sugarplum_skylight_protocol::connection::event_stream::{
    ActivationReason, EventRecord, FieldId, FieldValue, KitEvent, NotificationRecord,
    ProcessNotification, StreamRecord,
};

use crate::limits::{MAX_QUEUED_EVENT_BYTES, MAX_QUEUED_EVENTS};
use crate::{
    Backings, Delivery, InputAction, InputEvent, Outgoing, Scroll, WindowKey, WindowServer,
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
/// Field 75 of a key focus event, 3 in all 24 samples of `goal27-mig-status-items`.
const KEY_FOCUS_75: u32 = 3;

/// What lets a record become one with the next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Mergeable {
    /// A move, which a newer one replaces.
    Motion(Motion),
    /// A scroll that is only an amount, which adds to that of a newer one.
    Scroll(Box<QueuedScroll>),
}

/// What a record that is a pointer motion must have in common with the newer one that replaces it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Motion {
    kind: EventType,
    window: WindowId,
}

/// All that the record of a scroll is made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QueuedScroll {
    to: ConnectionId,
    pid: Pid,
    at: Snapshot,
    place: Place,
    scroll: Scroll,
}

impl QueuedScroll {
    /// This and the scroll right after it as one, at the later's time and place. `None` if they are not for the same window with
    /// the same modifiers, or cannot be [one scroll](Scroll::merged).
    fn merged(&self, later: &Self) -> Option<Self> {
        let whose = |queued: &Self| {
            let Place {
                window,
                owner,
                flags,
                ..
            } = queued.place;
            (queued.to, window, owner, flags)
        };
        if whose(self) != whose(later) {
            return None;
        }
        let scroll = self.scroll.merged(later.scroll)?;
        Some(Self { scroll, ..*later })
    }

    fn record(&self) -> EventRecord {
        let Self {
            to,
            pid,
            at,
            place,
            scroll,
        } = *self;
        let kind = EventKind::Scroll { place, scroll };
        QueuedEvent { at, kind }.to_record(to, pid)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Queued {
    bytes: Vec<u8>,
    merge: Option<Mergeable>,
}

impl Queued {
    /// What takes the place of this and the record right after it, if they can be one.
    fn merged(&self, later: &Self) -> Option<Self> {
        match (self.merge.as_ref()?, later.merge.as_ref()?) {
            (Mergeable::Motion(motion), Mergeable::Motion(newer)) => {
                (motion == newer).then(|| later.clone())
            }
            (Mergeable::Scroll(scroll), Mergeable::Scroll(newer)) => {
                let merged = scroll.merged(newer)?;
                Some(Self {
                    bytes: StreamRecord::Event(merged.record()).encode().ok()?,
                    merge: Some(Mergeable::Scroll(Box::new(merged))),
                })
            }
            _ => None,
        }
    }
}

/// The records waiting for one connection, and whether it has been woken for them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct EventQueue {
    records: VecDeque<Queued>,
    bytes: usize,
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
            bytes: 0,
            wake_pending: false,
            dropped: 0,
        }
    }

    /// Whether nothing is queued.
    pub(crate) fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// How many records are queued.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.records.len()
    }

    /// Queue an encoded record. A queue that this overfills first merges the oldest two consecutive moves or scrolls for the
    /// same window. If there are none it loses its oldest scroll, since an app can do without a part of the way, but not without
    /// a release or the start of a gesture. Then it loses its oldest record. Returns whether this drop is one worth a warning
    /// (the first, then every thousandth).
    pub(crate) fn push(&mut self, bytes: Vec<u8>, merge: Option<Mergeable>) -> bool {
        self.bytes += bytes.len();
        self.records.push_back(Queued { bytes, merge });
        let mut warn = false;
        while self.records.len() > 1
            && (self.records.len() > MAX_QUEUED_EVENTS || self.bytes > MAX_QUEUED_EVENT_BYTES)
        {
            if !self.coalesce() {
                let scroll = self
                    .records
                    .iter()
                    .position(|record| matches!(record.merge, Some(Mergeable::Scroll(_))));
                self.remove(scroll.unwrap_or(0));
                self.dropped += 1;
                warn |= self.dropped == 1 || self.dropped.is_multiple_of(1000);
            }
        }
        warn
    }

    /// Queue every record of `later` after these. Returns what [`Self::push`] does, for all of them.
    pub(crate) fn append(&mut self, later: Self) -> bool {
        let mut warn = false;
        for Queued { bytes, merge } in later.records {
            warn |= self.push(bytes, merge);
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
        self.bytes += merged.bytes.len();
        self.bytes -= self.records[next].bytes.len();
        self.records[next] = merged;
        self.remove(next - 1);
        true
    }

    fn remove(&mut self, at: usize) {
        if let Some(old) = self.records.remove(at) {
            self.bytes -= old.bytes.len();
        }
    }

    /// Take records, oldest first, until the next would take the stream over `max` bytes (one is always taken). Returns
    /// the stream and how many records it holds.
    pub(crate) fn take(&mut self, max: usize) -> (Vec<u8>, usize) {
        let mut stream = Vec::new();
        let mut taken = 0;
        while let Some(front) = self.records.front() {
            if !stream.is_empty() && stream.len() + front.bytes.len() > max {
                break;
            }
            if let Some(record) = self.records.pop_front() {
                self.bytes -= record.bytes.len();
                stream.extend(record.bytes);
                taken += 1;
            }
        }
        (stream, taken)
    }
}

/// An event for a connection as it was when it was queued, so that a client that fetches late is told of nothing newer.
#[derive(Clone, Debug, PartialEq, Eq)]
struct QueuedEvent {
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
        event_number: u32,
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
    /// `NSApplicationActivated`. Big Sur's other recorded shape for the same moment is the type 20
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
            event_number: u32,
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
                .int(FieldId::MOUSE_7, 0)
                .int(FieldId::MOUSE_NUMBER, event_number)
                .int(FieldId::MOUSE_CLICK, clicks)
                .int(
                    FieldId::MOUSE_PRESSURE,
                    if held { PRESSURE_HELD } else { 0 },
                )
                .int(FieldId::MOUSE_BUTTON_NUMBER, button)
                .int(FieldId::MOUSE_4, 0)
                .int(FieldId::MOUSE_5, 0)
                .int(FieldId::MOUSE_6, 0)
                .int(FieldId::MOUSE_89, 0)
                .int(FieldId::MOUSE_90, 0)
                .int(FieldId::MOUSE_WINDOW, window.0)
                .int(FieldId::MOUSE_WINDOW_2, window.0)
                .int(FieldId::MOUSE_BUTTON_DOWN, u32::from(held))
                .int(FieldId::TRACKING_60, 0)
                .wide(FieldId::TRACKING_REGION, 0)
                .wide(FieldId::TRACKING_62, 0)
                .int(FieldId::TRACKING_63, 0);
        }

        /// The fields of a scroll, in the layout of the recorded ones of a mouse wheel (`scroll-wheel-1`).
        ///
        /// Those also have field 109 before the others here ([`FieldId::HID_EVENT`]), the device's event as IOKit serializes it.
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
                (FieldId::SCROLL_LINES_VERTICAL, lines.y.cast_unsigned()),
                (FieldId::SCROLL_LINES_HORIZONTAL, lines.x.cast_unsigned()),
                (FieldId::SCROLL_LINES_THIRD, 0),
                (FieldId::SCROLL_CONTINUOUS, continuous.into()),
                (FieldId::SCROLL_INVERTED, inverted.into()),
                (
                    FieldId::SCROLL_FIXED_LINES_VERTICAL,
                    fixed.y.0.cast_unsigned(),
                ),
                (
                    FieldId::SCROLL_FIXED_LINES_HORIZONTAL,
                    fixed.x.0.cast_unsigned(),
                ),
                (FieldId::SCROLL_FIXED_LINES_THIRD, 0),
                (FieldId::SCROLL_POINTS_VERTICAL, points.y.cast_unsigned()),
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
                    .int(FieldId::TRACKING_60, 0)
                    .wide(FieldId::TRACKING_REGION, 0)
                    .wide(FieldId::TRACKING_62, 0)
                    .int(FieldId::TRACKING_63, TRACKING_63);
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
                pid,
                unknown_75: KEY_FOCUS_75,
            }
            .add_to(&mut event),
        }
        event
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
            EventKind::KeyFocus { .. } => EventType::PROCESS_NOTIFICATION,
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
            EventKind::KeyFocus { .. } => own,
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
            .int(FieldId::CONSTANT_3, CONSTANT_3)
            .int(FieldId::ZERO_54, 0)
            .int(FieldId::TYPE, self.event_type().0)
            .floats(FieldId::LOCATION, &position.to_f32().to_array())
            .floats(FieldId::WINDOW_LOCATION, &in_window.to_f32().to_array())
            .wide(FieldId::TIMESTAMP, timestamp.as_nanos())
            .int(FieldId::FLAGS, flags.bits())
            .int(FieldId::WINDOW, window.0)
            .int(FieldId::OWNER_CONNECTION, owner.0)
            .wide(FieldId::TIMESTAMP_COPY, timestamp.as_nanos())
            // The poster's pid, uid and gid, which an event WindowServer makes itself leaves 0.
            .int(FieldId::SOURCE_PID, 0)
            .int(FieldId::SOURCE_UID, 0)
            .int(FieldId::SOURCE_GID, 0)
            .int(FieldId::FIELD_101, 0)
            .wide(FieldId::ZERO_42, 0)
            .int(FieldId::FIELD_45, 0)
            .int(FieldId::FIELD_102, 0)
            .int(FieldId::ZERO_103, 0)
            .int(FieldId::ZERO_104, 0)
            .wide(FieldId::ZERO_87, 0)
            .int(FieldId::TARGET_PID, pid.0)
            .ints(FieldId::TARGET_PSN, &[psn.low, psn.high])
            .int(FieldId::RECEIVER_CONNECTION, to.0)
            .int(FieldId::BACKGROUND, u32::from(owner != to && owner.0 != 0))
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
        .int(FieldId::KEY_AUTOREPEAT, 0)
        .int(FieldId::KEY_KEYBOARD_TYPE, KEYBOARD_TYPE.0)
        .int(FieldId::KEY_CHARACTER_SET, characters.character_set.into())
        .int(FieldId::KEY_CHARACTER, characters.character.into())
        .int(
            FieldId::KEY_PLAIN_CHARACTER,
            i32::from(characters.plain_character.cast_signed()).cast_unsigned(),
        )
        .int(FieldId::KEY_79, 0)
        .int(FieldId::KEY_CONTENTS, characters.contents.bits())
        .int(FieldId::KEY_DEAD_STATE, characters.dead_state.0)
        .int(FieldId::KEY_127, 0)
        .int(FieldId::KEY_128, 0)
        .push(
            FieldId::KEY_TEXT,
            FieldValue::Int(characters.text.iter().copied().map(u32::from).collect()),
        );
}

/// The fields of an event that AppKit defines.
fn add_kit(event: &mut EventRecord, kit: KitEvent) {
    event
        .int(FieldId::SUBTYPE, kit.subtype())
        .ints(FieldId::KIT_DATA, &kit.data());
}

/// The fields 64 to 75 of a process event that are not always 0.
struct ProcessFields {
    kind: u32,
    unknown_65: u32,
    psn: ProcessSerialNumber,
    value: u32,
    pid: Pid,
    unknown_75: u32,
}

impl ProcessFields {
    fn add_to(self, event: &mut EventRecord) {
        for (id, value) in [
            (FieldId::PROCESS_FLAGS, self.kind),
            (FieldId::PROCESS_65, self.unknown_65),
            (FieldId::PROCESS_66, 0),
            (FieldId::PROCESS_PSN_LOW, self.psn.low),
            (FieldId::PROCESS_PSN_HIGH, self.psn.high),
            (FieldId::PROCESS_REASON, self.value),
            (FieldId::PROCESS_70, 0),
            (FieldId::PROCESS_71, 0),
            (FieldId::PROCESS_72, 0),
            (FieldId::PROCESS_PID, self.pid.0),
            (FieldId::PROCESS_74, 0),
            (FieldId::PROCESS_75, self.unknown_75),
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
        let merge = match kind {
            EventKind::Mouse { place, action, .. } if action.event_type().is_pointer_motion() => {
                Some(Mergeable::Motion(Motion {
                    kind: action.event_type(),
                    window: place.window,
                }))
            }
            EventKind::Scroll { place, scroll } if scroll.is_only_an_amount() => {
                Some(Mergeable::Scroll(Box::new(QueuedScroll {
                    to,
                    pid,
                    at,
                    place,
                    scroll,
                })))
            }
            _ => None,
        };
        let record = QueuedEvent { at, kind }.to_record(to, pid);
        if self.hold_record(to, pid, &StreamRecord::Event(record), merge) {
            self.wake_for_events(to, pid, out);
        }
    }

    /// Queue one record for a connection. Returns whether the connection can be woken for it: the records of an app
    /// whose activation waits for LaunchServices are held instead ([`crate::front_report`]).
    fn hold_record(
        &mut self,
        to: ConnectionId,
        pid: Pid,
        record: &StreamRecord,
        merge: Option<Mergeable>,
    ) -> bool {
        let bytes = match record.encode() {
            Ok(bytes) => bytes,
            Err(error) => {
                tracing::warn!(%error, cid = to.0, "an event record could not be encoded");
                return false;
            }
        };
        let Some(app) = self.connections.app_mut(to) else {
            return false;
        };
        let held = self.front_reports.queue_of(to);
        let holding = held.is_some();
        if held.unwrap_or(&mut app.events).push(bytes, merge) {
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
        let record = StreamRecord::Notification(notification);
        if self.hold_record(to, pid, &record, None) && self.connections.wakes_for(to, pid, kind) {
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
            out.push(Delivery {
                to,
                message: ServerMessage::MachWake {
                    port: app.event_port,
                },
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{Modifiers, MouseButtons};

    use super::*;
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
        let (stream, _) = queue.take(usize::MAX);
        let records = StreamRecord::decode_stream(&stream).unwrap();
        let [StreamRecord::Event(event)] = &records[..] else {
            panic!("{records:?}")
        };
        event
            .get_int(FieldId::MOUSE_BUTTON_NUMBER)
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

    fn record(tag: u8) -> Vec<u8> {
        vec![tag; 100]
    }

    fn motion(window: u32) -> Option<Mergeable> {
        Some(Mergeable::Motion(Motion {
            kind: EventType::MOUSE_MOVED,
            window: WindowId(window),
        }))
    }

    #[test]
    fn records_come_out_in_order_and_in_batches_under_the_cap() {
        let mut queue = EventQueue::default();
        for tag in 1..=5 {
            assert!(!queue.push(record(tag), None));
        }
        assert_eq!(queue.len(), 5);
        // 250 bytes hold two records of 100; the third would pass the cap.
        let (first, taken) = queue.take(250);
        assert_eq!(taken, 2);
        assert_eq!(first.len(), 200);
        assert_eq!((first[0], first[100]), (1, 2));
        assert_eq!(queue.len(), 3);
        // A record bigger than the cap is still taken alone, so a stream always moves.
        let (alone, _) = queue.take(10);
        assert_eq!(alone.len(), 100);
        let (rest, count) = queue.take(10_000);
        assert_eq!((rest.len(), count, rest[0], rest[100]), (200, 2, 4, 5));
        assert!(queue.is_empty());
        assert_eq!(queue.bytes, 0);
    }

    #[test]
    fn a_full_queue_merges_consecutive_moves_for_one_window_before_dropping_anything() {
        let mut queue = EventQueue::default();
        // Records by count: fill to the cap with one button record and then moves of two windows alternating in pairs.
        queue.push(record(0), None);
        for index in 1..MAX_QUEUED_EVENTS {
            queue.push(record(index as u8), motion(if index < 100 { 1 } else { 2 }));
        }
        assert_eq!(queue.len(), MAX_QUEUED_EVENTS);
        assert_eq!(queue.dropped, 0);
        // One more: the oldest of two consecutive moves for window 1 goes, nothing else, and no warning.
        assert!(!queue.push(record(255), None));
        assert_eq!((queue.len(), queue.dropped), (MAX_QUEUED_EVENTS, 0));
        let (stream, _) = queue.take(usize::MAX);
        // The first move record (tag 1) was merged away; the button record and the newer moves are all there.
        assert_eq!(stream[0], 0);
        assert_eq!(stream[100], 2);
        assert_eq!(stream.len(), MAX_QUEUED_EVENTS * 100);
    }

    #[test]
    fn moves_of_different_windows_or_with_a_press_between_are_not_merged() {
        let mut queue = EventQueue::default();
        for index in 0..MAX_QUEUED_EVENTS {
            // A move for window 1, 2, 1, 2 ...: no two consecutive ones match.
            queue.push(record(index as u8), motion(1 + (index as u32 % 2)));
        }
        assert!(
            queue.push(record(200), None),
            "the first drop is worth a warning"
        );
        assert_eq!((queue.len(), queue.dropped), (MAX_QUEUED_EVENTS, 1));
        assert!(!queue.push(record(201), None), "later drops are quiet");
        assert_eq!(queue.dropped, 2);
        // The oldest were dropped.
        let (stream, _) = queue.take(usize::MAX);
        assert_eq!(stream[0], 2);
        assert_eq!(stream[stream.len() - 100], 201);
    }

    #[test]
    fn the_byte_cap_bounds_the_queue_too() {
        let mut queue = EventQueue::default();
        let big = vec![7u8; MAX_QUEUED_EVENT_BYTES / 4 + 1];
        for _ in 0..10 {
            queue.push(big.clone(), None);
        }
        assert!(queue.bytes <= MAX_QUEUED_EVENT_BYTES);
        assert_eq!(queue.len(), 3);
        assert_eq!(queue.dropped, 7);
    }

    #[test]
    fn a_drop_warns_the_first_time_and_then_every_thousandth() {
        let mut queue = EventQueue::default();
        for _ in 0..MAX_QUEUED_EVENTS {
            queue.push(record(0), None);
        }
        let warnings = (0..2100).filter(|_| queue.push(record(0), None)).count();
        assert_eq!(warnings, 3, "drops 1, 1000 and 2000");
    }
}
