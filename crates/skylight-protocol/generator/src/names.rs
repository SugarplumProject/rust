//! What Rust calls the fields of the messages. The documentation says these names, and the tests compare fields by them.

use std::collections::BTreeMap;

use skylight_idl::definitions::Way;

use crate::context::Context;
use crate::problem::Problem;

/// Rust's names of the fields that a text can name.
#[derive(Clone, Debug, Default)]
pub(crate) struct FieldNames(BTreeMap<String, String>);

impl FieldNames {
    /// What a text calls a field, without the marks of code around it.
    pub(crate) fn of(&self, theirs: &str) -> String {
        self.0.get(theirs).map_or(theirs, String::as_str).to_owned()
    }

    pub(crate) fn insert(&mut self, theirs: &str, ours: &str) {
        self.0.insert(theirs.to_owned(), ours.to_owned());
    }
}

/// A field of a routine, by its name in the definitions.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    routine: String,
    field: String,
}

impl Key {
    fn new(routine: &str, field: &str) -> Self {
        Self {
            routine: routine.to_owned(),
            field: field.to_owned(),
        }
    }
}

/// What Rust calls the fields of every message, which is known once all of them were looked at.
#[derive(Debug, Default)]
pub(crate) struct Names {
    /// The name of each field.
    called: BTreeMap<Key, String>,
    /// Those that only this routine has.
    renamed: BTreeMap<Key, String>,
    /// Those of fields without a name in the definitions, which only the documentation needs.
    nameless: BTreeMap<Key, String>,
}

/// Whether a field has no name in the definitions, but only its offset.
pub(crate) fn is_nameless(field: &str) -> bool {
    field.starts_with("unknown_")
}

impl Names {
    /// Notes what Rust calls a field. It is one name for a routine, because the texts and the tests don't tell its request from its
    /// reply. `is_own` is whether the routine has a name of its own for it.
    pub(crate) fn call(
        &mut self,
        routine: &str,
        theirs: &str,
        ours: &str,
        is_own: bool,
    ) -> Result<(), Problem> {
        let called = self.called.entry(Key::new(routine, theirs));
        let other = called.or_insert_with(|| ours.to_owned());
        if other != ours {
            let message = format!(
                "routines.{routine}: `{theirs}` is both `{other}` and `{ours}` in Rust, and has to have one name"
            );
            return Err(Problem::new(message));
        }
        if is_own {
            self.renamed
                .insert(Key::new(routine, theirs), ours.to_owned());
        }
        Ok(())
    }

    pub(crate) fn call_nameless(&mut self, routine: &str, theirs: &str, ours: &str) {
        self.nameless
            .insert(Key::new(routine, theirs), ours.to_owned());
    }

    /// The name of a field, if it has one in the definitions.
    pub(crate) fn called(&self, routine: &str, theirs: &str) -> Option<&str> {
        self.called
            .get(&Key::new(routine, theirs))
            .map(String::as_str)
    }

    pub(crate) fn nameless(&self, routine: &str, theirs: &str) -> Option<&str> {
        self.nameless
            .get(&Key::new(routine, theirs))
            .map(String::as_str)
    }

    /// The names that only one routine has: the routine, the definition's name and Rust's.
    pub(crate) fn renamed(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        let all = self.renamed.iter();
        all.map(|(Key { routine, field }, ours)| (routine.as_str(), field.as_str(), ours.as_str()))
    }

    /// What Rust calls the fields that a text about a routine can name.
    pub(crate) fn of_routine(
        &self,
        context: &Context<'_>,
        routine: &str,
    ) -> Result<FieldNames, Problem> {
        let mut found = FieldNames::default();
        for way in Way::ALL {
            for field in context.routine(routine)?.fields(way) {
                let theirs = field.name.as_str();
                let own = Key::new(routine, theirs);
                let own = self.renamed.get(&own).or_else(|| self.nameless.get(&own));
                let everywhere = || context.settings.names.peek(theirs).unwrap_or(theirs);
                found.insert(theirs, own.map_or_else(everywhere, String::as_str));
            }
        }
        Ok(found)
    }
}
