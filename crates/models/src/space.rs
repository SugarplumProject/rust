//! Spaces values.

use crate::id::newtype;

include!(concat!(env!("OUT_DIR"), "/generated/SpaceType.rs"));

impl SpaceType {
    /// Whether it is a type that this server knows. 1 is none: nobody knows what it means.
    #[must_use]
    pub const fn is_known(self) -> bool {
        matches!(
            self,
            Self::USER | Self::SYSTEM | Self::CONNECTION | Self::FULL_SCREEN
        )
    }
}

include!(concat!(env!("OUT_DIR"), "/generated/SpaceMask.rs"));

impl SpaceMask {
    /// Every Space.
    pub const ALL: Self = Self::CURRENT
        .union(Self::OTHERS)
        .union(Self::USER)
        .union(Self::CONNECTION);

    /// Whether the mask selects Spaces that belong to a connection.
    #[must_use]
    pub const fn selects_connection_spaces(self) -> bool {
        self.contains(Self::CONNECTION)
    }

    /// Whether the mask selects the other Spaces: always, except when it asks for those of a connection alone. Apple's
    /// server selects no Space at all for a mask that names neither group.
    #[must_use]
    pub const fn selects_other_spaces(self) -> bool {
        self.contains(Self::USER) || !self.selects_connection_spaces()
    }
}

impl From<u32> for SpaceMask {
    fn from(bits: u32) -> Self {
        Self::from_bits_retain(bits)
    }
}

impl From<SpaceMask> for u32 {
    fn from(mask: SpaceMask) -> Self {
        mask.bits()
    }
}
