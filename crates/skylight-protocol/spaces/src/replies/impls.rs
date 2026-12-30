//! How a Space's name is cut.

use super::SpaceCopyNameReply;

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
