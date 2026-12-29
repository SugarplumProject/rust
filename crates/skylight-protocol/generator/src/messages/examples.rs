//! The recorded messages of a routine: the values of their fields, and their bytes.

use skylight_idl::definitions::{Origin, Way};
use skylight_idl::value::Value;

use super::Docs;
use crate::context::Context;
use crate::describe::about_length;
use crate::model::{Example, Field, Memory, Vector, VectorMessage, Wire};
use crate::names::FieldNames;
use crate::problem::Problem;
use crate::text::{Paragraph, Text, capitalized, said};
use crate::wire::{bytes_as_code, code, in_words, start_of};

/// The most lines of an example's bytes. The entry in the book has those of a longer one.
const MOST_LINES: usize = 12;
/// How many bytes are on one line.
const ON_A_LINE: usize = 32;

/// Some bytes with a name, and what stands behind them.
struct Row<'a> {
    label: String,
    bytes: &'a [u8],
    note: Text,
}

/// The lines of a block with these bytes.
fn lines(rows: &[Row<'_>]) -> Vec<Text> {
    let widths = rows.iter().map(|row| row.label.chars().count());
    let width = widths.max().unwrap_or_default();
    let mut lines = Vec::new();
    for row in rows {
        let mut words: Vec<_> = row.bytes.chunks(ON_A_LINE).map(in_words).collect();
        if words.is_empty() {
            words.push("no bytes".to_owned());
        }
        let last = words.len() - 1;
        for (index, words) in words.into_iter().enumerate() {
            let label = if index == 0 { &*row.label } else { "" };
            let line = Text::from(format!("{label:width$}  {words}"));
            lines.push(if index == last {
                line + &row.note
            } else {
                line
            });
        }
    }
    lines
}

/// The values of a message with Rust's names of their fields, those of a field that is several in the definitions put together:
/// `point.0` and `point.1` are the parts of `point`.
fn joined(values: Vec<(String, Text)>) -> Vec<Text> {
    let mut whole: Vec<(String, Vec<Text>)> = Vec::new();
    for (name, value) in values {
        let split = name.rsplit_once('.');
        let part = split.and_then(|(field, at)| Some((field, at.parse::<usize>().ok()?)));
        match (part, whole.last_mut()) {
            (Some((field, 0)), _) => whole.push((field.to_owned(), vec![value])),
            (Some((field, at)), Some((last, parts))) if last == field && parts.len() == at => {
                parts.push(value);
            }
            _ => whole.push((name, vec![value])),
        }
    }
    let said = whole.into_iter().map(|(name, mut parts)| {
        let value = if parts.len() == 1 {
            parts.remove(0)
        } else {
            let list = Text::joined(parts, ", ");
            list.reworded(|list| format!("`[{}]`", list.replace('`', "")))
        };
        said!("`", name, "` = ", value)
    });
    said.collect()
}

impl Context<'_> {
    /// What a message or a record is an example of, and where it was recorded.
    pub(crate) fn example_of(
        &self,
        example: &Example,
        home: &str,
        names: &FieldNames,
    ) -> Result<Text, Problem> {
        if example.title.is_empty() {
            return Err(Problem::new("an example has no title"));
        }
        let title = self.text(&example.title, home, names)?;
        let title = title.reworded(capitalized);
        match (example.origin, &example.recording) {
            (Origin::Recorded, Some(recording)) => {
                Ok(said!(title, ", recorded in `", recording, "`"))
            }
            (Origin::Recorded, None) => {
                let message = format!(
                    "the example {} does not say where it was recorded",
                    example.title.as_str()
                );
                Err(Problem::new(message))
            }
            (Origin::Constructed, _) => Ok(said!(title, ", made up")),
        }
    }
}

impl<'c> Docs<'_, 'c> {
    pub(super) fn examples(
        &self,
        name: &str,
        home: &str,
        names: &FieldNames,
    ) -> Result<Vec<Paragraph>, Problem> {
        let routine = self.context.routine(name)?;
        let title = match routine.vectors.len() {
            0 => return Ok(Vec::new()),
            1 => "Example",
            _ => "Examples",
        };
        let mut section = vec![Paragraph::title(title)];
        for vector in &routine.vectors {
            let about = self.context.example_of(&vector.example, home, names)?;
            let mut said = vec![about + "."];
            if let Some(cut) = vector.cut.filter(|cut| cut.value) {
                let text = Text::from("Only the start of its memory was saved.");
                said.push(text.showing(cut.place));
            }
            if let Some(no_reply) = vector.no_reply.filter(|no_reply| no_reply.value) {
                said.push(Text::from("Its reply was not saved.").showing(no_reply.place));
            }
            let (mut items, mut rows) = (Vec::new(), Vec::new());
            for way in Way::ALL {
                if let (Way::Reply, Some(status)) = (way, &vector.status) {
                    let text = format!("- Reply: the status {}.", status.value);
                    items.push(Text::from(text).showing(status.place));
                }
                let message = vector.message(way);
                let Some(bytes) = &message.bytes else {
                    continue;
                };
                rows.push(Row {
                    label: way.to_string(),
                    bytes: bytes.value,
                    note: Text::default().showing(bytes.place),
                });
                let reader = Reader {
                    docs: *self,
                    routine: name,
                    way,
                    names,
                    vector,
                    message,
                };
                let values = reader.values(routine.fields(way), bytes.value, &mut rows)?;
                if !values.is_empty() {
                    let start = format!("- {}: ", capitalized(&way.to_string()));
                    items.push(said!(start, Text::joined(values, ", "), "."));
                }
            }
            if rows.is_empty() {
                let title = vector.example.title.as_str();
                return Err(Problem::new(format!(
                    "{name}: the example {title} has no message"
                )));
            }
            let lines = lines(&rows);
            let is_long = lines.len() > MOST_LINES;
            if is_long {
                let text = Text::from("The entry in the book has its bytes.");
                said.push(lines.iter().fold(text, Text::showing_all));
            }
            section.push(Paragraph::one(Text::joined(said, " ")));
            if !items.is_empty() {
                section.push(Paragraph::Lines(items));
            }
            if !is_long {
                let mut block = vec!["```text".into()];
                block.extend(lines);
                block.push("```".into());
                section.push(Paragraph::Block(block));
            }
        }
        Ok(section)
    }
}

/// Reads the values of one message of an example.
struct Reader<'g, 'c> {
    docs: Docs<'g, 'c>,
    routine: &'g str,
    way: Way,
    names: &'g FieldNames,
    vector: &'g Vector<'c>,
    message: &'g VectorMessage<'c>,
}

impl<'g, 'c> Reader<'g, 'c> {
    fn problem(&self, field: &str, message: &str) -> Problem {
        let title = self.vector.example.title.as_str();
        let (routine, way) = (self.routine, self.way);
        Problem::new(format!(
            "{routine}.{way}.{field}: the example {title} {message}"
        ))
    }

    /// What Rust calls a field.
    fn ours(&self, field: &Field<'_>) -> Vec<String> {
        let names = self.docs.names;
        if let Some(name) = names.called(self.routine, &field.name) {
            vec![name.to_owned()]
        } else if let Some(names) = names.nameless(self.routine, &field.name) {
            names.to_vec()
        } else {
            vec![self.names.of(&field.name)]
        }
    }

    /// Each field with its value. What the definitions don't read is shown as bytes. A size, a count or an offset is only in the
    /// bytes of the message. Memory whose values are here adds its bytes to the rows.
    fn values(
        &self,
        fields: &[Field<'c>],
        data: &[u8],
        rows: &mut Vec<Row<'g>>,
    ) -> Result<Vec<Text>, Problem> {
        let mut values: Vec<(String, Text)> = Vec::new();
        // What only the bytes show goes with the last value.
        let mut hidden = Text::default();
        let mut memory = self.message.memory.iter();
        let is_hidden = |field: &Field<'_>| {
            let mut all = fields.iter();
            all.any(|each| about_length(each, fields).any(|other| other.name == field.name))
        };
        for field in fields {
            let ours = self.ours(field);
            let found = self.message.value(&field.name);
            let held = if field.is_memory() {
                memory.next()
            } else {
                None
            };
            if let Some(held) = held {
                let Memory { bytes, size } = held.value;
                if found.is_some() {
                    let (bytes, cut) = start_of(bytes, size);
                    let note = cut.map_or_else(String::new, |cut| format!(" … ({cut})"));
                    rows.push(Row {
                        label: ours.join("`, `"),
                        bytes,
                        note: Text::from(note).showing(held.place),
                    });
                } else {
                    let value = Text::from(bytes_as_code(bytes, size)).showing(held.place);
                    values.push((ours.join("`, `"), value));
                }
            }
            if is_hidden(field) {
                if let Some(found) = found {
                    hidden = hidden.showing(found.place);
                }
                continue;
            }
            if let Some(found) = found {
                let mut parts = self.parts(field, ours, &found.value)?;
                if let Some((_, last)) = parts.last_mut() {
                    *last = std::mem::take(last).showing(found.place);
                }
                values.extend(parts);
            } else if self.vector.status.is_some() {
                // A refused request has a reply without fields.
            } else if field.wire == Wire::Bytes {
                let value = self.bytes_in_body(field, fields, data)?;
                values.push((ours.join("`, `"), value.into()));
            } else if held.is_none() && !field.is_port() {
                return Err(self.problem(&field.name, "has no value for it"));
            }
        }
        let mut said = joined(values);
        if let Some(last) = said.last_mut() {
            *last = std::mem::take(last).showing_all(&hidden);
        }
        Ok(said)
    }

    /// The value of a field with its name, or the values of the fields that it is in Rust.
    fn parts(
        &self,
        field: &Field<'c>,
        ours: Vec<String>,
        value: &Value,
    ) -> Result<Vec<(String, Text)>, Problem> {
        let members = self.docs.context.members(self.routine, self.way, field)?;
        if members.is_empty() && ours.len() == 1 {
            let value = Text::from(code(Some(field), value)?);
            return Ok(ours.into_iter().map(|ours| (ours, value.clone())).collect());
        }
        let named: Vec<_> = if members.is_empty() {
            ours.into_iter().map(|ours| (ours, field)).collect()
        } else {
            let name = |member: &Field<'_>| {
                let called = self.docs.names.called(self.routine, &member.name);
                called.unwrap_or(&member.name).to_owned()
            };
            members
                .iter()
                .map(|member| (name(member), member))
                .collect()
        };
        let Value::List(values) = value else {
            return Err(self.problem(&field.name, "has one value for several fields"));
        };
        if values.len() != named.len() {
            return Err(self.problem(&field.name, "has another number of values than fields"));
        }
        let parts = named.into_iter().zip(values);
        let parts =
            parts.map(|((name, field), value)| Ok((name, code(Some(field), value)?.into())));
        parts.collect()
    }

    /// The bytes of a field in the body, whose size and place other fields say.
    fn bytes_in_body(
        &self,
        field: &Field<'_>,
        fields: &[Field<'_>],
        data: &[u8],
    ) -> Result<String, Problem> {
        let length = |name: &str| {
            let value = self.message.value(name);
            let length = value.and_then(|value| value.value.as_length());
            length.ok_or_else(|| self.problem(name, "has no value for it"))
        };
        let mut at = usize::try_from(field.at.offset).unwrap_or(usize::MAX);
        for after in &field.at.after {
            let each = usize::try_from(after.each).unwrap_or(usize::MAX);
            let size = each.saturating_mul(length(&after.count)?);
            let size = if after.is_padded {
                size.saturating_add(3) / 4 * 4
            } else {
                size
            };
            at = at.saturating_add(size);
        }
        let of_size = fields
            .iter()
            .find(|other| other.counts == Some(&field.name));
        let of_size = of_size.ok_or_else(|| self.problem(&field.name, "has no size for it"))?;
        let size = length(&of_size.name)?;
        let bytes = data.get(at..).unwrap_or_default();
        Ok(bytes_as_code(&bytes[..size.min(bytes.len())], size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parts_of_a_field_are_one_value() {
        let values = [
            ("point.0", "`1`"),
            ("point.1", "`2`"),
            ("a.1", "`3`"),
            ("b", "`4`"),
        ];
        let values = values.map(|(name, value)| (name.to_owned(), value.into()));
        let said = joined(values.to_vec());
        let said: Vec<_> = said.iter().map(Text::as_str).collect();
        assert_eq!(said, ["`point` = `[1, 2]`", "`a.1` = `3`", "`b` = `4`"]);
    }

    #[test]
    fn the_labels_of_bytes_have_one_width() {
        let row = |label: &str, bytes| Row {
            label: label.to_owned(),
            bytes,
            note: Text::default(),
        };
        let rows = [row("request", &[1; 36]), row("list", &[])];
        let lines = lines(&rows);
        let lines: Vec<_> = lines.iter().map(Text::as_str).collect();
        assert_eq!(lines[1..], ["         01010101", "list     no bytes"]);
    }
}
