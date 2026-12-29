//! What a client has told the server about itself, kept on its connection.
//!
//! The interests decide which notifications a client is woken for. The masks and switches are stored and not used yet: they
//! will drive which events a client is sent.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use sugarplum_models::{EventMask, HotKeyId, PortHandle, ProcessSerialNumber, ShowHideOperation};
use sugarplum_skylight_protocol::body::Text;
use sugarplum_skylight_protocol::connection::{
    HotKeyMode, HotKeyNumber, ServiceRequestId, SetEventCapture, SetHotKey,
    SetSymbolicHotKeyWithOption,
};
use sugarplum_skylight_protocol::formats::plist::PropertyList;
use sugarplum_skylight_protocol::session::{
    GestureMask, InterestOperation, NotificationKind, ProcessNotificationMask, SetNotifications,
};

/// An application a client registered with `CreateApplication`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Application {
    /// The number it chose, which later calls name it by.
    pub psn: ProcessSerialNumber,
    /// Its name.
    pub name: String,
}

/// One client's connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppConnection {
    /// Its bundle identifier.
    pub bundle: String,
    /// The relay's handle for the port it wants event wakeups on.
    pub event_port: PortHandle,
    /// The application it registered, if it has.
    pub application: Option<Application>,
    /// `SetAuxConn`: the application of another connection of the process, which this one belongs to.
    pub auxiliary_of: Option<ProcessSerialNumber>,
    /// The kinds that `SetProcessNotifyInterests` keeps here, sorted, or `None` if no list was taken. Changed only by
    /// [`change_process_interests`](Self::change_process_interests).
    process_interests: Option<Vec<NotificationKind>>,
    /// The kinds that `SetConnectionNotifyInterests` keeps, sorted. Changed only by
    /// [`change_connection_interests`](Self::change_connection_interests).
    connection_interests: Vec<NotificationKind>,
    /// The word `SetNotifications` changes.
    pub notifications: ProcessNotificationMask,
    /// The mask of `SetGestureEventSubmask`.
    pub gesture_mask: GestureMask,
    /// Whether the client asked for window modification notifications.
    pub window_modification: bool,
    /// Whether the client asked for occlusion notifications.
    pub occlusion: bool,
    /// The mask of `CoalesceEventsInMask`: the event types that may be merged. It is kept, and nothing here reads it yet.
    pub coalesce_mask: EventMask,
    /// `DisableUpdateForConnection` minus `ReenableUpdateForConnectionSync`: how many updates the client holds back.
    /// Nothing batches updates yet; the count is kept.
    pub updates_disabled: u32,
    /// `SetSymbolicHotKeyWithOption`: the latest request for each hot key id.
    pub hot_keys: BTreeMap<HotKeyId, SetSymbolicHotKeyWithOption>,
    /// `SetHotKey`: the hot keys the client asked for itself, by the number it gave each. No event is sent for one yet.
    pub own_hot_keys: BTreeMap<HotKeyNumber, SetHotKey>,
    /// `SetGlobalHotKeyOperatingMode`: which hot keys are to work. Nothing goes by it yet.
    pub hot_key_mode: HotKeyMode,
    /// `SetEventCapture`: the events the connection wants, whatever window they are for. No event is routed by it yet.
    pub event_capture: Option<SetEventCapture>,
    /// The cursor the client made current, by `SetRegisteredCursor` or as it registered it, if that has a name.
    pub current_cursor: Option<Text>,
    /// `RegisterCursorImages`: the names of the cursors that are for this connection alone.
    pub cursors: BTreeSet<Text>,
    /// `ConnectionSetSpinning`: whether the app stopped responding. Big Sur shows the wait cursor over its windows then, which
    /// there is none of here.
    pub spinning: bool,
    /// `SetConnectionProperty`: each value as sent, by key.
    pub properties: BTreeMap<String, PropertyList>,
    /// Show and hide requests other processes made of this one (`AppShowHideOp`), oldest first, until the client
    /// dequeues them.
    pub service_requests: VecDeque<ServiceRequest>,
    /// The records queued for the client's next `GetPortStreamOutofline`, and whether it was woken for them.
    pub(crate) events: crate::event_queue::EventQueue,
}

/// A show or hide request queued for an application.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServiceRequest {
    /// The request number the client completes it by.
    pub id: ServiceRequestId,
    /// The operation as the target gets it: [`HIDE`](ShowHideOperation::HIDE) or [`SHOW`](ShowHideOperation::SHOW). Those of
    /// `AppShowHideOp` that Big Sur never gives to a target are kept as they were sent.
    pub op: ShowHideOperation,
    /// The process that asked is not recorded; the target is the queue's owner.
    pub psn: ProcessSerialNumber,
}

impl AppConnection {
    /// The application the connection is part of: the one it registered or, for an auxiliary connection, the one that named
    /// it.
    #[must_use]
    pub fn psn(&self) -> Option<ProcessSerialNumber> {
        let own = self.application.as_ref().map(|app| app.psn);
        own.or(self.auxiliary_of)
    }

    /// The kinds of `SetConnectionNotifyInterests`, sorted.
    #[must_use]
    pub fn connection_interests(&self) -> &[NotificationKind] {
        &self.connection_interests
    }

    /// The kinds of `SetProcessNotifyInterests`, sorted, or `None` if the connection has taken no list.
    #[must_use]
    pub fn process_interests(&self) -> Option<&[NotificationKind]> {
        self.process_interests.as_deref()
    }

    /// Take the list of a `SetConnectionNotifyInterests`. As on Big Sur, it has to be the kept list with one kind more or one
    /// kind less. `false`, which changes nothing, for any other.
    pub fn change_connection_interests(&mut self, kinds: &[NotificationKind]) -> bool {
        let new = sorted(kinds);
        let kept = &self.connection_interests;
        let taken = has_one_more(&new, kept) || has_one_more(kept, &new);
        if taken {
            self.connection_interests = new;
        }
        taken
    }

    /// Take the list of a `SetProcessNotifyInterests`, if it goes with the kept kinds as `operation` says. `false`, which
    /// changes nothing, if not.
    pub fn change_process_interests(
        &mut self,
        operation: InterestOperation,
        kinds: &[NotificationKind],
    ) -> bool {
        let new = sorted(kinds);
        let taken = match (operation, &self.process_interests) {
            (InterestOperation::REPLACE, _) | (InterestOperation::CONFIRM, None) => true,
            (InterestOperation::CONFIRM, Some(kept)) => *kept == new,
            (InterestOperation::ADD, Some(kept)) => has_one_more(&new, kept),
            (InterestOperation::REMOVE, Some(kept)) => has_one_more(kept, &new),
            _ => false,
        };
        if taken {
            self.process_interests = Some(new);
        }
        taken
    }

    /// A connection that has said only what `NewConnectionPort` carries.
    #[must_use]
    pub const fn new(bundle: String, event_port: PortHandle) -> Self {
        Self {
            bundle,
            event_port,
            application: None,
            auxiliary_of: None,
            process_interests: None,
            connection_interests: Vec::new(),
            notifications: SetNotifications::INITIAL,
            gesture_mask: GestureMask::empty(),
            window_modification: false,
            occlusion: false,
            coalesce_mask: EventMask::empty(),
            updates_disabled: 0,
            hot_keys: BTreeMap::new(),
            own_hot_keys: BTreeMap::new(),
            hot_key_mode: HotKeyMode(0),
            event_capture: None,
            current_cursor: None,
            cursors: BTreeSet::new(),
            spinning: false,
            properties: BTreeMap::new(),
            service_requests: VecDeque::new(),
            events: crate::event_queue::EventQueue::new(),
        }
    }
}

/// The kinds of a list in order, each as often as it was sent.
fn sorted(kinds: &[NotificationKind]) -> Vec<NotificationKind> {
    let mut kinds = kinds.to_vec();
    kinds.sort_unstable();
    kinds
}

/// Whether the sorted list `longer` is the sorted list `shorter` with one kind more.
fn has_one_more(longer: &[NotificationKind], shorter: &[NotificationKind]) -> bool {
    let same = longer
        .iter()
        .zip(shorter)
        .take_while(|(long, short)| long == short)
        .count();
    longer.len() == shorter.len() + 1 && longer[same + 1..] == shorter[same..]
}
