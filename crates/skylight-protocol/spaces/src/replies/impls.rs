//! How a Space's name is cut, and what the routines' replies are made of.

use sugarplum_skylight_protocol_base::formats::plist::PropertyList;
use sugarplum_skylight_protocol_base::replies::ArrayRoutine;

use super::SpaceCopyNameReply;
use crate::requests::{
    CopyManagedDisplaySpaces, CopySpaces, CopySpacesForWindows, CopyWindowsWithOptionsAndTags,
    SpaceCopyManagedShape,
};

// The count is the number of `u32` ids: 0, 1 or 2 in the recorded replies.
impl ArrayRoutine for CopyWindowsWithOptionsAndTags {
    type Array = Vec<u8>;
    const BYTES_PER_COUNT: usize = size_of::<u32>();
}

// The count is the byte length: 36 in the recorded reply.
impl ArrayRoutine for SpaceCopyManagedShape {
    type Array = Vec<u8>;
    const BYTES_PER_COUNT: usize = 1;
}

// The count is the byte length: 214 in 3 of 3 replies.
impl ArrayRoutine for CopyManagedDisplaySpaces {
    type Array = PropertyList;
    const BYTES_PER_COUNT: usize = 1;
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

// The count is the number of `u64` ids: 1 for 8 bytes in 50 of 50 replies.
impl ArrayRoutine for CopySpaces {
    type Array = Vec<u8>;
    const BYTES_PER_COUNT: usize = size_of::<u64>();
}

// The count is the number of `u64` ids: 1 for 8 bytes in 38 of 42 replies, 0 for none in 4.
impl ArrayRoutine for CopySpacesForWindows {
    type Array = Vec<u8>;
    const BYTES_PER_COUNT: usize = size_of::<u64>();
}
