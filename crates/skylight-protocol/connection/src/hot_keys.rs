//! The symbolic hot keys, which are the system's keyboard shortcuts, the hot keys an app asks for itself, and the
//! special keys that one process is told of.

mod replies;
mod requests;

use sugarplum_models::{EventFlags, VirtualKeycode};
use sugarplum_skylight_protocol_base::wire;

pub use crate::_generated::hot_keys::*;
pub use replies::*;
pub use requests::*;

/// What a symbolic hot key is pressed with. The meanings are read from the server's binary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotKeyTrigger {
    /// A key.
    Key(KeyEquivalent),
    /// A mouse button: its three words, which are not understood.
    MouseButton([u32; 3]),
    /// Modifiers alone.
    Modifiers {
        /// Probably those that must be up.
        up: EventFlags,
        /// Probably those that must be down.
        down: EventFlags,
    },
}

impl HotKeyTrigger {
    /// The three words a representation has for it.
    fn words(self) -> [u32; 3] {
        match self {
            Self::Key(key) => [
                key.character.into(),
                key.key_code.0.into(),
                key.modifiers.bits(),
            ],
            Self::MouseButton(words) => words,
            Self::Modifiers { up, down } => [up.bits(), down.bits(), 0],
        }
    }

    /// Its words read as a key's: the character, the key code and the modifiers. They mean that for [`Key`](Self::Key) only,
    /// but [`GetSymbolicHotKeyValuesAndStates`] reads every kind so.
    #[must_use]
    pub fn as_key(self) -> KeyEquivalent {
        let [character, key_code, modifiers] = self.words();
        KeyEquivalent {
            character: character as u16,
            key_code: VirtualKeycode(key_code as u16),
            modifiers: EventFlags::from_bits_retain(modifiers),
        }
    }
}

/// How a symbolic hot key is pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotKeyRepresentation {
    /// What it is pressed with.
    pub trigger: HotKeyTrigger,
    /// A flags word, 8 for `0xa4`. Its meaning is not known.
    pub flags: u32,
}

/// A key and the modifiers it is pressed with, as the hot key routines carry them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEquivalent {
    /// The character the key types, or [`Self::ANY_CHARACTER`]. The stubs read the low half of its word.
    pub character: u16,
    /// The key.
    pub key_code: VirtualKeycode,
    /// The modifiers, or [`Self::ANY_MODIFIERS`].
    pub modifiers: EventFlags,
}

impl KeyEquivalent {
    /// The character of a hot key that only its key code decides.
    pub const ANY_CHARACTER: u16 = 0xffff;
    /// The modifiers of a hot key that is pressed whatever modifiers are held.
    pub const ANY_MODIFIERS: EventFlags = EventFlags::from_bits_retain(u32::MAX);
}

wire!(newtype u64: HotKeyNumber);

impl HotKeyOptions {
    /// Kept by the server and not understood.
    pub const UNDECODED: Self = Self::from_bits_retain(1 << 1);
}

wire!(bitflags Field: HotKeyOptions);

impl SpecialKey {
    /// The last one the server knows; the first is 0.
    pub const LAST: Self = Self(6);
}

wire!(newtype Field: SpecialKey, HotKeyKind, HotKeyMode);

#[cfg(test)]
mod tests {
    use sugarplum_skylight_protocol_base::routine::ReplyMessage;

    use super::*;
    use crate::tests::words;

    /// Control-F4, which Calculator asks for while a menu is open.
    const CONTROL_F4: KeyEquivalent = KeyEquivalent {
        character: KeyEquivalent::ANY_CHARACTER,
        key_code: VirtualKeycode(0x76),
        modifiers: EventFlags::CONTROL,
    };

    #[test]
    fn a_hot_keys_value_is_a_character_a_key_and_modifiers() {
        // The recorded reply for `0x32`: Control-Command-Space.
        let key = KeyEquivalent {
            character: 0x20,
            key_code: VirtualKeycode(0x31),
            modifiers: EventFlags::CONTROL | EventFlags::COMMAND,
        };
        let reply = ReplyMessage::encode(&GetSymbolicHotKeyValueReply::from(key));
        assert_eq!(reply.len(), 48);
        assert_eq!(words(&reply), [0, 0x20, 0x31, 0x14_0000]);
    }

    #[test]
    fn the_whole_reply_of_a_hot_keys_value() {
        let reply = GetSymbolicHotKeyValueReply::from(CONTROL_F4);
        let expected = [0, 48, 0, 0, 0, 29911, 0, 1, 0, 0xffff, 0x76, 0x4_0000];
        assert_eq!(reply.encode(), expected.map(u32::to_le_bytes).concat());
    }

    #[test]
    fn any_hot_keys_words_are_read_as_a_key() {
        assert_eq!(HotKeyTrigger::Key(CONTROL_F4).as_key(), CONTROL_F4);
        // The recorded `0xa4`, whose character is the low half of the modifiers that must be up.
        let modifiers = HotKeyTrigger::Modifiers {
            up: EventFlags::from_bits_retain(0xfffb_ffff),
            down: EventFlags::CONTROL,
        };
        let read = KeyEquivalent {
            character: 0xffff,
            key_code: VirtualKeycode(0),
            modifiers: EventFlags::empty(),
        };
        assert_eq!(modifiers.as_key(), read);
    }

    #[test]
    fn hot_key_values_and_states_are_four_arrays() {
        let hot_keys = [true, false].map(|enabled| HotKeyState {
            key: CONTROL_F4,
            enabled,
        });
        let reply = GetSymbolicHotKeyValuesAndStatesReply::from_iter(hot_keys).encode();
        assert_eq!(reply.len(), 52 + 2 * 16);
        let (control, any) = (0x4_0000, 0xffff);
        assert_eq!(
            words(&reply),
            [0, 2, any, any, 2, 0x76, 0x76, 2, control, control, 2, 1, 0]
        );
        let none = GetSymbolicHotKeyValuesAndStatesReply::from_iter([]);
        assert_eq!(words(&ReplyMessage::encode(&none)), [0; 5]);
    }

    #[test]
    fn a_hot_key_takes_the_modifiers_of_the_stubs_mask() {
        let valid = |modifiers| {
            let modifiers = EventFlags::from_bits_retain(modifiers);
            SetHotKey {
                number: HotKeyNumber(4),
                character: CONTROL_F4.character,
                key: CONTROL_F4.key_code,
                modifiers,
                options: HotKeyOptions::empty(),
            }
            .has_valid_modifiers()
        };
        for modifiers in [0, 0x4_0000, 0xbe_0000, u32::MAX] {
            assert!(valid(modifiers), "{modifiers:#x}");
        }
        // Caps Lock, the Help key's bit and a side's bit.
        for modifiers in [0x1_0000, 0x40_0000, 0x4_0001] {
            assert!(!valid(modifiers), "{modifiers:#x}");
        }
    }
}
