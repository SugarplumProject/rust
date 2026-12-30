//! The key of a hot key, and the check of its modifiers.

use sugarplum_models::EventFlags;

use super::SetHotKey;
use crate::KeyEquivalent;

impl SetHotKey {
    /// The key with its modifiers.
    #[must_use]
    pub const fn key_equivalent(&self) -> KeyEquivalent {
        KeyEquivalent {
            character: self.character,
            key_code: self.key,
            modifiers: self.modifiers,
        }
    }

    /// Whether the modifiers are ones a hot key can have: any at all, or some of Shift, Control, Option, Command, the numeric
    /// pad and Fn (`and ecx, 0xbe0000` in `__XSetHotKey`).
    #[must_use]
    pub const fn has_valid_modifiers(&self) -> bool {
        const ALLOWED: EventFlags = EventFlags::SHIFT
            .union(EventFlags::CONTROL)
            .union(EventFlags::OPTION)
            .union(EventFlags::COMMAND)
            .union(EventFlags::NUMERIC_PAD)
            .union(EventFlags::FN);
        let modifiers = self.modifiers;
        modifiers.bits() == KeyEquivalent::ANY_MODIFIERS.bits() || ALLOWED.contains(modifiers)
    }
}
