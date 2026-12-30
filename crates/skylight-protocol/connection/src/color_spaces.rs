//! The color spaces that clients register, and the recorded ones.

mod replies;

use derive_more::{AsRef, From};
use sugarplum_skylight_protocol_base::formats::plist::PropertyList;

pub use crate::_generated::color_spaces::requests::*;
pub use replies::*;

/// A color space as CoreGraphics serializes it: a property list whose root is the bytes of an ICC profile or the name of a
/// color space. Two are equal if their bytes are.
#[derive(Clone, Debug, PartialEq, Eq, From, AsRef)]
#[from(PropertyList, Vec<u8>)]
#[as_ref([u8])]
pub struct SerializedColorSpace(PropertyList);

impl SerializedColorSpace {
    /// How many bytes it has.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.0.len()
    }

    /// Whether it is a property list that [reads](PropertyList::read). What the root is, is not looked at.
    #[must_use]
    pub fn is_readable(&self) -> bool {
        self.0.read().is_some()
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_skylight_protocol_base::message::Message;
    use sugarplum_skylight_protocol_base::routine::RequestMessage;

    use super::*;

    #[test]
    fn bytes_that_do_not_read_are_carried_unchanged() {
        for bytes in [&b""[..], b"nope", b"bplist00 nothing"] {
            let plist = PropertyList::from(bytes.to_vec());
            assert_eq!(plist.read(), None);
            let request = RegisterColorSpace {
                plist: plist.into(),
            };
            let payload = request.encode();
            let message = Message::parse(&payload).unwrap();
            assert_eq!(message.region(0), Some(bytes));
            let decoded = RegisterColorSpace::decode(&message).unwrap();
            assert_eq!(decoded, request);
            assert_eq!(decoded.plist.as_ref(), bytes);
        }
    }
}
