//! Which part of the definitions is where.

use std::fmt::Display;

use skylight_idl::ast::{self, Front};
use skylight_idl::diagnostic::Diagnostic;
use skylight_idl::source::{Source, Span};
use skylight_idl::words::{AttributeWord, Evidence};

use super::Said;
use crate::problem::Problem;
use crate::text::{Place, Text};

/// All parts that some documentation has to show. The number of a [`Place`] is its index.
#[derive(Default)]
pub(crate) struct Places<'a> {
    all: Vec<Part<'a>>,
}

/// A part of a definition.
pub(crate) struct Part<'a> {
    /// What the settings call it, such as `routines.GetThing.facts.1.text`.
    pub(crate) path: String,
    source: &'a Source,
    span: Span,
}

impl Part<'_> {
    pub(crate) fn problem(&self, message: impl Into<String>) -> Problem {
        Problem::at(self.source, self.span, message)
    }
}

impl<'a> Places<'a> {
    pub(crate) fn iter(&self) -> impl Iterator<Item = (Place, &Part<'a>)> {
        let all = self.all.iter().enumerate();
        all.map(|(index, part)| (Place(index), part))
    }

    /// A problem with what is at a place.
    pub(crate) fn problem(&self, place: Place, message: impl Into<String>) -> Problem {
        let Place(index) = place;
        self.all[index].problem(message)
    }

    pub(super) const fn site(&mut self, source: &'a Source, path: String) -> Site<'a, '_> {
        Site {
            places: self,
            source,
            path,
        }
    }
}

/// Where in the definitions something is read. What is read there gets a place below its path.
pub(super) struct Site<'a, 's> {
    places: &'s mut Places<'a>,
    source: &'a Source,
    path: String,
}

impl<'a> Site<'a, '_> {
    /// The site of something in this one.
    pub(super) fn at(&mut self, key: impl Display) -> Site<'a, '_> {
        Site {
            path: format!("{}.{key}", self.path),
            source: self.source,
            places: self.places,
        }
    }

    pub(super) fn place(&mut self, key: &str, span: Span) -> Place {
        self.places.all.push(Part {
            path: format!("{}.{key}", self.path),
            source: self.source,
            span,
        });
        Place(self.places.all.len() - 1)
    }

    pub(super) fn said<T>(&mut self, key: &str, value: T, span: Span) -> Said<T> {
        Said {
            value,
            place: self.place(key, span),
        }
    }

    pub(super) fn text(&mut self, key: &str, text: &ast::Text) -> Text {
        self.words(key, &text.value, text.span)
    }

    /// A text that is in no `.sky` file. It is shown at this place.
    pub(super) fn words(&mut self, key: &str, words: &str, span: Span) -> Text {
        Text::from(words).showing(self.place(key, span))
    }

    /// The `///` text of something that always has one.
    pub(super) fn needed_text(
        &mut self,
        key: &str,
        front: &Front,
        span: Span,
    ) -> Result<Text, Problem> {
        match &front.text {
            Some(text) => Ok(self.text(key, text)),
            None => Err(self.problem(span, format!("there is no text for its `{key}`"))),
        }
    }

    /// The evidence of something that always has one.
    pub(super) fn evidence(
        &mut self,
        key: &str,
        front: &Front,
        span: Span,
    ) -> Result<Said<Evidence>, Problem> {
        self.maybe_evidence(key, front)
            .ok_or_else(|| self.problem(span, "it does not say how we know it"))
    }

    pub(super) fn maybe_evidence(&mut self, key: &str, front: &Front) -> Option<Said<Evidence>> {
        let evidence = front.attributes.evidence.as_ref()?;
        Some(self.said(key, evidence.value, evidence.span))
    }

    /// Fails if something has another attribute than these, because it would be in no documentation, and nobody would know.
    pub(super) fn only(&self, front: &Front, known: &[AttributeWord]) -> Result<(), Problem> {
        let mut all = front.attributes.others.iter();
        match all.find(|each| !known.contains(&each.value.word())) {
            None => Ok(()),
            Some(other) => {
                let message = format!(
                    "the generator does not know what to do with `{}` here",
                    other.value.word()
                );
                Err(self.problem(other.span, message))
            }
        }
    }

    pub(super) fn problem(&self, at: Span, message: impl Into<String>) -> Problem {
        Problem::at(self.source, at, message)
    }

    pub(super) fn of_diagnostic(&self, error: &Diagnostic) -> Problem {
        Problem::of_diagnostic(self.source, error)
    }
}
