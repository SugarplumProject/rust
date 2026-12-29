//! Sizes, places, bytes and values in the words of the documentation.

use skylight_idl::ast::NoneValue;
use skylight_idl::definitions::Bytes;
use skylight_idl::layout::{OnWire, number_size};
use skylight_idl::value::Value;
use skylight_idl::words::{Limit, NumberType, PlainType, Word};

use crate::model::{At, Field, Seen, SeenValues, Size, Wire};
use crate::problem::Problem;
use crate::text::{Text, listing, number_word, said};

/// How many items of a list in an example are shown.
const MOST_ITEMS: usize = 12;
/// How many recorded sizes of a message are named, before only the least and the most are.
const MOST_SIZES: usize = 6;
/// Of bytes that nothing here reads: how many are shown whole, and else how many of them.
const MOST_BYTES: usize = 64;
const FIRST_BYTES: usize = 32;

/// A value as a reader wants it, without the marks of code.
pub(crate) fn shown(value: &Value, in_hex: bool) -> String {
    match value {
        Value::Integer(number) if in_hex && *number != 0 || *number >= 1 << 31 => {
            let sign = if *number < 0 { "-" } else { "" };
            format!("{sign}{:#x}", number.unsigned_abs())
        }
        Value::Integer(number) => number.to_string(),
        // As an `f64` it has digits that nobody would write.
        Value::Float(number) if *number > 3.4028e38 && *number < 3.4029e38 => "f32::MAX".to_owned(),
        Value::Float(_) => {
            let text = value.to_string();
            text.strip_suffix(".0").unwrap_or(&text).to_owned()
        }
        Value::Text(text) if text.is_empty() => "\"\"".to_owned(),
        Value::Text(text) => text.clone(),
        Value::List(values) => {
            let first = values.iter().take(MOST_ITEMS);
            let mut items: Vec<_> = first.map(|value| shown(value, in_hex)).collect();
            if values.len() > MOST_ITEMS {
                items.push("…".to_owned());
            }
            format!("[{}]", items.join(", "))
        }
    }
}

/// A value of a field as code, or in the words of the definitions, such as those for a region. Not every value has a field.
pub(crate) fn code(field: Option<&Field<'_>>, value: &Value) -> Result<String, Problem> {
    let is_words = match value {
        Value::Text(_) => true,
        // An infinite one is a word too.
        Value::Float(number) => !number.is_finite(),
        Value::Integer(_) | Value::List(_) => false,
    };
    if let (Some(field), Value::Text(text)) = (field, value)
        && field.kind == PlainType::Bytes.word()
    {
        let Some(Bytes(bytes)) = Bytes::from_hex(text) else {
            let message = format!("`{}` has the value `{text}`, which is no bytes", field.name);
            return Err(Problem::new(message));
        };
        return Ok(bytes_as_code(&bytes, bytes.len()));
    }
    let said = shown(value, field.is_some_and(|field| field.is_hex));
    let is_text = field.is_some_and(|field| field.wire == Wire::Text);
    Ok(if is_words && !is_text {
        said
    } else {
        format!("`{said}`")
    })
}

/// Bytes in hexadecimal, with a space after each 4.
pub(crate) fn in_words(data: &[u8]) -> String {
    let words = data.chunks(4).map(|word| Bytes(word.to_vec()).to_string());
    words.collect::<Vec<_>>().join(" ")
}

/// The bytes to show of data that has this size, of which maybe only the start was saved, and what to say about them.
pub(crate) fn start_of(data: &[u8], size: usize) -> (&[u8], Option<String>) {
    let shown = if data.len() <= MOST_BYTES {
        data
    } else {
        &data[..FIRST_BYTES]
    };
    if shown.len() == size {
        (shown, None)
    } else {
        let about = format!("the first {} of {size} bytes", shown.len());
        (shown, Some(about))
    }
}

/// Bytes that the definitions don't read, as the value of a field.
pub(crate) fn bytes_as_code(data: &[u8], size: usize) -> String {
    if size == 0 {
        return "no bytes".to_owned();
    }
    let (shown, cut) = start_of(data, size);
    let words = in_words(shown);
    match cut {
        Some(cut) => format!("`{words} …` ({cut})"),
        None => format!("`{words}`"),
    }
}

/// The size of a message.
pub(crate) fn in_bytes(size: Size) -> String {
    let Size { least, most } = size;
    if least == most {
        format!("{least} bytes")
    } else {
        format!("{least} to {most} bytes")
    }
}

/// The sizes that were recorded of a message, as they go on after [`in_bytes`].
pub(crate) fn recorded_sizes(sizes: &[u64]) -> String {
    let (Some(least), Some(most)) = (sizes.first(), sizes.last()) else {
        return String::new();
    };
    if sizes.len() > MOST_SIZES {
        return format!(", {least} to {most} in the recordings");
    }
    let sizes: Vec<_> = sizes.iter().map(ToString::to_string).collect();
    format!(", {} in the recordings", listing(&sizes, "and"))
}

/// Counts of the samples in each recording. The sum is first if there are several.
pub(crate) fn by_recording(counts: &[(&str, u64)]) -> String {
    let each = counts
        .iter()
        .map(|(name, number)| format!("{number} in `{name}`"));
    let each = each.collect::<Vec<_>>().join(", ");
    if counts.len() == 1 {
        return each;
    }
    let sum = counts
        .iter()
        .fold(0, |sum: u64, (_, count)| sum.saturating_add(*count));
    format!("{sum}: {each}")
}

/// The values that a field had in the recordings, as sentences, or nothing.
pub(crate) fn seen(field: &Field<'_>) -> Result<Text, Problem> {
    let Some(Seen {
        values,
        at_least,
        not_saved,
    }) = &field.seen
    else {
        return Ok(Text::default());
    };
    let said = match &values.value {
        SeenValues::Distinct(number) => {
            let at_least = if at_least.is_some() { "at least " } else { "" };
            format!("{at_least}{number} different values")
        }
        SeenValues::Each(all) => {
            let mut each = Vec::new();
            for (value, count) in all {
                each.push((code(Some(field), value)?, *count));
            }
            match &each[..] {
                [(only, count)] if *count > 1 && not_saved.is_none() => format!("always {only}"),
                _ => {
                    let each = each.iter().map(|(value, count)| match count {
                        1 => format!("{value} (once)"),
                        _ => format!("{value} ({count} times)"),
                    });
                    each.collect::<Vec<_>>().join(", ")
                }
            }
        }
    };
    let mut sentences = Vec::new();
    let has_values = !said.is_empty();
    if has_values {
        let mut said = said!("Seen: ", said, ".").showing(values.place);
        if let Some(place) = at_least {
            said = said.showing(*place);
        }
        sentences.push(said);
    }
    if let Some(missing) = not_saved {
        let number = missing.value;
        let samples = if number > 1 { "samples" } else { "sample" };
        let said = Text::from(format!("The memory of {number} {samples} was not saved."));
        let said = said.showing(missing.place);
        // It also says why there are no values.
        sentences.push(if has_values {
            said
        } else {
            said.showing(values.place)
        });
    }
    Ok(Text::sentences(sentences))
}

/// The value of a field that means that there is none, and what number it is.
fn value_of_none(field: &Field<'_>) -> Option<(Value, NumberType)> {
    let none = field.none?.value;
    let Wire::Numbers(OnWire::One(number)) = field.wire else {
        return None;
    };
    let of = |least: i128, most: i128| match none {
        NoneValue::Integer(integer) => Value::Integer(integer.value),
        NoneValue::Limit(Limit::Min) => Value::Integer(least),
        NoneValue::Limit(Limit::Max) => Value::Integer(most),
    };
    let of_float = |most: f64| match none {
        NoneValue::Integer(integer) => Value::Float(integer.value as f64),
        NoneValue::Limit(Limit::Min) => Value::Float(-most),
        NoneValue::Limit(Limit::Max) => Value::Float(most),
    };
    let value = match number {
        NumberType::U8 => of(0, u8::MAX.into()),
        NumberType::U16 => of(0, u16::MAX.into()),
        NumberType::U32 => of(0, u32::MAX.into()),
        NumberType::U64 => of(0, u64::MAX.into()),
        NumberType::I32 => of(i32::MIN.into(), i32::MAX.into()),
        NumberType::I64 => of(i64::MIN.into(), i64::MAX.into()),
        NumberType::F32 => of_float(f32::MAX.into()),
        NumberType::F64 => of_float(f64::MAX),
    };
    Some((value, number))
}

/// The bits of the number that means that there is none, as a codec takes them.
pub(crate) fn bits_of_none(field: &Field<'_>) -> Option<String> {
    let (value, number) = value_of_none(field)?;
    let bits = match value {
        Value::Integer(integer) => {
            let all = u64::MAX >> (64 - 8 * number_size(number));
            u64::try_from(integer & i128::from(all)).ok()?
        }
        Value::Float(float) if number == NumberType::F32 => (float as f32).to_bits().into(),
        Value::Float(float) => float.to_bits(),
        Value::Text(_) | Value::List(_) => return None,
    };
    Some(if bits < 10 {
        bits.to_string()
    } else {
        format!("{bits:#x}")
    })
}

/// Which value of a field means that there is none, as a sentence, or nothing.
pub(crate) fn none_of(field: &Field<'_>) -> Result<Text, Problem> {
    let Some(none) = field.none else {
        return Ok(Text::default());
    };
    let (value, _) = value_of_none(field).ok_or_else(|| {
        let message = format!("`{}` has a `none`, and is not one number", field.name);
        Problem::new(message)
    })?;
    let said = format!("{} means that there is none.", code(Some(field), &value)?);
    Ok(Text::from(said).showing(none.place))
}

/// Whether a field in the body is memory with a definition, and not only bytes.
pub(crate) fn is_blob(field: &Field<'_>) -> bool {
    field.wire == Wire::Bytes && field.kind != PlainType::Bytes.word()
}

/// Where a field of a message is, as it goes on after a name or starts a sentence.
pub(crate) fn place(at: &At) -> String {
    let mut said = format!("at {}", at.offset);
    for after in &at.after {
        said += " plus ";
        if after.each > 1 {
            said += &format!("{} × ", after.each);
        }
        said += &format!("`{}`", after.count);
        if after.is_padded {
            said += " padded to 4";
        }
    }
    said
}

/// What a field is on the wire.
pub(crate) fn on_wire(field: &Field<'_>) -> Result<String, Problem> {
    if field.is_memory() {
        let array = if field.is_list { " with an array" } else { "" };
        return Ok(format!("the descriptor of memory{array}"));
    }
    if field.wire == Wire::Unknown {
        let message = format!(
            "`{}` has the type `{}`, and nothing here knows what that is on the wire",
            field.name,
            field.type_in_words()
        );
        return Err(Problem::new(message));
    }
    Ok(wire_in_words(&field.wire, field.times, field.is_list))
}

/// What something is on the wire. `times` is how many there are, unless the type has several numbers itself.
pub(crate) fn wire_in_words(wire: &Wire, times: Option<u64>, is_list: bool) -> String {
    let word = |word: &str| {
        if is_list {
            format!("an array of {word} each")
        } else {
            word.to_owned()
        }
    };
    let (number, count) = match wire {
        Wire::Port(right) => return format!("a port descriptor (`{right}`)"),
        Wire::Memory => return "the descriptor of memory".to_owned(),
        Wire::Text => return "a text that ends with a NUL".to_owned(),
        Wire::Bytes | Wire::Unknown => return word("bytes"),
        Wire::Word(words) => return word(words),
        Wire::Numbers(numbers @ OnWire::Bytes(_)) => return word(&numbers.to_string()),
        Wire::Numbers(OnWire::One(number)) => (number, times.unwrap_or(1)),
        Wire::Numbers(OnWire::Several(number, count)) => (number, *count),
    };
    let several = format!("{} `{number}`", number_word(count));
    match (is_list, count) {
        (true, 1) => format!("an array of `{number}`"),
        (true, _) => format!("an array of {several} each"),
        (false, 1) if number.word().starts_with(['i', 'f']) => format!("an `{number}`"),
        (false, 1) => format!("a `{number}`"),
        (false, _) => several,
    }
}

/// Whether this is the word for a number, which Rust has too.
pub(crate) fn is_number(kind: &str) -> bool {
    NumberType::from_word(kind).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_written_for_a_reader() {
        let list = |length| Value::List((0..length).map(|_| Value::Integer(1)).collect());
        for (value, in_hex, wanted) in [
            (Value::Integer(16), false, "16"),
            (Value::Integer(16), true, "0x10"),
            (Value::Integer(0), true, "0"),
            (Value::Integer(-5), true, "-0x5"),
            (Value::Integer(-5), false, "-5"),
            (Value::Integer(1 << 31), false, "0x80000000"),
            (Value::Float(1.0), false, "1"),
            (Value::Float(0.5), true, "0.5"),
            (Value::Float(f32::MAX.into()), false, "f32::MAX"),
            (Value::Float(f64::INFINITY), false, "inf"),
            (Value::Text(String::new()), false, "\"\""),
            (list(2), false, "[1, 1]"),
            (list(13), false, "[1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, …]"),
        ] {
            assert_eq!(shown(&value, in_hex), wanted);
        }
    }

    #[test]
    fn long_bytes_are_cut() {
        assert_eq!(bytes_as_code(&[], 0), "no bytes");
        assert_eq!(bytes_as_code(&[1, 2, 3, 4, 5], 5), "`01020304 05`");
        assert_eq!(
            bytes_as_code(&[1, 2], 100),
            "`0102 …` (the first 2 of 100 bytes)"
        );
        let long = bytes_as_code(&[0; 65], 65);
        assert!(long.ends_with("…` (the first 32 of 65 bytes)"), "{long}");
    }

    #[test]
    fn a_wire_type_has_an_article_or_a_number() {
        let one = Wire::Numbers(OnWire::One(NumberType::U32));
        let four = Wire::Numbers(OnWire::Several(NumberType::F32, 4));
        let mixed = Wire::Numbers(OnWire::Bytes(12));
        for (wire, times, is_list, wanted) in [
            (&one, None, false, "a `u32`"),
            (&one, Some(5), false, "5 `u32`"),
            (&one, None, true, "an array of `u32`"),
            (&four, None, false, "four `f32`"),
            (&four, None, true, "an array of four `f32` each"),
            (&mixed, None, false, "12 bytes"),
            (&mixed, None, true, "an array of 12 bytes each"),
            (&Wire::Word("bplist00".to_owned()), None, false, "bplist00"),
        ] {
            assert_eq!(wire_in_words(wire, times, is_list), wanted);
        }
        let signed = Wire::Numbers(OnWire::One(NumberType::I32));
        assert_eq!(wire_in_words(&signed, None, false), "an `i32`");
    }

    #[test]
    fn sizes_and_counts_are_said_in_short() {
        assert_eq!(recorded_sizes(&[]), "");
        assert_eq!(recorded_sizes(&[60, 64]), ", 60 and 64 in the recordings");
        assert_eq!(
            recorded_sizes(&[1, 2, 3, 4, 5, 6, 7]),
            ", 1 to 7 in the recordings"
        );
        assert_eq!(by_recording(&[("one", 7)]), "7 in `one`");
        assert_eq!(
            by_recording(&[("one", 7), ("two", 1)]),
            "8: 7 in `one`, 1 in `two`"
        );
    }
}
