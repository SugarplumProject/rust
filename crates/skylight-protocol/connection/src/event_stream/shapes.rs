//! What the values of each field of an event are on the wire, for the tests of every crate that makes or reads events.

mod generated {
    include!(concat!(
        env!("OUT_DIR"),
        "/event_stream/shapes/generated.rs"
    ));
}

use super::{FieldId, FieldValue, StreamRecord};
use generated::SHAPES;

/// The type of a field's values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wire {
    Wide,
    Bytes,
    Int,
    Float,
}

/// Decode a stream whose events only have fields of the definitions, each with the values that it has there.
///
/// # Panics
///
/// Panics, which fails the test, if the stream does not decode or an event has another field, or one with other values.
#[must_use]
pub fn decode_stream(bytes: &[u8]) -> Vec<StreamRecord> {
    let records = StreamRecord::decode_stream(bytes)
        .unwrap_or_else(|error| panic!("the stream does not decode: {error}"));
    for event in records.iter().filter_map(StreamRecord::as_event) {
        for field in &event.fields {
            let id = field.id;
            let (_, wire, count) = SHAPES
                .iter()
                .find(|(known, ..)| *known == id)
                .unwrap_or_else(|| panic!("the definitions have no field {id}"));
            let sent = match field.value {
                FieldValue::Wide(_) => Wire::Wide,
                FieldValue::Bytes(_) => Wire::Bytes,
                FieldValue::Int(_) => Wire::Int,
                FieldValue::Float(_) => Wire::Float,
            };
            assert_eq!(sent, *wire, "the type of field {id}");
            if let Some(count) = count {
                assert_eq!(field.value.len(), *count, "the values of field {id}");
            }
        }
    }
    records
}

#[cfg(test)]
mod tests {
    use super::super::EventRecord;
    use super::*;

    fn check(id: FieldId, value: FieldValue) {
        let mut event = EventRecord::new();
        event.push(id, value);
        let _ = decode_stream(&StreamRecord::Event(event).encode().unwrap());
    }

    #[test]
    fn fields_with_the_values_of_their_definition_pass() {
        check(FieldId::TYPE, FieldValue::Int(vec![1]));
        check(FieldId::LOCATION, FieldValue::Float(vec![1.0, 2.0]));
        // The number of these is not fixed.
        check(FieldId::KEY_TEXT, FieldValue::Int(vec![]));
        check(FieldId::DEVICE_EVENT, FieldValue::Bytes(vec![0; 9]));
    }

    #[test]
    #[should_panic(expected = "the definitions have no field 200")]
    fn a_field_without_a_definition_fails() {
        check(FieldId(200), FieldValue::Int(vec![1]));
    }

    #[test]
    #[should_panic(expected = "the type of field 58")]
    fn a_field_of_another_type_fails() {
        check(FieldId::TIMESTAMP, FieldValue::Int(vec![1]));
    }

    #[test]
    #[should_panic(expected = "the values of field 39")]
    fn a_field_with_too_few_values_fails() {
        check(FieldId::RECEIVER_PSN, FieldValue::Int(vec![1]));
    }
}
