//! The definitions as the documentation needs them: with the layout of each field, and with a [`Place`] for each part that some
//! documentation has to show.
//!
//! Reading them takes every struct of [`skylight_idl::ast`] apart and matches every variant, without `..` or `_` for the rest. So
//! something new in the language does not compile here until somebody decides what to do with it. What is left out on purpose says
//! why.

mod field;
mod formats;
mod places;
mod routines;
mod types;

pub(crate) use field::{At, Field, Meaning, Seen, SeenValues, Wire};
pub(crate) use formats::{Format, PanelField, PanelPlace};
pub(crate) use places::Places;
pub(crate) use routines::{Example, Memory, Message, Routine, Size, Vector, VectorMessage};
pub(crate) use types::{Number, Type, TypeValue, Wired};

use indexmap::IndexMap;
use skylight_idl::ast::{self, Common, Level, List};
use skylight_idl::definitions::{Definitions, Document};
use skylight_idl::layout::{Layouts, Misfit};
use skylight_idl::source::Span;
use skylight_idl::words::{Evidence, Who};

use crate::problem::Problem;
use crate::text::{Place, Text};
use places::Site;

/// A part that is no text. Whoever says it in the documentation adds its place.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Said<T> {
    pub(crate) value: T,
    pub(crate) place: Place,
}

/// Everything that is defined, by its name.
pub(crate) struct Model<'a> {
    pub(crate) routines: IndexMap<&'a str, Routine<'a>>,
    pub(crate) types: IndexMap<&'a str, Type<'a>>,
    pub(crate) formats: IndexMap<&'a str, Format<'a>>,
    /// The part that each [`Place`] stands for.
    pub(crate) places: Places<'a>,
}

impl<'a> Model<'a> {
    pub(crate) fn new(layouts: &Layouts<'a>) -> Result<Self, Problem> {
        let Definitions {
            routines,
            types,
            formats,
            // The parts of `recordings`, `counts` and `vectors` come with what they are about.
            ..
        } = layouts.definitions;
        let mut places = Places::default();
        Ok(Self {
            types: read(types, "types", &mut places, |definition, site| {
                Type::new(layouts, definition, site)
            })?,
            formats: read(formats, "formats", &mut places, |definition, site| {
                Format::new(layouts, definition, site)
            })?,
            routines: read(routines, "routines", &mut places, |filed, site| {
                Routine::new(layouts, &filed.routine, site)
            })?,
            places,
        })
    }
}

/// Reads all definitions of one kind.
fn read<'a, T, R>(
    documents: &'a IndexMap<String, Document<T>>,
    kind: &str,
    places: &mut Places<'a>,
    read_one: impl Fn(&'a T, &mut Site<'a, '_>) -> Result<R, Problem>,
) -> Result<IndexMap<&'a str, R>, Problem> {
    let read = documents.iter().map(|(name, document)| {
        let mut site = places.site(&document.source, format!("{kind}.{name}"));
        Ok((name.as_str(), read_one(&document.content, &mut site)?))
    });
    read.collect()
}

/// What a routine, a type and a format can all have.
#[derive(Debug)]
pub(crate) struct Notes {
    pub(crate) facts: Vec<Fact>,
    pub(crate) rules: Vec<Rule>,
    pub(crate) unknowns: Vec<Text>,
}

/// Something that is known.
#[derive(Debug)]
pub(crate) struct Fact {
    pub(crate) text: Text,
    pub(crate) evidence: Said<Evidence>,
}

/// What one side has to do.
#[derive(Debug)]
pub(crate) struct Rule {
    pub(crate) who: Who,
    pub(crate) level: Said<Level>,
    pub(crate) text: Text,
    pub(crate) why: Text,
    pub(crate) evidence: Said<Evidence>,
}

impl Notes {
    fn new(definition: &impl Common, site: &mut Site<'_, '_>) -> Result<Self, Problem> {
        fn fact(fact: &ast::Fact, site: &mut Site<'_, '_>) -> Result<Fact, Problem> {
            let ast::Fact {
                front,
                text,
                // A tool counts these in the recordings. The text says the same for a reader.
                holds: _,
            } = fact;
            site.only(front, &[])?;
            Ok(Fact {
                text: site.text("text", text),
                evidence: site.evidence("evidence", front, text.span)?,
            })
        }

        fn rule(rule: &ast::Rule, site: &mut Site<'_, '_>) -> Result<Rule, Problem> {
            let ast::Rule {
                front,
                who,
                level,
                // Only the tests of the book name a rule by it.
                id,
                text,
                end: _,
            } = rule;
            site.only(front, &[])?;
            Ok(Rule {
                who: *who,
                level: site.said("level", *level, id.span),
                text: site.text("text", text),
                why: site.needed_text("why", front, id.span)?,
                evidence: site.evidence("evidence", front, id.span)?,
            })
        }

        let mut notes = Self {
            facts: Vec::new(),
            rules: Vec::new(),
            unknowns: Vec::new(),
        };
        for block in definition.common() {
            match block {
                ast::CommonBlock::Facts(facts) => {
                    for each in facts.values() {
                        let mut site = site.at(format_args!("facts.{}", notes.facts.len()));
                        notes.facts.push(fact(each, &mut site)?);
                    }
                }
                ast::CommonBlock::Rules(rules) => {
                    for each in rules.values() {
                        let mut site = site.at(format_args!("rules.{}", notes.rules.len()));
                        notes.rules.push(rule(each, &mut site)?);
                    }
                }
                ast::CommonBlock::Unknowns(texts) => {
                    for text in texts.values() {
                        let key = format!("unknowns.{}", notes.unknowns.len());
                        notes.unknowns.push(site.text(&key, text));
                    }
                }
            }
        }
        Ok(notes)
    }
}

/// The things in a list that need not be there.
fn values<T>(list: Option<&List<T>>) -> impl Iterator<Item = &T> {
    list.into_iter().flat_map(List::values)
}

/// An error of a layout that has no place of its own.
fn misfit<'s>(site: &'s Site<'_, '_>, at: Span) -> impl Fn(Misfit) -> Problem + 's {
    move |Misfit(message)| site.problem(at, message)
}
