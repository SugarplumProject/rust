//! The replies to the requests about Spaces and managed displays.

use sugarplum_models::{DisplayUuid, SpaceId, SpaceType, SpaceUuid};
use sugarplum_skylight_protocol_base::formats::plist::{Dictionary, PropertyList, Value};

pub use crate::_generated::replies::*;

/// A Space as [`managed_displays`] describes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ManagedSpace {
    /// The Space.
    pub id: SpaceId,
    /// Its type.
    pub kind: SpaceType,
    /// Its UUID, which the first user Space does not have.
    pub uuid: Option<SpaceUuid>,
}

impl SpaceCopyNameReply {
    /// The reply with this name. One that is too long for the server's buffer is cut after a whole character.
    #[must_use]
    pub fn new(name: &str) -> Self {
        let end = name.floor_char_boundary(Self::MAX_NAME - 1);
        Self {
            name: name[..end].into(),
        }
    }
}

/// The reply plist of [`CopyManagedDisplaySpaces`](crate::CopyManagedDisplaySpaces): one display with the Space it
/// shows and the Spaces it can switch to. The keys and types are the recording's; a dictionary has no order a reader may
/// rely on.
#[must_use]
pub fn managed_displays(
    display: DisplayUuid,
    current: ManagedSpace,
    spaces: &[ManagedSpace],
) -> PropertyList {
    let dictionary = |entries: Vec<(&str, Value)>| -> Value {
        Value::from(entries.into_iter().collect::<Dictionary>())
    };
    let space = |space: &ManagedSpace| {
        let uuid = space.uuid.map(|uuid| uuid.to_string());
        dictionary(vec![
            ("id64", Value::from(space.id.0)),
            ("ManagedSpaceID", Value::from(space.id.0)),
            // The number of the workspace the Space is made of, which is the Space's own in every sample.
            ("wsid", Value::from(space.id.0)),
            ("type", Value::from(i32::from(space.kind))),
            ("uuid", Value::from(uuid.unwrap_or_default())),
        ])
    };
    let display = dictionary(vec![
        ("Current Space", space(&current)),
        (
            "Spaces",
            Value::from(spaces.iter().map(space).collect::<Vec<_>>()),
        ),
        ("Display Identifier", Value::from(display.to_string())),
    ]);
    PropertyList::write(&Value::from(vec![display]))
}
