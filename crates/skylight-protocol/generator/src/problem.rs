//! What is wrong with the settings or the definitions.

use std::fmt;
use std::path::Path;

use skylight_idl::diagnostic::Diagnostic;
use skylight_idl::folder;
use skylight_idl::source::{Source, Span};

/// How many problems of one kind are shown. One mistake can leave out thousands of texts.
const MOST_SHOWN: usize = 20;

/// Something that the settings or the definitions have to say first, or a file that can't be read or written.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub struct Problem {
    /// The file, with a line and a column if the problem is at one place of it.
    pub place: Option<String>,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.place {
            Some(place) => write!(f, "{place}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl Problem {
    /// One that names what it is about in its text.
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            place: None,
            message: message.into(),
        }
    }

    /// One with a file or a folder.
    pub(crate) fn of_path(path: &Path, message: impl Into<String>) -> Self {
        Self {
            place: Some(path.display().to_string()),
            message: message.into(),
        }
    }

    /// One at a place in a file.
    pub(crate) fn at(source: &Source, span: Span, message: impl Into<String>) -> Self {
        let position = source.position(span.start);
        let place = format!("{}:{}:{}", source.name(), position.line, position.column);
        Self {
            place: Some(place),
            message: message.into(),
        }
    }

    pub(crate) fn of_diagnostic(source: &Source, error: &Diagnostic) -> Self {
        Self::at(source, error.primary.span, error.message.as_str())
    }

    /// What is wrong with files of the definitions.
    pub(crate) fn of_files(problem: &folder::Problem) -> Vec<Self> {
        match problem {
            folder::Problem::InFile { file, errors } => {
                let errors = errors.iter().map(|error| Self::of_diagnostic(file, error));
                first_of(errors.collect())
            }
            // The help is about the options of another program.
            folder::Problem::Whole { message, path, .. } => vec![Self {
                place: path.as_ref().map(|path| path.display().to_string()),
                message: message.clone(),
            }],
        }
    }
}

impl From<Problem> for Vec<Problem> {
    fn from(problem: Problem) -> Self {
        vec![problem]
    }
}

/// The first ones, and how many more there are.
pub(crate) fn first_of(mut all: Vec<Problem>) -> Vec<Problem> {
    let more = all.len().saturating_sub(MOST_SHOWN);
    if more > 0 {
        all.truncate(MOST_SHOWN);
        all.push(Problem::new(format!("and {more} more like the last one")));
    }
    all
}
