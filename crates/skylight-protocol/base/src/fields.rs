//! The fields that messages of several groups carry: their types, and the values that mean something of their own.

use std::fmt;
use std::time::Duration;

use sugarplum_models::DisplayUuid;

use crate::body::{BodyReader, Codec, Field, InlineText, Text, Words};
use crate::layout::{Number, Shape};
use crate::message::{MessageBuilder, MigError};

/// The preferred position of a status item that has none.
pub const NO_PREFERRED_POSITION: f32 = f32::MAX;

/// A flag that Apple's server reads as a whole word, so that any word but 0 is true, also one whose low byte is 0.
///
/// Most flags are not like this: the server reads their low byte alone, because the client leaves the other three
/// uninitialized. Such a flag is a `bool`. Which of the two a field is can only be told from the stub's comparison: `cmp dword`
/// or `test` of a 32-bit register for this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WideBool(pub bool);

impl Field for WideBool {
    const NUMBER: Number = Number::U32;
    fn from_word(word: u32) -> Self {
        Self(word != 0)
    }
    fn word(self) -> u32 {
        u32::from(self.0)
    }
}

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/Seconds.txt"))]
///
/// It keeps the number as sent beside the time, and is encoded from it: a [`Duration`] rounds to nanoseconds, and cannot hold
/// every `f32`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seconds {
    time: Option<Duration>,
    sent: f32,
}

impl Seconds {
    /// The length of time that an app sends as this many seconds.
    #[must_use]
    pub fn from_secs_f32(sent: f32) -> Self {
        // `f32::max` makes a 0 of NaN, which is no time.
        let time = Duration::try_from_secs_f32(sent.max(0.0))
            .ok()
            .filter(|_| !sent.is_nan());
        Self { time, sent }
    }

    /// The time: zero for a negative number, and `None` for NaN, infinity and a number too large for a [`Duration`].
    #[must_use]
    pub const fn time(self) -> Option<Duration> {
        self.time
    }

    /// The number of seconds as sent, for a log.
    #[must_use]
    pub const fn as_sent(self) -> f32 {
        self.sent
    }
}

impl Field for Seconds {
    const NUMBER: Number = f32::NUMBER;
    fn from_word(word: u32) -> Self {
        Self::from_secs_f32(f32::from_word(word))
    }
    fn word(self) -> u32 {
        self.sent.word()
    }
}

/// [`Codec`] of a length of time as a `u32` of nanoseconds. One that is too long for that is written as the longest.
pub enum Nanoseconds {}

impl Codec<Duration> for Nanoseconds {
    const SHAPE: Shape = Shape::Fixed(u32::RUNS);
    fn read(body: &mut BodyReader<'_>) -> Result<Duration, MigError> {
        let nanoseconds: u32 = body.value()?;
        Ok(Duration::from_nanos(nanoseconds.into()))
    }
    fn write(value: &Duration, message: MessageBuilder) -> MessageBuilder {
        message.value(u32::try_from(value.as_nanos()).unwrap_or(u32::MAX))
    }
}

/// A display as a client names it in text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DisplayIdentifier {
    /// Its UUID, written as Apple writes one.
    Uuid(DisplayUuid),
    /// Any other text, as sent.
    Other(Text),
}

impl DisplayIdentifier {
    /// The display that Apple's server finds by it. `Main` and a UUID of zeros are the main display, and `None` is a text that
    /// names none.
    #[must_use]
    pub fn uuid(&self) -> Option<DisplayUuid> {
        let uuid = match self {
            Self::Uuid(uuid) => *uuid,
            Self::Other(text) => match text.as_str()? {
                "Main" => DisplayUuid::MAIN,
                text => text.parse().ok()?,
            },
        };
        Some(if uuid.into_bytes() == [0; 16] {
            DisplayUuid::MAIN
        } else {
            uuid
        })
    }
}

impl From<Text> for DisplayIdentifier {
    /// A UUID in another form, such as in lower case, is [`Other`](Self::Other), so that every text is written back as it was.
    fn from(text: Text) -> Self {
        match text.as_str().map(str::parse::<DisplayUuid>) {
            Some(Ok(uuid)) if text == uuid.to_string().into() => Self::Uuid(uuid),
            _ => Self::Other(text),
        }
    }
}

impl fmt::Display for DisplayIdentifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Uuid(uuid) => uuid.fmt(f),
            Self::Other(text) => text.fmt(f),
        }
    }
}

impl<const MAX: usize> Codec<DisplayIdentifier> for InlineText<MAX> {
    const SHAPE: Shape = <Self as Codec<Text>>::SHAPE;
    fn read(body: &mut BodyReader<'_>) -> Result<DisplayIdentifier, MigError> {
        <Self as Codec<Text>>::read(body).map(DisplayIdentifier::from)
    }
    fn write(value: &DisplayIdentifier, message: MessageBuilder) -> MessageBuilder {
        match value {
            DisplayIdentifier::Uuid(uuid) => message.string(uuid.to_string()),
            DisplayIdentifier::Other(text) => message.string(text),
        }
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::MessageId;

    use super::*;
    use crate::message::Message;

    #[test]
    fn a_wide_flag_is_its_whole_word_and_a_plain_one_its_low_byte() {
        for (word, wide, plain) in [
            (0, false, false),
            (1, true, true),
            (0x100, true, false),
            (0x8000_0000, true, false),
        ] {
            assert_eq!(WideBool::from_word(word), WideBool(wide), "{word:#x}");
            assert_eq!(bool::from_word(word), plain, "{word:#x}");
        }
        for on in [false, true] {
            assert_eq!(WideBool(on).word(), u32::from(on));
        }
    }

    #[test]
    fn seconds_are_a_duration_and_are_encoded_as_they_were_sent() {
        let nanos = Duration::from_nanos;
        for (sent, time) in [
            (0.0, Some(Duration::ZERO)),
            (-0.0, Some(Duration::ZERO)),
            (-1.0, Some(Duration::ZERO)),
            (f32::NEG_INFINITY, Some(Duration::ZERO)),
            (0.25, Some(nanos(250_000_000))),
            // Numbers a `Duration` rounds: a fraction with no exact nanoseconds, and less than half of one.
            (0.005_000_001, Some(nanos(5_000_001))),
            (1e-12, Some(Duration::ZERO)),
            (f32::MIN_POSITIVE / 2.0, Some(Duration::ZERO)),
            // The most a `Duration` holds is less than 2^64 seconds.
            (2.0f32.powi(63), Some(Duration::from_secs(1 << 63))),
            (2.0f32.powi(64), None),
            (f32::MAX, None),
            (f32::INFINITY, None),
            (f32::NAN, None),
            (-f32::NAN, None),
        ] {
            assert_eq!(Seconds::from_word(sent.to_bits()).time(), time, "{sent}");
        }
        // Every sign and exponent, with the lowest, highest and some other fractions, NaNs with a payload included.
        for top in 0..0x200 {
            for fraction in [0, 1, 0x2a_aaaa, 0x40_0000, 0x55_5555, 0x7f_ffff] {
                let word = (top << 23) | fraction;
                assert_eq!(Seconds::from_word(word).word(), word, "{word:#x}");
            }
        }
    }

    #[test]
    fn nanoseconds_are_a_word() {
        let written = |time: Duration| {
            let message = MessageBuilder::request(MessageId(1)).ndr();
            let message = Nanoseconds::write(&time, message).build();
            let bytes = message.last_chunk().copied().expect("a word");
            let message = Message::parse(&message).expect("a message");
            let mut body = BodyReader::new(&message).expect("a body");
            (u32::from_le_bytes(bytes), Nanoseconds::read(&mut body))
        };
        let longest = Duration::from_nanos(u32::MAX.into());
        for (time, word, read) in [
            (Duration::ZERO, 0, Duration::ZERO),
            (
                Duration::from_nanos(33_333_333),
                33_333_333,
                Duration::from_nanos(33_333_333),
            ),
            (longest, u32::MAX, longest),
            (Duration::from_secs(5), u32::MAX, longest),
        ] {
            assert_eq!(written(time), (word, Ok(read)));
        }
    }

    #[test]
    fn a_displays_identifier_is_its_uuid_or_any_other_text() {
        let main = "FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF";
        for (text, want) in [
            (main, DisplayIdentifier::Uuid(DisplayUuid::MAIN)),
            ("Main", DisplayIdentifier::Other("Main".into())),
            (
                &main.to_lowercase(),
                DisplayIdentifier::Other(main.to_lowercase().into()),
            ),
        ] {
            let identifier = DisplayIdentifier::from(Text::from(text));
            assert_eq!(identifier, want);
            assert_eq!(identifier.to_string(), text);
        }
    }

    #[test]
    fn a_displays_identifier_names_the_display_apples_server_finds() {
        let uuid = |text: &str| DisplayIdentifier::from(Text::from(text)).uuid();
        let other: DisplayUuid = "A4DA117B-2067-4430-8001-000000000001".parse().unwrap();
        assert_eq!(uuid(&other.to_string()), Some(other));
        assert_eq!(uuid(&other.to_string().to_lowercase()), Some(other));
        for main in ["Main", "00000000-0000-0000-0000-000000000000"] {
            assert_eq!(uuid(main), Some(DisplayUuid::MAIN));
        }
        for none in ["", "main", "Displays"] {
            assert_eq!(uuid(none), None);
        }
    }
}
