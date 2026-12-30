//! The routines.

use skylight_idl::ast::{self, Answer, FieldType, RoutineBlock};
use skylight_idl::decode::{Descriptor, ReadMessage, read_vector};
use skylight_idl::definitions::{Bytes, Origin, Vector as Written, Way};
use skylight_idl::layout::{ItemType, Layouts, Message as Layout, Misfit, Part, PartField, Role};
use skylight_idl::source::Span;
use skylight_idl::value::Value;
use skylight_idl::words::{AttributeWord, Evidence, NumberType, PortName, Word};

use super::field::{After, OF_A_FIELD, Typed};
use super::places::Site;
use super::{At, Field, Meaning, Notes, Said, Seen, Wire, misfit, values};
use crate::problem::Problem;
use crate::text::{Place, Text};

/// A message and what comes back.
#[derive(Debug)]
pub(crate) struct Routine<'a> {
    pub(crate) id: i128,
    /// The function of SkyLight that sends it, if that is not called like the routine.
    pub(crate) client: Option<Text>,
    pub(crate) ports: Vec<PortName>,
    pub(crate) summary: Text,
    pub(crate) summary_evidence: Option<Said<Evidence>>,
    /// How we know that there is no reply, if there is none.
    pub(crate) one_way_evidence: Option<Said<Evidence>>,
    /// How many requests each recording has, or `None` if nobody counted them.
    pub(crate) samples: Option<ByRecording<'a>>,
    pub(crate) request: Option<Message<'a>>,
    /// It is `None` if there is no reply.
    pub(crate) reply: Option<Message<'a>>,
    pub(crate) errors: Vec<ErrorStatus<'a>>,
    pub(crate) vectors: Vec<Vector<'a>>,
    pub(crate) notes: Notes,
}

/// Counts of the samples in each recording.
pub(crate) type ByRecording<'a> = Vec<(&'a str, u64)>;

/// A request or a reply.
#[derive(Debug)]
pub(crate) struct Message<'a> {
    pub(crate) size: Size,
    /// The sizes that were recorded, if it can have several.
    pub(crate) recorded_sizes: Vec<u64>,
    pub(crate) fields: Vec<Field<'a>>,
}

/// How many bytes a message has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Size {
    pub(crate) least: u64,
    pub(crate) most: u64,
}

/// A status that says what went wrong.
#[derive(Debug)]
pub(crate) struct ErrorStatus<'a> {
    pub(crate) code: i128,
    pub(crate) when: Text,
    pub(crate) evidence: Said<Evidence>,
    /// How many requests got it.
    pub(crate) refused: ByRecording<'a>,
}

/// Where an example comes from.
#[derive(Debug)]
pub(crate) struct Example {
    pub(crate) title: Text,
    pub(crate) recording: Option<Text>,
    pub(crate) origin: Origin,
}

/// An example of a routine.
#[derive(Debug)]
pub(crate) struct Vector<'a> {
    pub(crate) example: Example,
    /// The status of a request that was refused.
    pub(crate) status: Option<Said<i128>>,
    /// Whether only the start of its memory was saved.
    pub(crate) cut: Option<Said<bool>>,
    /// Whether its reply was not saved.
    pub(crate) no_reply: Option<Said<bool>>,
    pub(crate) request: VectorMessage<'a>,
    pub(crate) reply: VectorMessage<'a>,
}

/// One message of an example.
#[derive(Debug)]
pub(crate) struct VectorMessage<'a> {
    pub(crate) bytes: Option<Said<&'a [u8]>>,
    pub(crate) memory: Vec<Said<Memory<'a>>>,
    /// What the bytes say, by the name of the field.
    pub(crate) values: Vec<(String, Said<Value>)>,
}

/// Memory that comes with a message.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Memory<'a> {
    /// What was saved of it.
    pub(crate) bytes: &'a [u8],
    /// How many bytes it had, as its descriptor says.
    pub(crate) size: usize,
}

impl VectorMessage<'_> {
    pub(crate) fn value(&self, field: &str) -> Option<&Said<Value>> {
        let mut values = self.values.iter();
        values.find_map(|(name, value)| (name == field).then_some(value))
    }
}

impl<'a> Routine<'a> {
    pub(super) fn new(
        layouts: &Layouts<'a>,
        routine: &'a ast::Routine,
        site: &mut Site<'a, '_>,
    ) -> Result<Self, Problem> {
        let ast::Routine {
            front,
            name,
            id,
            ports,
            answer,
            blocks,
        } = routine;
        site.only(front, &[AttributeWord::Client])?;
        let one_way = match answer.as_ref().map(|answer| (answer.value, answer.span)) {
            // Both are clear from the reply, which has no fields or is not there.
            None | Some((Answer::Status, _)) => None,
            Some((Answer::None(evidence), span)) => evidence.map(|evidence| (evidence, span)),
        };
        let definitions = layouts.definitions;
        let is_counted = definitions.counted(&name.value).next().is_some();
        let mut errors = Vec::new();
        for block in values(blocks.as_ref()) {
            match block {
                RoutineBlock::Errors(_, list) => errors.extend(list.values()),
                // `Message::new` reads the first two from their layout, and `Notes::new` the others.
                RoutineBlock::Request(..) | RoutineBlock::Reply(..) | RoutineBlock::Common(..) => {}
            }
        }
        let mut statuses = Vec::new();
        for (index, error) in errors.into_iter().enumerate() {
            let mut site = site.at(format_args!("errors.{index}"));
            let ast::ErrorStatus { front, code } = error;
            // `in_recordings` only says which of several errors with one code was seen.
            site.only(front, &[AttributeWord::InRecordings])?;
            statuses.push(ErrorStatus {
                code: code.value,
                when: site.needed_text("when", front, code.span)?,
                evidence: site.evidence("evidence", front, code.span)?,
                refused: definitions.refused_with(routine, error).collect(),
            });
        }
        let mut vectors = Vec::new();
        for (index, vector) in definitions.vectors_of(&name.value).enumerate() {
            let mut site = site.at(format_args!("vectors.{index}"));
            vectors.push(Vector::new(layouts, routine, vector, &mut site)?);
        }
        Ok(Self {
            id: id.value,
            client: front
                .attributes
                .client()
                .map(|client| site.text("client", client)),
            ports: ports.iter().map(|port| port.value).collect(),
            summary: site.needed_text("summary", front, name.span)?,
            summary_evidence: site.maybe_evidence("summary_evidence", front),
            one_way_evidence: one_way
                .map(|(evidence, span)| site.said("one_way_evidence", evidence, span)),
            samples: is_counted.then(|| definitions.samples(&name.value).collect()),
            request: Message::new(layouts, routine, Way::Request, site)?,
            reply: Message::new(layouts, routine, Way::Reply, site)?,
            errors: statuses,
            vectors,
            notes: Notes::new(routine, site)?,
        })
    }

    pub(crate) const fn message(&self, way: Way) -> Option<&Message<'a>> {
        match way {
            Way::Request => self.request.as_ref(),
            Way::Reply => self.reply.as_ref(),
        }
    }

    pub(crate) fn fields(&self, way: Way) -> &[Field<'a>] {
        self.message(way).map_or(&[], |message| &message.fields)
    }
}

impl<'a> Message<'a> {
    fn new(
        layouts: &Layouts<'a>,
        routine: &'a ast::Routine,
        way: Way,
        site: &mut Site<'a, '_>,
    ) -> Result<Option<Self>, Problem> {
        let layout = layouts.message(routine, way);
        let Some(layout) = layout.map_err(|error| site.of_diagnostic(&error))? else {
            return Ok(None);
        };
        let name = &routine.name.value;
        let mut site = site.at(way);
        let mut fields = Vec::new();
        for (index, (part, field)) in layout.fields().enumerate() {
            let mut site = site.at(format_args!("fields.{index}"));
            let span = place_of(routine, field);
            let mut field =
                message_field(layouts, routine, way, (&layout, part, field), &mut site)?;
            let seen = layouts.definitions.seen(name, way, &part.name);
            field.seen = seen.map(|seen| Seen::new(seen, span, &mut site.at("seen")));
            fields.push(field);
        }
        Ok(Some(Self {
            size: Size {
                least: layout.least,
                most: layout.most,
            },
            recorded_sizes: layouts.definitions.recorded_sizes(name, way),
            fields,
        }))
    }
}

/// Where a field is written.
fn place_of(routine: &ast::Routine, field: PartField<'_>) -> Span {
    let (PartField::Written(field) | PartField::TextOffset(field) | PartField::TextLength(field)) =
        field;
    let span = field.place();
    if span == Span::default() {
        routine.name.span
    } else {
        span
    }
}

fn message_field<'a>(
    layouts: &Layouts<'a>,
    routine: &ast::Routine,
    way: Way,
    (layout, part, part_field): (&Layout<'a>, &Part<'a>, PartField<'a>),
    site: &mut Site<'a, '_>,
) -> Result<Field<'a>, Problem> {
    let span = place_of(routine, part_field);
    let ty = part_field.items().map(|items| items.ty);
    let after = part.after.iter().map(|varying| After {
        count: layout.parts[varying.count].name.clone(),
        each: varying.each,
        is_padded: varying.is_padded,
    });
    let at = At {
        offset: part.at,
        after: after.collect(),
    };
    let of_type = ty.as_ref().and_then(|ty| layouts.types.definition(ty));
    let of_type = of_type.and_then(|definition| definition.front.attributes.hex());
    let wire = match (part.role, &ty) {
        (Role::Memory, _) => Wire::Memory,
        (Role::Text, _) => Wire::Text,
        (Role::Bytes, _) => Wire::Bytes,
        (Role::Port, _) => match part_field.written().and_then(|field| field.ty.as_ref()) {
            Some(FieldType::Port { right, .. }) => Wire::Port(*right),
            _ => Wire::Unknown,
        },
        (
            Role::Number
            | Role::List
            | Role::Header
            | Role::DescriptorCount
            | Role::Ndr
            | Role::Status
            | Role::Padding,
            Some(ty),
        ) => {
            let numbers = layouts.types.on_wire(ty);
            Wire::Numbers(numbers.map_err(misfit(site, routine.name.span))?)
        }
        (_, None) => Wire::Unknown,
    };
    let ast::Field {
        front,
        // The part has it, also for a field without one.
        name: _,
        ty,
        // Only the field of a layout has these.
        key: _,
        values: _,
    } = match part_field {
        PartField::Written(field) => field,
        PartField::TextOffset(string) | PartField::TextLength(string) => {
            return text_number(way, part, part_field, (at, wire, string), site, span);
        }
    };
    site.only(front, OF_A_FIELD)?;
    let typed = ty.as_ref().map(Typed::new).unwrap_or_default();
    Ok(Field {
        name: part.name.clone(),
        times: typed.times(site)?,
        ty: typed.ty,
        kind: typed.kind,
        at,
        wire,
        is_list: typed.is_list,
        is_big_endian: typed.is_big_endian,
        counts: typed.counts,
        is_size: typed.is_size,
        max: front.attributes.max().map(|max| max.value),
        none: front
            .attributes
            .none()
            .map(|none| site.said("none", none, span)),
        meaning: Meaning::new(front, span, site),
        note: front.attributes.note().map(|note| site.text("note", note)),
        evidence: site.evidence("evidence", front, span)?,
        is_hex: front.attributes.hex().or(of_type) == Some(true),
        seen: None,
    })
}

/// The offset or the length in front of a text, which no definition has.
fn text_number<'a>(
    way: Way,
    part: &Part<'a>,
    field: PartField<'a>,
    (at, wire, string): (At, Wire, &'a ast::Field),
    site: &mut Site<'a, '_>,
    span: Span,
) -> Result<Field<'a>, Problem> {
    let Some(word) = field.string_word(way) else {
        return Err(site.problem(span, format!("`{}` belongs to no text", part.name)));
    };
    let is_length = matches!(field, PartField::TextLength(_));
    let counted = string.name.as_ref().filter(|_| is_length);
    let meaning = if word.is_ignored {
        Meaning::Ignored(site.words("ignored", &word.text, span))
    } else {
        Meaning::Known(site.words("meaning", &word.text, span))
    };
    Ok(Field {
        name: part.name.clone(),
        ty: Some(ItemType::Number(NumberType::U32)),
        kind: NumberType::U32.word(),
        at,
        wire,
        is_list: false,
        times: None,
        is_big_endian: false,
        counts: counted.map(|name| name.value.as_str()),
        is_size: counted.is_some(),
        max: None,
        none: None,
        meaning,
        note: None,
        evidence: site.said("evidence", word.evidence, span),
        is_hex: false,
        seen: None,
    })
}

impl Example {
    pub(super) fn new(
        title: &str,
        recording: Option<&str>,
        origin: Origin,
        span: Span,
        site: &mut Site<'_, '_>,
    ) -> Self {
        Self {
            title: site.words("title", title, span),
            recording: recording.map(|recording| site.words("recording", recording, span)),
            origin,
        }
    }
}

impl<'a> Vector<'a> {
    fn new(
        layouts: &Layouts<'a>,
        routine: &'a ast::Routine,
        vector: &'a Written,
        site: &mut Site<'a, '_>,
    ) -> Result<Self, Problem> {
        let span = routine.name.span;
        let Written {
            name,
            title,
            origin,
            recording,
            evidence,
            status,
            cut,
            no_reply,
            request: _,
            request_memory: _,
            reply: _,
            reply_memory: _,
            // It is of a format, and `skylight-idl check` refuses it here.
            message: _,
        } = vector;
        let name = name.get_ref();
        let call = read_vector(layouts, routine, vector).map_err(|Misfit(message)| {
            site.problem(span, format!("can't read its vector `{name}`: {message}"))
        })?;
        if evidence.is_some() {
            let message =
                format!("its vector `{name}` has an evidence, and no documentation shows that");
            return Err(site.problem(span, message));
        }
        let recording = recording.as_ref().map(|name| name.get_ref().as_str());
        Ok(Self {
            example: Example::new(title.get_ref(), recording, *origin, span, site),
            status: status.map(|status| site.said("status", status.0, span)),
            cut: cut.map(|cut| site.said("cut", cut, span)),
            no_reply: no_reply.map(|no_reply| site.said("no_reply", no_reply, span)),
            request: VectorMessage::new(vector, call.request.as_ref(), Way::Request, span, site),
            reply: VectorMessage::new(vector, call.reply.as_ref(), Way::Reply, span, site),
        })
    }

    pub(crate) const fn message(&self, way: Way) -> &VectorMessage<'a> {
        match way {
            Way::Request => &self.request,
            Way::Reply => &self.reply,
        }
    }
}

impl<'a> VectorMessage<'a> {
    fn new(
        vector: &'a Written,
        read: Option<&ReadMessage<'a>>,
        way: Way,
        span: Span,
        site: &mut Site<'a, '_>,
    ) -> Self {
        let Some(Bytes(bytes)) = vector.bytes(way) else {
            // The memory of a message that is not there is nothing.
            return Self {
                bytes: None,
                memory: Vec::new(),
                values: Vec::new(),
            };
        };
        let bytes = site.said(&way.to_string(), &bytes[..], span);
        let memory = vector.memory(way).iter().enumerate();
        let parts = || read.into_iter().flat_map(ReadMessage::parts);
        let regions = parts().filter(|(part, _)| part.role == Role::Memory);
        let mut sizes = regions.map(|(_, piece)| match piece.descriptor {
            Some(Descriptor::Memory { size, .. }) => usize::try_from(size).unwrap_or(usize::MAX),
            Some(Descriptor::Port(_)) | None => 0,
        });
        let memory = memory.map(|(index, Bytes(bytes))| {
            let size = sizes.next().unwrap_or_default();
            let memory = Memory { bytes, size };
            site.said(&format!("{way}_memory.{index}"), memory, span)
        });
        let memory = memory.collect();
        let values = parts().filter_map(|(part, piece)| {
            let value = piece.value.clone().filter(|_| part.field.is_some())?;
            let place: Place = site.place(&format!("{way}_values.{}", part.name), span);
            Some((part.name.clone(), Said { value, place }))
        });
        Self {
            bytes: Some(bytes),
            memory,
            values: values.collect(),
        }
    }
}
