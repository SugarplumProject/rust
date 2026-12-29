//! The texts of the definitions for rustdoc, with their links.

use crate::context::{Context, crate_name, from_inside};
use crate::names::FieldNames;
use crate::problem::Problem;
use crate::text::Text;

pub(crate) const BOOK: &str = "https://sugarplumproject.github.io/macos-internals";

/// A piece of a text that is not only words.
#[derive(Debug, PartialEq, Eq)]
enum Token<'t> {
    /// `` `code` ``, which can be the name of a field.
    Code(&'t str),
    /// `[words](topic)`.
    Topic { words: &'t str, topic: &'t str },
    /// `[Name]`, a routine or a type.
    Name(&'t str),
}

/// The token that a text starts with, and what is behind it.
fn token(text: &str) -> Option<(Token<'_>, &str)> {
    if let Some(rest) = text.strip_prefix('`') {
        let (code, rest) = rest.split_once('`')?;
        return (!code.is_empty()).then_some((Token::Code(code), rest));
    }
    let rest = text.strip_prefix('[')?;
    let (words, rest) = rest.split_once(']')?;
    if !words.is_empty()
        && !words.contains('`')
        && let Some((topic, rest)) = rest.strip_prefix('(').and_then(|rest| rest.split_once(')'))
    {
        return Some((Token::Topic { words, topic }, rest));
    }
    let is_name = words.starts_with(|first: char| first.is_ascii_uppercase())
        && words
            .chars()
            .all(|letter| letter.is_alphanumeric() || letter == '_');
    is_name.then_some((Token::Name(words), rest))
}

impl Context<'_> {
    /// A text of the definitions: with links to our types where the crate `home` can name them, and else to the book, and with
    /// Rust's names of the fields.
    pub(crate) fn text(
        &self,
        text: &Text,
        home: &str,
        fields: &FieldNames,
    ) -> Result<Text, Problem> {
        let mut said = String::new();
        let mut rest = text.as_str();
        while let Some(first) = rest.chars().next() {
            let Some((token, behind)) = token(rest) else {
                said.push(first);
                rest = &rest[first.len_utf8()..];
                continue;
            };
            said += &match token {
                Token::Code(code) => format!("`{}`", fields.of(code)),
                Token::Name(name) => self.link(name, home)?,
                Token::Topic { words, topic } => {
                    let page = self.settings.topics.words(topic).ok_or_else(|| {
                        let message = format!("topics: no page of the book is about {topic}");
                        self.problem_with(text, message)
                    })?;
                    format!("[{words}]({BOOK}/{page})")
                }
            };
            rest = behind;
        }
        Ok(Text::from(said).showing_all(text))
    }

    /// A problem at the place of a text.
    fn problem_with(&self, text: &Text, message: String) -> Problem {
        match text.shown().first() {
            Some(place) => self.model.places.problem(*place, message),
            None => Problem::new(message),
        }
    }

    /// A link to a routine or a type of the definitions.
    pub(crate) fn link(&self, name: &str, home: &str) -> Result<String, Problem> {
        if let Some((name, subject)) = self.subjects.get_key_value(name) {
            let ours = self.rust_name(name);
            let its_crate = crate_name(crate_of_subject(subject));
            if let Some(link) = self.reached(ours, &format!("{its_crate}::{ours}"), home) {
                return Ok(link);
            }
            return Ok(format!("[`{name}`]({})", self.page_of(name)?));
        }
        if self.definition(name).is_none() {
            return Ok(format!("`{name}`"));
        }
        let ours = self.rust_type(name);
        let module = self.module(ours);
        let link = module.and_then(|module| self.reached(ours, &format!("{module}::{ours}"), home));
        if let Some(link) = link {
            self.use_type(ours);
            return Ok(link);
        }
        let place = name.to_lowercase();
        Ok(format!("[`{name}`]({BOOK}/reference/types.html#{place})"))
    }

    /// A link to an item of Rust, if the crate `home` can name it.
    pub(crate) fn reached(&self, name: &str, path: &str, home: &str) -> Option<String> {
        let own = crate_name(home);
        let theirs = path.split("::").next().unwrap_or(path);
        let can_name = |own: &str| {
            let reached = self.reach.get(own);
            reached.is_some_and(|crates| crates.contains(theirs))
        };
        if theirs != own && !can_name(&own) {
            return None;
        }
        Some(format!("[`{name}`]({})", from_inside(path, home)))
    }

    /// The address of a routine's entry in the book: its page is that of its subject, unless it has one of its own.
    pub(crate) fn page_of(&self, name: &str) -> Result<String, Problem> {
        let subject = self.subjects.get(name).copied().unwrap_or_default();
        let book = &self.settings.book;
        let problem = |message| {
            Err(Problem::new(format!(
                "book.{name}: {subject} has {message}"
            )))
        };
        let page = match (book.peek(subject), book.words(name)) {
            (None, _) => return problem("no page"),
            (Some(usual), Some(own)) if usual == own => return problem("that page"),
            (Some(_), Some(own)) => Some(own),
            (Some(_), None) => book.words(subject),
        };
        let page = page.unwrap_or_default();
        Ok(format!(
            "{BOOK}/reference/{page}.html#{}",
            name.to_lowercase()
        ))
    }
}

/// The crate of a subject: `window` of `window/shape`.
pub(crate) fn crate_of_subject(subject: &str) -> &str {
    subject.split_once('/').map_or(subject, |(name, _)| name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_and_links_are_found() {
        for (text, wanted) in [
            ("`thing` is", Some((Token::Code("thing"), " is"))),
            ("`` is", None),
            ("[Mode].", Some((Token::Name("Mode"), "."))),
            (
                "[a mode](note:mode).",
                Some((
                    Token::Topic {
                        words: "a mode",
                        topic: "note:mode",
                    },
                    ".",
                )),
            ),
            ("[0, 1]", None),
            ("[Mode is", None),
            ("words", None),
        ] {
            assert_eq!(token(text), wanted, "{text}");
        }
    }
}
