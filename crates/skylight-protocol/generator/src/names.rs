//! What Rust calls the fields of the messages. The documentation says these names, and the tests compare fields by them.

use std::collections::{BTreeMap, BTreeSet};

use skylight_idl::definitions::Way;

use crate::context::Context;
use crate::problem::Problem;

/// Rust's names of the fields that a text can name: one, or several for a field that is several in Rust.
#[derive(Clone, Debug, Default)]
pub(crate) struct FieldNames(BTreeMap<String, Vec<String>>);

impl FieldNames {
    /// What a text calls a field, without the marks of code around it.
    pub(crate) fn of(&self, theirs: &str) -> String {
        match self.0.get(theirs) {
            Some(ours) => ours.join("`, `"),
            None => theirs.to_owned(),
        }
    }

    pub(crate) fn insert(&mut self, theirs: &str, ours: &str) {
        self.0.insert(theirs.to_owned(), vec![ours.to_owned()]);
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
    nameless: BTreeMap<Key, Vec<String>>,
    /// The fields of each routine that are arrays, by their names in Rust.
    arrays: BTreeMap<String, BTreeSet<String>>,
    /// The joins for every routine that some routine has.
    pub(crate) joined_anywhere: BTreeSet<String>,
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

    pub(crate) fn call_nameless(&mut self, routine: &str, theirs: &str, ours: Vec<String>) {
        self.nameless.insert(Key::new(routine, theirs), ours);
    }

    pub(crate) fn note_array(&mut self, routine: &str, ours: &str) {
        let of_routine = self.arrays.entry(routine.to_owned()).or_default();
        of_routine.insert(ours.to_owned());
    }

    /// The name of a field, if it has one in the definitions.
    pub(crate) fn called(&self, routine: &str, theirs: &str) -> Option<&str> {
        self.called
            .get(&Key::new(routine, theirs))
            .map(String::as_str)
    }

    pub(crate) fn nameless(&self, routine: &str, theirs: &str) -> Option<&[String]> {
        self.nameless
            .get(&Key::new(routine, theirs))
            .map(Vec::as_slice)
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
                let members = context.members(routine, way, field)?;
                let members = members.iter().map(|member| member.name.as_str());
                for theirs in std::iter::once(field.name.as_str()).chain(members) {
                    let ours = self.name_in_texts(context, routine, theirs);
                    found.0.insert(theirs.to_owned(), ours);
                }
            }
        }
        Ok(found)
    }

    fn name_in_texts(&self, context: &Context<'_>, routine: &str, theirs: &str) -> Vec<String> {
        let own = Key::new(routine, theirs);
        let ours = if let Some(renamed) = self.renamed.get(&own) {
            vec![renamed.clone()]
        } else if let Some(nameless) = self.nameless.get(&own) {
            nameless.clone()
        } else {
            let everywhere = context.settings.names.peek(theirs);
            vec![everywhere.unwrap_or(theirs).to_owned()]
        };
        // An item of an array is code that a reader can use.
        if let [only] = &ours[..]
            && let Some((whole, at)) = only.rsplit_once('.')
            && let Some(arrays) = self.arrays.get(routine)
            && arrays.contains(whole)
        {
            return vec![format!("{whole}[{at}]")];
        }
        ours
    }
}
