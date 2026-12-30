//! The texts of the definitions for rustdoc, with their links.

use crate::context::{Context, crate_name, from_inside};
use crate::names::FieldNames;
use crate::problem::Problem;
use crate::text::Text;

/// The page of the book that knows where everything is, by its name.
pub(crate) const BOOK: &str =
    "https://sugarplumproject.github.io/macos-internals/reference/find.html";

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
                Token::Topic { words, topic } => format!("[{words}]({})", in_book(topic)),
            };
            rest = behind;
        }
        Ok(Text::from(said).showing_all(text))
    }

    /// A link to a routine or a type of the definitions.
    pub(crate) fn link(&self, name: &str, home: &str) -> Result<String, Problem> {
        if let Some((name, subject)) = self.subjects.get_key_value(name) {
            let its_crate = crate_name(crate_of_subject(subject));
            if let Some(link) = self.reached(name, &format!("{its_crate}::{name}"), home) {
                return Ok(link);
            }
            return Ok(format!("[`{name}`]({})", in_book(name)));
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
        Ok(format!("[`{name}`]({})", in_book(name)))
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
}

/// The address of a routine, a type or a topic in the book.
pub(crate) fn in_book(name: &str) -> String {
    format!("{BOOK}#{name}")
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
