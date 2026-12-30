//! The formats.

use skylight_idl::ast::{self, FormatBlock, Senders};
use skylight_idl::decode::{examples, read_format};
use skylight_idl::layout::{BlockField, BlockPart, Items, Layouts, Misfit, Place};
use skylight_idl::source::Span;
use skylight_idl::value::Value;
use skylight_idl::words::{Access, AttributeWord, Evidence};

use super::field::Typed;
use super::places::Site;
use super::routines::Example;
use super::{At, Field, Meaning, Notes, Said, Wire, misfit, values};
use crate::problem::Problem;
use crate::text::Text;

/// A format.
#[derive(Debug)]
pub(crate) struct Format<'a> {
    pub(crate) sent_by: Senders,
    /// One of shared memory can be without a text.
    pub(crate) summary: Option<Text>,
    pub(crate) summary_evidence: Option<Said<Evidence>>,
    pub(crate) panels: Vec<Panel<'a>>,
    pub(crate) examples: Vec<FormatExample<'a>>,
    pub(crate) notes: Notes,
}

/// One layout.
#[derive(Debug)]
pub(crate) struct Panel<'a> {
    pub(crate) title: Text,
    pub(crate) summary: Option<Text>,
    /// Which events have the fields that don't say it themselves.
    pub(crate) events: Option<Text>,
    pub(crate) fields: Vec<PanelField<'a>>,
}

/// A field of a layout.
#[derive(Debug)]
pub(crate) struct PanelField<'a> {
    pub(crate) field: Field<'a>,
    pub(crate) place: PanelPlace,
    /// The title of the layout that it is.
    pub(crate) repeats: Option<Text>,
    /// Which events have it.
    pub(crate) events: Option<Text>,
    /// What was seen, in words.
    pub(crate) seen: Option<Text>,
    pub(crate) values: Vec<PanelValue>,
}

/// Where a field of a layout is.
#[derive(Clone, Copy, Debug)]
pub(crate) enum PanelPlace {
    /// At its offset, or behind the field before it if nobody knows that.
    Offset(Option<u64>),
    /// It is an event's field with this number.
    Key(i128),
    /// In these bits, the last of which is one of them.
    Bits { first: i128, last: i128 },
}

/// A number that a field can have.
#[derive(Debug)]
pub(crate) struct PanelValue {
    pub(crate) number: i128,
    pub(crate) meaning: Text,
    pub(crate) evidence: Said<Evidence>,
}

/// A recorded example of a format.
#[derive(Debug)]
pub(crate) struct FormatExample<'a> {
    pub(crate) example: Example,
    pub(crate) bytes: Said<&'a [u8]>,
    /// The name of each field, and what the bytes say, if anything.
    pub(crate) values: Vec<(String, Option<Value>)>,
}

impl<'a> Format<'a> {
    pub(super) fn new(
        layouts: &Layouts<'a>,
        format: &'a ast::Format,
        site: &mut Site<'a, '_>,
    ) -> Result<Self, Problem> {
        fn format_examples<'a>(
            layouts: &Layouts<'a>,
            format: &str,
            at: Span,
            site: &mut Site<'a, '_>,
        ) -> Result<Vec<FormatExample<'a>>, Problem> {
            let mut read = Vec::new();
            let all = examples(layouts, format).map_err(misfit(site, at))?;
            for (index, (vector, bytes)) in all.into_iter().enumerate() {
                let mut site = site.at(format_args!("examples.{index}"));
                let pieces = read_format(layouts, format, bytes).map_err(|Misfit(message)| {
                    let name = vector.name.get_ref();
                    site.problem(at, format!("can't read its example `{name}`: {message}"))
                })?;
                let recording = vector.recording.as_ref();
                let recording = recording.map(|name| name.get_ref().as_str());
                if vector.evidence.is_some() {
                    let name = vector.name.get_ref();
                    let message = format!(
                        "its example `{name}` has an evidence, and no documentation shows that"
                    );
                    return Err(site.problem(at, message));
                }
                read.push(FormatExample {
                    example: Example::new(
                        vector.title.get_ref(),
                        recording,
                        vector.origin,
                        at,
                        &mut site,
                    ),
                    bytes: site.said("bytes", bytes, at),
                    values: pieces
                        .into_iter()
                        .map(|piece| (piece.name, piece.value))
                        .collect(),
                });
            }
            Ok(read)
        }

        /// Notes what is known about shared memory. No documentation of ours says it yet, so such a format has to be only in the
        /// book.
        fn page_places(page: &ast::Page, site: &mut Site<'_, '_>) -> Result<(), Problem> {
            let ast::Page {
                front,
                port,
                // The tests compare it with ours.
                size: _,
                mapped,
                access,
            } = page;
            let at = port.routine.span;
            site.only(front, &[AttributeWord::OurSize])?;
            site.evidence("evidence", front, at)?;
            if let Some(mapped) = mapped {
                site.place("mapped", mapped.span);
            }
            match access {
                Some(Access::Read | Access::ReadWrite) => {
                    site.place("access", at);
                }
                None => {}
            }
            Ok(())
        }

        let ast::Format {
            front,
            // The book sorts the formats by it.
            kind: _,
            name,
            senders,
            blocks,
        } = format;
        site.only(front, &[])?;
        let mut panels = Vec::new();
        for block in values(blocks.as_ref()) {
            match block {
                FormatBlock::Page(_, page) => page_places(page, site)?,
                FormatBlock::Layout(_, layout) => {
                    let mut site = site.at(format_args!("panels.{}", panels.len()));
                    panels.push(Panel::new(layouts, layout, &mut site)?);
                }
                // `format_examples` reads the first, and `Notes::new` the others.
                FormatBlock::Examples(..) | FormatBlock::Common(..) => {}
            }
        }
        Ok(Self {
            sent_by: *senders,
            summary: front.text.as_ref().map(|text| site.text("summary", text)),
            summary_evidence: site.maybe_evidence("summary_evidence", front),
            panels,
            examples: format_examples(layouts, &name.value, name.span, site)?,
            notes: Notes::new(format, site)?,
        })
    }
}

impl<'a> Panel<'a> {
    fn new(
        layouts: &Layouts<'a>,
        layout: &'a ast::Layout,
        site: &mut Site<'a, '_>,
    ) -> Result<Self, Problem> {
        let ast::Layout {
            front,
            title,
            // The parts below have them.
            fields: _,
        } = layout;
        // The book shows a folded one behind a line to click on.
        site.only(front, &[AttributeWord::Folded, AttributeWord::Events])?;
        let parts = layouts.block(layout, None);
        let parts = parts.map_err(|error| site.of_diagnostic(&error))?;
        let parts = parts.iter().filter_map(|part| Some((part, part.field?)));
        let mut fields = Vec::new();
        for (index, (part, field)) in parts.enumerate() {
            let mut site = site.at(format_args!("fields.{index}"));
            fields.push(PanelField::new(
                layouts, part, field, title.span, &mut site,
            )?);
        }
        Ok(Self {
            title: site.text("title", title),
            summary: front.text.as_ref().map(|text| site.text("summary", text)),
            events: front
                .attributes
                .events()
                .map(|events| site.text("events", events)),
            fields,
        })
    }
}

impl<'a> PanelField<'a> {
    fn new(
        layouts: &Layouts<'a>,
        part: &BlockPart<'a>,
        field: BlockField<'a>,
        panel: Span,
        site: &mut Site<'a, '_>,
    ) -> Result<Self, Problem> {
        let ast::Field {
            front,
            // One without a type has the name and the type of the event's field with the same key.
            name: _,
            ty: _,
            // It is in the place of the part.
            key: _,
            values: numbers,
        } = field.written;
        site.only(
            front,
            &[
                AttributeWord::Unknown,
                AttributeWord::Hex,
                AttributeWord::Plain,
                AttributeWord::None,
                AttributeWord::Offset,
                AttributeWord::Bits,
                AttributeWord::Events,
                AttributeWord::Seen,
                AttributeWord::Note,
            ],
        )?;
        let span = match field.written.place() {
            unknown if unknown == Span::default() => panel,
            span => span,
        };
        let items = field.ty().map(Items::of).transpose();
        let items = items.map_err(misfit(site, panel))?.flatten();
        let numbers_of = items.as_ref();
        let numbers_of = numbers_of.filter(|items| !layouts.types.is_bytes(&items.ty));
        let wire = match numbers_of {
            Some(items) => {
                let numbers = layouts.types.on_wire(&items.ty);
                Wire::Numbers(numbers.map_err(misfit(site, panel))?)
            }
            None => Wire::Unknown,
        };
        let of_type = items.and_then(|items| layouts.types.definition(&items.ty));
        let of_type = of_type.and_then(|definition| definition.front.attributes.hex());
        let place = match part.place {
            Place::Offset(offset) => PanelPlace::Offset(offset),
            Place::Key(key) => PanelPlace::Key(key),
            Place::Bits { first, last } => PanelPlace::Bits { first, last },
        };
        let typed = field.ty().map(Typed::new).unwrap_or_default();
        let mut possible = Vec::new();
        for (index, value) in values(numbers.as_ref()).enumerate() {
            let mut site = site.at(format_args!("values.{index}"));
            let ast::FieldValue { front, number } = value;
            site.only(front, &[])?;
            possible.push(PanelValue {
                number: number.value,
                meaning: site.needed_text("meaning", front, number.span)?,
                evidence: site.evidence("evidence", front, number.span)?,
            });
        }
        let attributes = &front.attributes;
        Ok(Self {
            field: Field {
                name: part.name.clone(),
                times: typed.times(site)?,
                ty: typed.ty,
                kind: typed.kind,
                at: match place {
                    PanelPlace::Offset(Some(offset)) => At {
                        offset,
                        after: Vec::new(),
                    },
                    PanelPlace::Offset(None) | PanelPlace::Key(_) | PanelPlace::Bits { .. } => {
                        At::default()
                    }
                },
                wire,
                is_list: typed.is_list,
                is_big_endian: typed.is_big_endian,
                counts: typed.counts,
                is_size: typed.is_size,
                max: None,
                none: field.none().map(|none| site.said("none", none, span)),
                meaning: Meaning::new(front, span, site),
                note: attributes.note().map(|note| site.text("note", note)),
                evidence: site.evidence("evidence", front, span)?,
                is_hex: field.hex().or(of_type) == Some(true),
                seen: None,
            },
            place,
            repeats: typed.repeats.map(|title| site.text("repeats", title)),
            events: attributes
                .events()
                .map(|events| site.text("events", events)),
            seen: attributes.seen().map(|seen| site.text("seen", seen)),
            values: possible,
        })
    }
}
