//! Texts for the documentation. Each knows which parts of the definitions it shows, so that a part that is in no documentation is
//! found, even if another place says the same.

mod comment;
mod words;

pub(crate) use comment::{Paragraph, as_comment, as_file};
pub(crate) use words::{
    capitalized, condition, known, listing, number_word, sentence, snake, uncapitalized,
    uncapitalized_summary,
};

use std::collections::BTreeSet;
use std::ops::{Add, AddAssign};

/// A part of the definitions that the documentation has to show, as [`Places`](crate::model::Places) numbers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Place(pub(crate) usize);

/// A text, and the places in the definitions of what it says.
///
/// Whoever writes a text from others takes their places along, because [`said!`] and the methods here do. So it is not possible to
/// use the words of a part without its place, only to say something in its stead, with [`showing`](Self::showing).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Text {
    text: String,
    shown: BTreeSet<Place>,
}

/// Puts texts, strings and characters together.
macro_rules! said {
    ($($part:expr),+ $(,)?) => {{
        let mut all = $crate::text::Text::default();
        $(all += $part;)+
        all
    }};
}
pub(crate) use said;

impl Text {
    pub(crate) fn as_str(&self) -> &str {
        &self.text
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// The places of what it says.
    pub(crate) const fn shown(&self) -> &BTreeSet<Place> {
        &self.shown
    }

    /// The same, which says what is at this place in words of its own.
    #[must_use]
    pub(crate) fn showing(mut self, place: Place) -> Self {
        self.shown.insert(place);
        self
    }

    /// The same, which also shows what another text does.
    #[must_use]
    pub(crate) fn showing_all(mut self, other: &Self) -> Self {
        self.shown.extend(&other.shown);
        self
    }

    /// The same thing in other words.
    #[must_use]
    pub(crate) fn reworded(self, words: impl FnOnce(&str) -> String) -> Self {
        Self {
            text: words(&self.text),
            shown: self.shown,
        }
    }

    /// The texts with something between them.
    pub(crate) fn joined(texts: impl IntoIterator<Item = Self>, between: &str) -> Self {
        let mut all = Self::default();
        for (index, text) in texts.into_iter().enumerate() {
            if index > 0 {
                all += between;
            }
            all += text;
        }
        all
    }

    /// The texts that are not empty, as sentences.
    pub(crate) fn sentences(texts: impl IntoIterator<Item = Self>) -> Self {
        Self::joined(texts.into_iter().filter(|text| !text.is_empty()), " ")
    }
}

impl From<&str> for Text {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

impl From<String> for Text {
    fn from(text: String) -> Self {
        Self {
            text,
            shown: BTreeSet::new(),
        }
    }
}

impl AddAssign<&str> for Text {
    fn add_assign(&mut self, other: &str) {
        self.text.push_str(other);
    }
}

impl AddAssign<&String> for Text {
    fn add_assign(&mut self, other: &String) {
        self.text.push_str(other);
    }
}

impl AddAssign<String> for Text {
    fn add_assign(&mut self, other: String) {
        self.text.push_str(&other);
    }
}

impl AddAssign<&Self> for Text {
    fn add_assign(&mut self, other: &Self) {
        self.text.push_str(&other.text);
        self.shown.extend(&other.shown);
    }
}

impl AddAssign for Text {
    fn add_assign(&mut self, other: Self) {
        self.text.push_str(&other.text);
        self.shown.extend(other.shown);
    }
}

impl<T> Add<T> for Text
where
    Self: AddAssign<T>,
{
    type Output = Self;

    fn add(mut self, other: T) -> Self {
        self += other;
        self
    }
}
