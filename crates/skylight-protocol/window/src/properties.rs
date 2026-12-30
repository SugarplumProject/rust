//! The tags and the named properties of a window.

use sugarplum_skylight_protocol_base::body::{BodyReader, Codec, OutOfLine};
use sugarplum_skylight_protocol_base::formats::plist::{PropertyList, Value};
use sugarplum_skylight_protocol_base::layout::Shape;
use sugarplum_skylight_protocol_base::message::{MessageBuilder, MigError};

pub use crate::_generated::properties::{replies::*, requests::*};

/// A value of a window property: what the recordings carry (a binary plist with one object).
#[derive(Clone, Debug, PartialEq)]
pub enum PropertyValue {
    /// A boolean.
    Bool(bool),
    /// A number.
    Real(f64),
    /// A string.
    String(String),
    /// Anything else, as sent.
    Other(PropertyList),
}

impl PropertyValue {
    /// The value of a property list. A root object that is a boolean, an integer, a real or a string is decoded (an integer
    /// becomes a number); any other object, and a list that does not [read](PropertyList::read), is [`PropertyValue::Other`].
    #[must_use]
    pub fn from_plist(plist: PropertyList) -> Self {
        match plist.read() {
            Some(Value::Boolean(flag)) => Self::Bool(flag),
            // `FadeDuration` arrives as an integer when it is whole; it is a number all the same.
            Some(Value::Integer(number)) => match (number.as_signed(), number.as_unsigned()) {
                (Some(number), _) => Self::Real(number as f64),
                (None, Some(number)) => Self::Real(number as f64),
                (None, None) => Self::Other(plist),
            },
            Some(Value::Real(number)) => Self::Real(number),
            Some(Value::String(text)) => Self::String(text),
            _ => Self::Other(plist),
        }
    }

    /// The value as a property list (`Other` as the one it holds).
    #[must_use]
    pub fn to_plist(&self) -> PropertyList {
        match self {
            Self::Other(plist) => plist.clone(),
            Self::Bool(flag) => PropertyList::write(&Value::Boolean(*flag)),
            Self::String(text) => PropertyList::write(&Value::String(text.clone())),
            Self::Real(real) => PropertyList::write(&Value::Real(*real)),
        }
    }
}

impl Codec<PropertyValue> for OutOfLine {
    const SHAPE: Shape = <Self as Codec<PropertyList>>::SHAPE;
    fn read(body: &mut BodyReader<'_>) -> Result<PropertyValue, MigError> {
        <Self as Codec<PropertyList>>::read(body).map(PropertyValue::from_plist)
    }
    fn write(value: &PropertyValue, message: MessageBuilder) -> MessageBuilder {
        <Self as Codec<PropertyList>>::write(&value.to_plist(), message)
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{WindowId, WindowTags};
    use sugarplum_skylight_protocol_base::message::Message;
    use sugarplum_skylight_protocol_base::routine::RequestMessage;
    use zerocopy::little_endian::U32;

    use super::*;

    /// A one-object binary plist built by hand around `object`, independent of the writer.
    fn one_object(object: &[u8]) -> PropertyList {
        let mut plist = b"bplist00".to_vec();
        plist.extend_from_slice(object);
        let table = plist.len() as u64;
        plist.push(8);
        plist.extend_from_slice(&[0; 6]);
        plist.extend_from_slice(&[1, 1]);
        plist.extend_from_slice(&1u64.to_be_bytes());
        plist.extend_from_slice(&0u64.to_be_bytes());
        plist.extend_from_slice(&table.to_be_bytes());
        plist.into()
    }

    #[test]
    fn plist_values_decode_booleans_reals_and_both_string_kinds() {
        let object = |bytes: &[u8]| PropertyValue::from_plist(one_object(bytes));
        assert_eq!(object(&[0x09]), PropertyValue::Bool(true));
        assert_eq!(object(&[0x08]), PropertyValue::Bool(false));
        assert_eq!(
            object(&[0x53, b'a', b'b', b'c']),
            PropertyValue::String("abc".into())
        );
        assert_eq!(
            object(&[0x62, 0x00, 0x41, 0x00, 0x42]),
            PropertyValue::String("AB".into())
        );
        let mut real = vec![0x23];
        real.extend_from_slice(&0.236_f64.to_be_bytes());
        assert_eq!(object(&real), PropertyValue::Real(0.236));
        assert_eq!(object(&[0x10, 0x07]), PropertyValue::Real(7.0));
        let negative = [&[0x13][..], &(-7i64).to_be_bytes()].concat();
        assert_eq!(object(&negative), PropertyValue::Real(-7.0));
        // Past `i64::MAX`, which takes a 16-byte integer.
        let unsigned = [&[0x14][..], &(1i128 << 63).to_be_bytes()].concat();
        assert_eq!(object(&unsigned), PropertyValue::Real(2f64.powi(63)));
        // Not a plist, or an object that is not decoded: kept as bytes.
        assert_eq!(
            PropertyValue::from_plist(PropertyList::from_static(b"nope")),
            PropertyValue::Other(PropertyList::from_static(b"nope"))
        );
        assert!(matches!(object(&[0xa0]), PropertyValue::Other(_)));
    }

    #[test]
    fn a_tag_list_sends_the_low_64_tags_low_word_first() {
        let mut tags = WindowTags::from_bits_retain(0x2000_0000_0040);
        tags.insert(WindowTags::bit(64));
        let request = SetWindowListTags {
            windows: vec![WindowId(7)],
            tags,
            clear: true,
        };
        let bytes = request.encode();
        let message = Message::parse(&bytes).unwrap();
        // After the NDR record: the count, the window, the two tag words and the flag.
        let words: [U32; 5] = BodyReader::new(&message).unwrap().fixed().unwrap();
        assert_eq!(words, [1, 7, 0x40, 0x2000, 1]);
        assert_eq!(
            SetWindowListTags::decode(&message).unwrap().tags,
            WindowTags::from_bits_retain(0x2000_0000_0040)
        );
    }
}
