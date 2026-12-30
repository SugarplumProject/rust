//! The replies to the requests about hot keys.

use sugarplum_models::HotKeyId;
use sugarplum_skylight_protocol_base::fields::WideBool;

use crate::{HotKeyKind, HotKeyRepresentation, HotKeyTrigger, KeyEquivalent};

pub use crate::_generated::hot_keys::replies::*;

/// What [`GetSymbolicHotKeyValuesAndStates`](super::GetSymbolicHotKeyValuesAndStates) answers for one hot key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotKeyState {
    /// The key it is pressed with.
    pub key: KeyEquivalent,
    /// Whether it is enabled.
    pub enabled: bool,
}

impl GetSymbolicHotKeyRepresentationReply {
    /// How the hot key is pressed.
    #[must_use]
    pub fn new(hot_key: HotKeyId, representation: HotKeyRepresentation) -> Self {
        let HotKeyRepresentation { trigger, flags } = representation;
        let kind = match trigger {
            HotKeyTrigger::Key(_) => HotKeyKind::KEY,
            HotKeyTrigger::MouseButton(_) => HotKeyKind::MOUSE_BUTTON,
            HotKeyTrigger::Modifiers { .. } => HotKeyKind::MODIFIERS,
        };
        Self {
            hot_key,
            words: trigger.words(),
            zeros: [0; 6],
            unknown_76: flags,
            kind,
            is_mouse_button: WideBool(kind == HotKeyKind::MOUSE_BUTTON),
        }
    }
}

impl From<KeyEquivalent> for GetSymbolicHotKeyValueReply {
    fn from(key: KeyEquivalent) -> Self {
        let has_character = key.character != KeyEquivalent::ANY_CHARACTER;
        Self {
            character: has_character.then_some(key.character.into()),
            key: key.key_code,
            modifiers: key.modifiers,
        }
    }
}

/// Each hot key is a place in all four lists.
impl FromIterator<HotKeyState> for GetSymbolicHotKeyValuesAndStatesReply {
    fn from_iter<T: IntoIterator<Item = HotKeyState>>(hot_keys: T) -> Self {
        let mut reply = Self {
            characters: Vec::new(),
            keys: Vec::new(),
            modifiers: Vec::new(),
            states: Vec::new(),
        };
        for HotKeyState { key, enabled } in hot_keys {
            reply.characters.push(key.character.into());
            reply.keys.push(key.key_code);
            reply.modifiers.push(key.modifiers);
            reply.states.push(WideBool(enabled));
        }
        reply
    }
}
