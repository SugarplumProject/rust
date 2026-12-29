//! How texts become the lines of a comment.

use super::Text;

/// The most characters of a line.
const WIDTH: usize = 124;

/// Stands for a space where a line can't end, until the lines are made. No text has it.
const FIXED_SPACE: char = '\0';

/// A piece of a comment, with an empty line before the next one.
#[derive(Clone, Debug)]
pub(crate) enum Paragraph {
    /// What starts on a line of its own each: one text, or the items of a list. An item starts with `- `, after two spaces for
    /// each list that it is in, or with its number.
    Lines(Vec<Text>),
    /// Lines that stay as they are, such as a block of code.
    Block(Vec<Text>),
}

impl Paragraph {
    /// A paragraph of one text.
    pub(crate) fn one(text: impl Into<Text>) -> Self {
        Self::Lines(vec![text.into()])
    }

    /// A title.
    pub(crate) fn title(title: &str) -> Self {
        Self::one(format!("# {title}"))
    }

    fn texts(&self) -> &[Text] {
        match self {
            Self::Lines(texts) | Self::Block(texts) => texts,
        }
    }
}

/// A comment as one text, with a line break between its lines. It shows what its paragraphs do.
fn comment(paragraphs: &[Paragraph], width: usize, start: &str) -> Text {
    let mut lines = Vec::new();
    for paragraph in paragraphs {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        match paragraph {
            Paragraph::Lines(texts) => {
                lines.extend(texts.iter().flat_map(|text| wrapped(text.as_str(), width)));
            }
            Paragraph::Block(texts) => {
                lines.extend(texts.iter().map(|text| text.as_str().to_owned()));
            }
        }
    }
    let with_start = lines.iter().map(|line| format!("{start}{line}"));
    let lines: Vec<_> = if start.is_empty() {
        with_start.collect()
    } else {
        with_start.map(|line| line.trim_end().to_owned()).collect()
    };
    let texts = paragraphs.iter().flat_map(Paragraph::texts);
    texts.fold(lines.join("\n").into(), Text::showing_all)
}

/// The text of a file for `include_str!`.
pub(crate) fn as_file(paragraphs: &[Paragraph]) -> Text {
    comment(paragraphs, WIDTH, "") + "\n"
}

/// The lines of a `///` comment behind so many spaces.
pub(crate) fn as_comment(paragraphs: &[Paragraph], indent: usize) -> Text {
    let start = format!("{}/// ", " ".repeat(indent));
    comment(paragraphs, WIDTH - start.len(), &start)
}

/// The lines of one text: as many words on each as fit. A longer word has a line of its own. A word that would start a list if it
/// came first in a line stays on the line of the word before it.
fn wrapped(text: &str, width: usize) -> Vec<String> {
    /// Where a list item's text starts, or 0 for a text that is none.
    fn item_start(text: &str) -> usize {
        let bullet = text.trim_start_matches(' ');
        if bullet.starts_with("- ") {
            return text.len() - bullet.len() + 2;
        }
        let digits = text.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && text[digits..].starts_with(". ") {
            digits + 2
        } else {
            0
        }
    }

    fn starts_list(word: &str) -> bool {
        let number = word.strip_suffix(['.', ')']);
        let is_number =
            |number: &str| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
        matches!(word, "-" | "+" | "*") || number.is_some_and(is_number)
    }

    let (start, text) = text.split_at(item_start(text));
    let next_word = |at: usize| text[at + 1..].split(' ').next().unwrap_or_default();
    let fixed: String = text
        .char_indices()
        .map(|(at, letter)| match letter {
            ' ' if starts_list(next_word(at)) => FIXED_SPACE,
            _ => letter,
        })
        .collect();

    // The spaces between two words belong to the line only if another word follows them there.
    let mut lines = Vec::new();
    let mut line = String::new();
    let (mut length, mut spaces) = (0, 0);
    let room = width.saturating_sub(start.len());
    for word in fixed.split(' ') {
        if word.is_empty() {
            spaces += 1;
            continue;
        }
        let own = word.chars().count();
        let is_first = lines.is_empty() && line.is_empty();
        if !line.is_empty() && length + spaces + own > room {
            lines.push(std::mem::take(&mut line));
            length = 0;
        } else if is_first || !line.is_empty() {
            line.push_str(&" ".repeat(spaces));
            length += spaces;
        }
        line.push_str(word);
        length += own;
        spaces = 1;
    }
    lines.push(line);
    let behind = " ".repeat(start.len());
    let with_start = lines.iter().enumerate().map(|(index, line)| {
        let start = if index == 0 { start } else { &behind };
        format!("{start}{}", line.replace(FIXED_SPACE, " "))
    });
    with_start.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn check(text: &str, width: usize, wanted: &[&str]) {
        assert_eq!(wrapped(text, width), wanted);
    }

    #[test]
    fn a_text_has_as_many_words_on_a_line_as_fit() {
        check("one two three", 7, &["one two", "three"]);
        check("one two three", 6, &["one", "two", "three"]);
        check(
            "a longer-than-that word",
            5,
            &["a", "longer-than-that", "word"],
        );
        // Two spaces stay two inside a line.
        check("one  two  three", 8, &["one  two", "three"]);
        // A character is one, whatever its size is.
        check("„é“ „é“ b", 7, &["„é“ „é“", "b"]);
    }

    #[test]
    fn the_lines_of_an_item_are_behind_its_mark() {
        check("- one two three", 9, &["- one two", "  three"]);
        check("  - one two", 8, &["  - one", "    two"]);
        check("12. one two", 8, &["12. one", "    two"]);
    }

    #[test]
    fn no_line_starts_a_list_by_chance() {
        check("one two - three", 7, &["one", "two -", "three"]);
        check("one it is 3. four", 9, &["one it", "is 3.", "four"]);
        check("one two -3", 7, &["one two", "-3"]);
    }

    #[test]
    fn a_comment_has_an_empty_line_between_paragraphs() {
        let paragraphs = [
            Paragraph::one("One."),
            Paragraph::Block(vec!["```".into(), "a  b".into(), "```".into()]),
            Paragraph::Lines(vec!["- a".into(), "- b".into()]),
        ];
        assert_eq!(
            as_comment(&paragraphs, 4).as_str(),
            "    /// One.\n    ///\n    /// ```\n    /// a  b\n    /// ```\n    ///\n    /// - a\n    /// - b"
        );
        assert_eq!(
            as_file(&paragraphs).as_str(),
            "One.\n\n```\na  b\n```\n\n- a\n- b\n"
        );
    }
}
