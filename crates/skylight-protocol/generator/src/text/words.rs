//! The words of the documentation.

use skylight_idl::words::Evidence;

use super::{Text, said};
use crate::model::Said;

/// The words that lose their capital letter when they no longer start a sentence. Any other word can be a name, and keeps it.
const ORDINARY: &str = "A Above Also Always An Another Any As Below Bits By Byte Bytes Cancels Change Comes Do Does Fields Flags \
     For Front Goes Has Height Hide How Icons If In It Keep Left Length Modifiers Narrows No None Not Nothing Null Number On \
     One Open Options Ordinary Other Our Out Perhaps Pixels Probably Refused Seconds Sent Show Status Such The There Top Type \
     Waits What Where Whether Which Width Windows With Word";

/// Where the reason of an error is not known, the definition says it this way.
const NOT_KNOWN: &str = "Not known.";

/// The text, and how we know it.
pub(crate) fn known(text: Text, evidence: &Said<Evidence>) -> Text {
    /// How we know something, in the words of the documentation. The book explains them.
    const fn evidence_word(evidence: Evidence) -> &'static str {
        match evidence {
            Evidence::Recorded => "recorded",
            Evidence::Binary => "binary",
            Evidence::Tested => "run",
            Evidence::Inferred => "inferred",
            Evidence::Header => "public",
        }
    }

    said!(text, " *(", evidence_word(evidence.value), ")*").showing(evidence.place)
}

/// A sentence as it goes on after a colon.
pub(crate) fn uncapitalized(text: Text) -> Text {
    text.reworded(|text| lowered(text, |word| ORDINARY.split(' ').any(|each| each == word)))
}

/// The same for a summary, which starts with what the routine does, as `Gets`.
pub(crate) fn uncapitalized_summary(text: Text) -> Text {
    let is_ordinary =
        |word: &str| word.ends_with('s') || ORDINARY.split(' ').any(|each| each == word);
    text.reworded(|text| lowered(text, is_ordinary))
}

/// The text with a small letter at its start, if its first word is an ordinary one.
fn lowered(text: &str, is_ordinary: impl Fn(&str) -> bool) -> String {
    let small = |letter: char| letter.is_ascii_lowercase();
    if !text.starts_with(|first: char| first.is_ascii_uppercase()) {
        return text.to_owned();
    }
    let rest = text[1..].trim_start_matches(small);
    let word = &text[..text.len() - rest.len()];
    // `CGThing` and `A1` are names.
    let is_name = rest.starts_with(|next: char| next.is_alphanumeric() || next == '_');
    if is_name || !is_ordinary(word) {
        return text.to_owned();
    }
    format!("{}{}", text[..1].to_ascii_lowercase(), &text[1..])
}

pub(crate) fn capitalized(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters.clone()).collect()
}

/// When a status is sent, as it goes on after its number.
pub(crate) fn condition(when: Text) -> Text {
    if when.as_str() == NOT_KNOWN {
        when.reworded(|_| "for a reason that is not known.".to_owned())
    } else if when.as_str().starts_with("For ") {
        uncapitalized(when)
    } else {
        said!("if ", uncapitalized(when))
    }
}

/// What a field is, if its definition leaves it to the name and the type. Of a list, the name says enough.
pub(crate) fn sentence(name: &str, kind: &str, is_list: bool) -> String {
    /// The words in the name of a type: `Space` and `Id` of `SpaceId`. Initials, as in `CGThing`, are none.
    fn capitalized_words(name: &str) -> Vec<&str> {
        let mut words = Vec::new();
        let mut rest = name;
        while let Some(start) = rest.find(|letter: char| letter.is_ascii_uppercase()) {
            let small =
                rest[start + 1..].trim_start_matches(|letter: char| letter.is_ascii_lowercase());
            let end = rest.len() - small.len();
            if end > start + 1 {
                words.push(&rest[start..end]);
            }
            rest = small;
        }
        words
    }

    let words = capitalized_words(kind);
    if name.len() < 3 && words.is_empty() {
        return format!("The number `{name}`.");
    }
    let mut noun: Vec<_> = words
        .iter()
        .filter(|word| !matches!(**word, "Id" | "Uuid"))
        .map(|word| word.to_ascii_lowercase())
        .collect();
    let initials: String = noun.iter().filter_map(|word| word.chars().next()).collect();
    // Spaces are things of Mission Control, and that word is a name.
    if words.first() == Some(&"Space") {
        "Space".clone_into(&mut noun[0]);
    }
    let noun = noun.join(" ");
    let small_noun = noun.to_ascii_lowercase();
    let said = name.replace('_', " ").replace('.', "'s ");
    if name == initials || format!(" {small_noun}").contains(&format!(" {said}")) {
        return format!("The {noun}.");
    }
    if noun.is_empty() {
        return format!("The {said}.");
    }
    if format!(" {small_noun}s").ends_with(&format!(" {said}")) {
        return format!("The {noun}s.");
    }
    if said == "id" {
        return format!("The id of the {noun}.");
    }
    if is_list {
        return format!("The {said}.");
    }
    let article = if noun.ends_with('s') {
        ""
    } else if noun.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an "
    } else {
        "a "
    };
    format!("The {said}, {article}{noun}.")
}

/// Several things in a sentence.
pub(crate) fn listing<T: AsRef<str>>(items: &[T], last_word: &str) -> String {
    let items: Vec<_> = items.iter().map(AsRef::as_ref).collect();
    match items[..] {
        [] => String::new(),
        [only] => only.to_owned(),
        [ref others @ .., last] => format!("{} {last_word} {last}", others.join(", ")),
    }
}

/// `display_state` for `DisplayState`.
pub(crate) fn snake(name: &str) -> String {
    let mut snake = String::new();
    let mut is_behind_small = false;
    for letter in name.chars() {
        if is_behind_small && letter.is_ascii_uppercase() {
            snake.push('_');
        }
        is_behind_small = letter.is_ascii_lowercase();
        snake.extend(letter.to_lowercase());
    }
    snake
}

/// Small numbers as words.
pub(crate) fn number_word(number: u64) -> String {
    match number {
        1 => "one".to_owned(),
        2 => "two".to_owned(),
        3 => "three".to_owned(),
        4 => "four".to_owned(),
        6 => "six".to_owned(),
        8 => "eight".to_owned(),
        _ => number.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_goes_on_after_a_colon() {
        for (text, wanted) in [
            ("The thing.", "the thing."),
            ("Mission Control has it.", "Mission Control has it."),
            ("A1 is one.", "A1 is one."),
            ("Any", "any"),
            ("`thing` is one.", "`thing` is one."),
            ("Gets it.", "Gets it."),
            ("", ""),
        ] {
            assert_eq!(uncapitalized(text.into()).as_str(), wanted);
        }
        assert_eq!(
            uncapitalized_summary("Gets it.".into()).as_str(),
            "gets it."
        );
        assert_eq!(
            uncapitalized_summary("Dock has it.".into()).as_str(),
            "Dock has it."
        );
    }

    #[test]
    fn a_condition_goes_on_after_the_status() {
        for (when, wanted) in [
            ("Not known.", "for a reason that is not known."),
            ("For `kind` 3: it is taken.", "for `kind` 3: it is taken."),
            ("Dock has it.", "if Dock has it."),
            ("There is none.", "if there is none."),
        ] {
            assert_eq!(condition(when.into()).as_str(), wanted);
        }
    }

    #[test]
    fn a_field_without_a_text_has_its_name_and_type() {
        for (name, kind, is_list, wanted) in [
            ("x", "i32", false, "The number `x`."),
            ("key_length", "u32", false, "The key length."),
            ("frame.left", "i32", false, "The frame's left."),
            ("window", "WindowId", false, "The window."),
            ("windows", "WindowId", true, "The windows."),
            ("wid", "WindowId", false, "The wid, a window."),
            ("space", "SpaceId", false, "The Space."),
            ("id", "SurfaceId", false, "The id of the surface."),
            ("owner", "EventMask", false, "The owner, an event mask."),
            ("tags", "WindowTags", false, "The window tags."),
            ("set", "WindowTags", false, "The set, window tags."),
            (
                "psn",
                "ProcessSerialNumber",
                false,
                "The process serial number.",
            ),
            ("all", "WindowId", true, "The all."),
        ] {
            assert_eq!(sentence(name, kind, is_list), wanted, "{name}: {kind}");
        }
    }

    #[test]
    fn things_are_listed_as_in_a_sentence() {
        assert_eq!(listing(&["a"], "and"), "a");
        assert_eq!(listing(&["a", "b", "c"], "or"), "a, b or c");
        assert_eq!(snake("DisplayIDState"), "display_idstate");
        assert_eq!(capitalized("one"), "One");
    }
}
