//! What a test found, all of it, less what is excepted.

use std::collections::BTreeSet;
use std::ops::Range;

use skylight_idl::definitions::Way;

use crate::exceptions::{EXCEPTIONS, Exception, What};

/// The differences that a test found, and the exceptions that it needed.
#[derive(Default)]
pub struct Report {
    problems: Vec<String>,
    needed: BTreeSet<(usize, &'static str)>,
}

impl Report {
    /// Something is wrong with `name`, a routine, a field or a vector.
    pub fn problem(&mut self, name: &str, text: impl std::fmt::Display) {
        self.problems.push(format!("{name}: {text}"));
    }

    /// Something is wrong with `name` unless it is excepted.
    pub fn unless_excepted(&mut self, what: &What, name: &str, text: impl std::fmt::Display) {
        self.unless(|known| known == what, name, text);
    }

    /// A field holds another number than its definition says.
    pub fn number(&mut self, name: &str, ours: &str, theirs: &str, text: impl std::fmt::Display) {
        let same = |what: &What| {
            matches!(what, What::Number { ours: known, theirs: other }
                if (*known, *other) == (ours, theirs))
        };
        self.unless(same, name, text);
    }

    /// The bytes of a request or a reply differ at `ranges`.
    pub fn bytes(
        &mut self,
        way: Way,
        name: &str,
        ranges: &[Range<usize>],
        text: impl std::fmt::Display,
    ) {
        let same = |what: &What| match (way, what) {
            (Way::Request, What::RequestBytes(known)) | (Way::Reply, What::ReplyBytes(known)) => {
                *known == ranges
            }
            _ => false,
        };
        self.unless(same, name, text);
    }

    fn unless(&mut self, same: impl Fn(&What) -> bool, name: &str, text: impl std::fmt::Display) {
        let excepted = EXCEPTIONS
            .iter()
            .enumerate()
            .filter(|(_, exception)| same(&exception.what))
            .find_map(|(index, exception)| {
                let name = exception.names.iter().find(|&&known| known == name)?;
                Some((index, *name))
            });
        match excepted {
            Some(found) => {
                self.needed.insert(found);
            }
            None => self.problem(name, format!("{text} (and exceptions.rs does not have it)")),
        }
    }

    /// Fail with everything that was found, and with the exceptions of the kinds that the test covers and did not need.
    ///
    /// # Panics
    ///
    /// Panics if anything is wrong.
    pub fn finish(mut self, covers: impl Fn(&What) -> bool) {
        for (index, exception) in EXCEPTIONS.iter().enumerate() {
            if !covers(&exception.what) {
                continue;
            }
            for name in exception.names {
                if !self.needed.contains(&(index, name)) {
                    let Exception { what, reason, .. } = exception;
                    self.problem(
                        name,
                        format!("exceptions.rs has it as {what:?} ({reason}), and nothing needs that: remove it"),
                    );
                }
            }
        }
        let count = self.problems.len();
        assert!(
            count == 0,
            "{count} differences between the types and the definitions:\n  {}",
            self.problems.join("\n  ")
        );
    }
}

/// The ranges of offsets at which two messages differ.
pub fn differing(ours: &[u8], theirs: &[u8]) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for at in 0..ours.len().max(theirs.len()) {
        if ours.get(at) == theirs.get(at) {
            continue;
        }
        match ranges.last_mut() {
            Some(last) if last.end == at => last.end += 1,
            _ => ranges.push(at..at + 1),
        }
    }
    ranges
}

/// The bytes at which two messages differ, for a person.
pub fn describe(ours: &[u8], theirs: &[u8]) -> String {
    let part = |bytes: &[u8], range: &Range<usize>| -> String {
        let end = range.end.min(range.start + 16).min(bytes.len());
        bytes
            .get(range.start..end)
            .unwrap_or_default()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    };
    let ranges = differing(ours, theirs);
    let shown: Vec<_> = ranges
        .iter()
        .take(8)
        .map(|range| {
            let (ours, theirs) = (part(ours, range), part(theirs, range));
            format!("at {range:?} {ours:?} and not {theirs:?}")
        })
        .collect();
    format!(
        "{} bytes and not {}, {} ranges differ: {}",
        ours.len(),
        theirs.len(),
        ranges.len(),
        shown.join(", ")
    )
}
