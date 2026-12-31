//! A message body, field by field: what the stubs read after the NDR record, and how it is written.
//!
//! [`BodyReader`] reads a request's fields in order and [`MessageBuilder`] has the matching method for each:
//!
//! | Read | Write | On the wire |
//! | --- | --- | --- |
//! | [`BodyReader::new`] | [`MessageBuilder::ndr`] | the NDR record, whose contents are not checked |
//! | [`BodyReader::value`] | [`MessageBuilder::value`] | one [`Words`] value |
//! | [`BodyReader::fixed`] | [`MessageBuilder::fixed`] | one `zerocopy` type, without an NDR record of its own |
//! | [`BodyReader::list`] | [`MessageBuilder::list`] | a count, then that many [`Words`] values |
//! | [`BodyReader::bytes`] | [`MessageBuilder::bytes`] | a count, then that many bytes, padded to four |
//! | [`BodyReader::string`] | [`MessageBuilder::string`] | an offset word, then counted bytes with a NUL in them |
//! | [`BodyReader::region`] | [`MessageBuilder::counted_region`] | a count, whose bytes are in the next out-of-line descriptor |
//!
//! # Codecs
//!
//! A [`Codec`] is the way one field of a message is laid out, for the `request!` and `reply!` macros:
//!
//! | Codec | Field | On the wire |
//! | --- | --- | --- |
//! | [`Plain`] | [`Words`] | its words |
//! | [`NoneIs`] | [`Option`] of [`Words`] | its words, or the number that means that there is none |
//! | [`Nanoseconds`](crate::fields::Nanoseconds) | [`Duration`](std::time::Duration) | a `u64` of nanoseconds |
//! | [`InlineText`] | [`Text`] and types made from it, such as [`DisplayIdentifier`](crate::fields::DisplayIdentifier) | an inline string |
//! | [`List`] | [`Vec`] of [`Words`] | a count, then the values |
//! | [`InlineBytes`] | [`Vec<u8>`] | counted bytes, padded to four |
//! | [`InlineRegion`] | [`Region`] | counted bytes, padded to four |
//! | [`OutOfLine`] | [`Vec<u8>`] and types made from it, such as [`PropertyList`](crate::formats::plist::PropertyList), [`Region`], `window::PropertyValue` | a count, whose bytes are out of line |
//! | [`OutOfLineUnits`] | [`Vec<u8>`] | a count of units of some bytes, which are out of line |
//! | [`OutOfLineList`] | [`Vec`] of [`Words`] | a count, whose values are out of line |
//! | [`OutOfLineSized`] | [`Vec`] of [`Words`] | a size in bytes, whose values are out of line |
//! | [`OutOfLineStructures`] | [`Vec`] of [`Words`] | a count, whose values are out of line and nothing else |
//!
//! # Descriptors
//!
//! Every stub that takes descriptors refuses a request by the same three rules, in this order:
//!
//! 1. A message that is not complex, has another number of descriptors than the routine, or has the wrong size is
//!    `MIG_BAD_ARGUMENTS`.
//! 2. A descriptor of another kind than the routine's is `MIG_TYPE_ERROR`: one that is not out-of-line memory, or not a port
//!    sent with `MOVE_SEND`.
//! 3. An out-of-line region whose size is not the count in the body is `MIG_TYPE_ERROR`.
//!
//! [`BodyReader::with_regions`] and [`BodyReader::with_ports`] check the descriptors of rules 1 and 2, and
//! [`BodyReader::finish`] the message's size and rule 3. What a region holds is the routine's own business, so a decoder
//! looks at that last.
//!
//! The stubs search a string for its NUL only after those three rules, so `finish` also refuses one without it. They refuse no
//! string for its encoding. What a routine does with one that is not UTF-8 is its own business, so a [`Text`] keeps what was sent.
//!
//! A stub refuses a request that is not exactly as long as its fields say, so a decoder ends with
//! [`BodyReader::finish`]. The rules are from the disassembly of the server stubs in SkyLight 20G1443;
//! `meta/tests/stub_errors.rs` names the stubs and tests each rule.

use std::fmt;

use euclid::{Length, Point2D, Rect, Size2D, Transform2D};
use sugarplum_models::{
    AppearanceTheme, BackingType, ColorSpaceId, ConnectionId, DisplayChangedSeed, DisplayId,
    DisplayUuid, DockOrientation, DockReason, EventFlags, EventMask, EventNumber, FrontOptions,
    GroupOrdering, HostTime, HotKeyId, KeyFocusId, KeyFocusOptions, LayerContextId, OrderMode, Pid,
    PixelScale, PortHandle, ProcessSerialNumber, RowBytes, ShowHideOperation, SpaceId, SpaceMask,
    SpaceType, StructuralRegionId, StructuralRegionType, SurfaceId, TransformPlacement, UpdateSeed,
    UserId, VirtualKeycode, WindowId, WindowLevel, WindowRole, WindowTags,
};
use zerocopy::FromBytes;
use zerocopy::little_endian::{U32, U64};

use crate::formats::region::Region;
use crate::layout::{FieldLayout, Number, Run, Shape, words};
use crate::message::{Descriptor, Disposition, Message, MessageBuilder, MigError, NdrRecord};
use crate::wire;

/// One word of a request or reply, as the type it carries.
pub trait Field: Copy {
    /// The number that the word holds.
    const NUMBER: Number;
    /// Read the word.
    fn from_word(word: u32) -> Self;
    /// The word.
    fn word(self) -> u32;
}

/// A request field of one or more words, as the type it carries: every [`Field`] is one word, and a process serial number,
/// an event's time, a structural region id, a Space id or a window's tags are two, and a display's UUID and a
/// size of two `f64`s are four.
pub trait Words: Sized {
    /// The numbers in the field, in their order.
    const RUNS: &'static [Run];
    /// How many words the field takes.
    const WORDS: usize = words(Self::RUNS);
    /// Read the field's words from `body`.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the body ends before the field does.
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError>;
    /// Append the field's words to `message`.
    #[must_use]
    fn write(self, message: MessageBuilder) -> MessageBuilder;
}

impl<T: Field> Words for T {
    const RUNS: &'static [Run] = &[Run::one(T::NUMBER)];
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        body.fixed::<U32>().map(|word| Self::from_word(word.get()))
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.fixed(&U32::new(self.word()))
    }
}

/// Values of one word each.
impl<T: Field, const N: usize> Words for [T; N] {
    const RUNS: &'static [Run] = &[Run::of_words(T::NUMBER, N)];
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        let words: [U32; N] = body.fixed()?;
        Ok(words.map(|word| T::from_word(word.get())))
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.fixed(&self.map(|value| U32::new(value.word())))
    }
}

/// A point: x, then y.
impl<T: Field, U> Words for Point2D<T, U> {
    const RUNS: &'static [Run] = <[T; 2]>::RUNS;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        body.value::<[T; 2]>().map(Self::from)
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value(self.to_array())
    }
}

/// A rectangle: x, y, the width and the height.
impl<T: Field, U> Words for Rect<T, U> {
    const RUNS: &'static [Run] = <[T; 4]>::RUNS;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        let [x, y, width, height] = body.value()?;
        Ok(Self::new(
            euclid::point2(x, y),
            euclid::size2(width, height),
        ))
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        let Self { origin, size } = self;
        message.value([origin.x, origin.y, size.width, size.height])
    }
}

/// A transform: its six numbers in the order of a `CGAffineTransform`.
impl<Src, Dst> Words for Transform2D<f32, Src, Dst> {
    const RUNS: &'static [Run] = <[f32; 6]>::RUNS;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        body.value().map(Self::from_array)
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value(self.to_array())
    }
}

/// A process serial number: the high word, then the low.
impl Words for ProcessSerialNumber {
    const RUNS: &'static [Run] = <[u32; 2]>::RUNS;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        Ok(Self {
            high: body.value()?,
            low: body.value()?,
        })
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value(self.high).value(self.low)
    }
}

/// A 64-bit value: its low word, then its high.
impl Words for u64 {
    const RUNS: &'static [Run] = &[Run::one(Number::U64)];
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        body.fixed::<U64>().map(U64::get)
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.fixed(&U64::new(self))
    }
}

/// A 64-bit fraction: the low word of its bits, then the high. Every bit pattern is kept, also that of a NaN.
impl Words for f64 {
    const RUNS: &'static [Run] = &[Run::one(Number::F64)];
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        body.value().map(Self::from_bits)
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value(self.to_bits())
    }
}

/// A rectangle of doubles: x, y, the width and the height.
impl<U> Words for Rect<f64, U> {
    const RUNS: &'static [Run] = &[Run {
        number: Number::F64,
        times: 4,
    }];
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        let origin = euclid::point2(body.value()?, body.value()?);
        Ok(Self::new(origin, body.value()?))
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        let Self { origin, size } = self;
        message.value(origin.x).value(origin.y).value(size)
    }
}

/// A size: the width, then the height.
impl<T: Field, U> Words for Size2D<T, U> {
    const RUNS: &'static [Run] = <[T; 2]>::RUNS;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        body.value::<[T; 2]>().map(Self::from)
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value(self.to_array())
    }
}

/// A size of doubles: the width, then the height.
impl<U> Words for Size2D<f64, U> {
    const RUNS: &'static [Run] = &[Run {
        number: Number::F64,
        times: 2,
    }];
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        Ok(Self::new(body.value()?, body.value()?))
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value(self.width).value(self.height)
    }
}

/// An event's time: its nanoseconds as a `u64`.
impl Words for HostTime {
    const RUNS: &'static [Run] = u64::RUNS;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        body.value().map(Self::from_nanos)
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value(self.as_nanos())
    }
}

wire!(newtype u64: StructuralRegionId, SpaceId, WindowRole);
wire!(bitflags u64: WindowTags);

/// A Space's type, as an `i32`. Any other number than those of the types is refused.
impl Words for SpaceType {
    const RUNS: &'static [Run] = i32::RUNS;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        let kind = Self(body.value()?);
        kind.is_known()
            .then_some(kind)
            .ok_or(MigError::BadArguments)
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value(i32::from(self))
    }
}

/// A display's UUID: its 16 bytes, in the order it is written.
impl Words for DisplayUuid {
    const RUNS: &'static [Run] = &[Run {
        number: Number::U8,
        times: 16,
    }];
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        body.fixed().map(Self::from_bytes)
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.fixed(&self.into_bytes())
    }
}

impl Field for u32 {
    const NUMBER: Number = Number::U32;
    fn from_word(word: u32) -> Self {
        word
    }
    fn word(self) -> u32 {
        self
    }
}
/// The low byte of its word. The other three are not read, and are sent as 0.
impl Field for u8 {
    const NUMBER: Number = Number::U8;
    fn from_word(word: u32) -> Self {
        word as Self
    }
    fn word(self) -> u32 {
        self.into()
    }
}
impl Field for i32 {
    const NUMBER: Number = Number::I32;
    fn from_word(word: u32) -> Self {
        word as i32
    }
    fn word(self) -> u32 {
        self as u32
    }
}
impl Field for f32 {
    const NUMBER: Number = Number::F32;
    fn from_word(word: u32) -> Self {
        Self::from_bits(word)
    }
    fn word(self) -> u32 {
        self.to_bits()
    }
}
/// A number of points.
impl<T: Field, U> Field for Length<T, U> {
    const NUMBER: Number = T::NUMBER;
    fn from_word(word: u32) -> Self {
        Self::new(T::from_word(word))
    }
    fn word(self) -> u32 {
        self.get().word()
    }
}
/// An `f32` on the wire.
impl Field for PixelScale {
    const NUMBER: Number = Number::F32;
    fn from_word(word: u32) -> Self {
        Self::new(f64::from(f32::from_word(word)))
    }
    fn word(self) -> u32 {
        (self.get() as f32).word()
    }
}
/// A flag is its low byte: the other three are not initialized. One that is a whole word is a [`WideBool`](crate::fields::WideBool).
impl Field for bool {
    const NUMBER: Number = Number::U8;
    fn from_word(word: u32) -> Self {
        word & 0xff != 0
    }
    fn word(self) -> u32 {
        u32::from(self)
    }
}
/// The low half of its word, such as a UTF-16 unit or a Mac virtual key code, which is all the stubs read.
impl Field for u16 {
    const NUMBER: Number = Number::U16;
    fn from_word(word: u32) -> Self {
        word as Self
    }
    fn word(self) -> u32 {
        self.into()
    }
}
impl Field for GroupOrdering {
    const NUMBER: Number = Number::I32;
    fn from_word(word: u32) -> Self {
        i32::from_word(word).into()
    }
    fn word(self) -> u32 {
        i32::from(self).word()
    }
}
wire!(newtype Field:
    AppearanceTheme,
    BackingType,
    EventNumber,
    Pid,
    ConnectionId,
    DisplayId,
    DisplayChangedSeed,
    DockOrientation,
    DockReason,
    KeyFocusId,
    UpdateSeed,
    ColorSpaceId,
    LayerContextId,
    SurfaceId,
    OrderMode,
    StructuralRegionType,
    HotKeyId,
    RowBytes,
    ShowHideOperation,
    TransformPlacement,
    UserId,
    VirtualKeycode,
    WindowId,
    WindowLevel,
);
wire!(bitflags Field: EventFlags, EventMask, FrontOptions, KeyFocusOptions, SpaceMask);

/// Reads the fields of a message body in order, from after the NDR record.
#[derive(Clone, Debug)]
pub struct BodyReader<'a> {
    rest: &'a [u8],
    /// The out-of-line regions no field has taken yet: `None` for one that is not inside the message's blob.
    regions: std::vec::IntoIter<Option<&'a [u8]>>,
    /// Whether a region's size was not its count.
    mismatched: bool,
    /// The first error that a stub finds only after it has compared the sizes, for [`finish`](Self::finish).
    refused: Option<MigError>,
}

impl<'a> BodyReader<'a> {
    /// A reader at the first field of `message`, which has no descriptors. The NDR record before the field is skipped:
    /// nothing reads its contents.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the message has descriptors or no room for an NDR record.
    pub fn new(message: &Message<'a>) -> Result<Self, MigError> {
        Self::with_regions(message, 0)
    }

    /// A reader at the first field of `message`, whose descriptors are `count` out-of-line regions for
    /// [`region`](Self::region) to take.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the message has another number of descriptors or no room for an NDR record, and
    /// [`MigError::TypeError`] if a descriptor is not out-of-line memory.
    pub fn with_regions(message: &Message<'a>, count: usize) -> Result<Self, MigError> {
        Self::with_descriptors(message, count, |descriptor| {
            matches!(descriptor, Descriptor::Ool { .. })
        })
    }

    /// The ports of `message`, whose descriptors are `N` send rights, and a reader at its first field.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the message has another number of descriptors or no room for an NDR record, and
    /// [`MigError::TypeError`] if a descriptor is not a port sent with `MOVE_SEND`.
    pub fn with_ports<const N: usize>(
        message: &Message<'a>,
    ) -> Result<([PortHandle; N], Self), MigError> {
        let body = Self::with_descriptors(message, N, |descriptor| {
            matches!(
                descriptor,
                Descriptor::Port {
                    disposition: Disposition::MoveSend,
                    ..
                }
            )
        })?;
        // Every descriptor is a port, so none is null here that was not sent as null.
        let ports = std::array::from_fn(|index| message.port(index).unwrap_or(PortHandle::NULL));
        Ok((ports, body))
    }

    /// A reader at the first field of a message with `count` descriptors that are all `wanted`.
    fn with_descriptors(
        message: &Message<'a>,
        count: usize,
        wanted: impl Fn(&Descriptor) -> bool,
    ) -> Result<Self, MigError> {
        if message.descriptors.len() != count {
            return Err(MigError::BadArguments);
        }
        if !message.descriptors.iter().all(wanted) {
            return Err(MigError::TypeError);
        }
        let regions: Vec<_> = (0..count).map(|index| message.region(index)).collect();
        let mut body = Self {
            rest: message.body,
            regions: regions.into_iter(),
            mismatched: false,
            refused: None,
        };
        body.fixed::<NdrRecord>()?;
        Ok(body)
    }

    /// The next field, as a type with a fixed layout.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the body ends before the field does.
    pub fn fixed<T: FromBytes>(&mut self) -> Result<T, MigError> {
        let (value, rest) = T::read_from_prefix(self.rest).map_err(|_| MigError::BadArguments)?;
        self.rest = rest;
        Ok(value)
    }

    /// The next field, as the type its words carry.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the body ends before the field does.
    pub fn value<T: Words>(&mut self) -> Result<T, MigError> {
        T::read(self)
    }

    /// A list: a count of at most `max`, then that many values.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the count is larger than `max` or the body ends before the list does.
    pub fn list<T: Words>(&mut self, max: usize) -> Result<Vec<T>, MigError> {
        let count = self.count(max)?;
        if count > self.rest.len() / (T::WORDS * size_of::<U32>()) {
            return Err(MigError::BadArguments);
        }
        (0..count).map(|_| self.value()).collect()
    }

    /// Inline bytes: a count of at most `max`, then that many bytes and their padding to four.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the count is larger than `max` or the body ends before the padding does.
    pub fn bytes(&mut self, max: usize) -> Result<&'a [u8], MigError> {
        let count = self.count(max)?;
        self.padded(count).map(|padded| &padded[..count])
    }

    /// An inline string: an offset word, which no stub reads, then a count of at most `max` and that many bytes, padded to
    /// four. The count includes the NUL. The string ends at the first NUL, which may be in the padding.
    ///
    /// The stubs look for the NUL up to the end of the message or of the longest string, so they also take one from the
    /// fields that follow. This is stricter on purpose: only a malformed message can tell.
    ///
    /// The stubs look for it only after they have compared the sizes, so a string without one reads as empty here and is
    /// refused by [`finish`](Self::finish). So call `finish` before using the string.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the count is larger than `max` or the body ends before the padding does.
    pub fn string(&mut self, max: usize) -> Result<Text, MigError> {
        let _offset: u32 = self.value()?;
        let count = self.count(max)?;
        let padded = self.padded(count)?;
        let end = padded.iter().position(|&byte| byte == 0);
        if end.is_none() {
            self.refused.get_or_insert(MigError::BadArguments);
        }
        Ok(Text(padded[..end.unwrap_or_default()].to_vec()))
    }

    /// The next out-of-line region, whose size the next field counts in units of `unit` bytes. A size that is not a multiple
    /// of `unit` is rounded down, as the stub of `CopySpacesForWindows` does.
    ///
    /// A region of another size reads as no bytes and is refused by [`finish`](Self::finish), because the stubs compare the
    /// message's size first. So call `finish` before refusing a region for what it holds.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the body ends before the count does.
    pub fn region(&mut self, unit: usize) -> Result<&'a [u8], MigError> {
        let count = self.value::<u32>()? as usize;
        let bytes = self
            .regions
            .next()
            .flatten()
            .filter(|bytes| bytes.len() / unit == count);
        self.mismatched |= bytes.is_none();
        Ok(bytes.unwrap_or_default())
    }

    /// End the body: a stub refuses a request that is longer than its fields, and one with a region that is not as long as
    /// its count, and only then looks at its strings.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if any bytes are left, then [`MigError::TypeError`] if the size of a
    /// [`region`](Self::region) was not its count, and then what was wrong with a [`string`](Self::string).
    pub fn finish(self) -> Result<(), MigError> {
        if !self.rest.is_empty() {
            Err(MigError::BadArguments)
        } else if self.mismatched {
            Err(MigError::TypeError)
        } else {
            self.refused.map_or(Ok(()), Err)
        }
    }

    /// A count that is at most `max`.
    fn count(&mut self, max: usize) -> Result<usize, MigError> {
        let count = self.value::<u32>()? as usize;
        if count > max {
            return Err(MigError::BadArguments);
        }
        Ok(count)
    }

    /// The region in these bytes. What is none is refused by [`finish`](Self::finish), after the sizes, which are compared first.
    fn region_in<U>(&mut self, bytes: &[u8]) -> Region<U> {
        Region::decode(bytes).unwrap_or_else(|_| {
            self.refused.get_or_insert(MigError::BadArguments);
            Region::default()
        })
    }

    /// The next `count` bytes with their padding to four.
    fn padded(&mut self, count: usize) -> Result<&'a [u8], MigError> {
        // `None` for a count so large that padding it overflows.
        let (padded, rest) = count
            .checked_next_multiple_of(size_of::<U32>())
            .and_then(|len| self.rest.split_at_checked(len))
            .ok_or(MigError::BadArguments)?;
        self.rest = rest;
        Ok(padded)
    }
}

/// Reads a reply back, which only the tests do: they take a recorded one apart and compare its bytes with what is encoded
/// from the values. It is here because the fields of a reply are known only to its type and to `reply!`.
#[derive(Clone, Debug)]
pub struct ReplyReader<'a> {
    /// The ports that are fields and that no field has taken yet.
    ports: std::vec::IntoIter<PortHandle>,
    /// The body, after the NDR record and the status.
    pub body: BodyReader<'a>,
}

impl<'a> ReplyReader<'a> {
    /// What `fields` makes of `message`, a reply whose layout is `layout`.
    ///
    /// # Errors
    ///
    /// Returns [`MigError::BadArguments`] if the message has another size or number of descriptors, and
    /// [`MigError::TypeError`] if a descriptor is not the one in the layout.
    pub fn read<T>(
        message: &Message<'a>,
        layout: &[FieldLayout],
        fields: impl FnOnce(&mut Self) -> Result<T, MigError>,
    ) -> Result<T, MigError> {
        let wanted = layout
            .iter()
            .filter(|field| matches!(field.shape, Shape::Port(_) | Shape::Memory { .. }));
        if message.descriptors.len() != wanted.clone().count() {
            return Err(MigError::BadArguments);
        }
        let mut ports = Vec::new();
        let mut regions = Vec::new();
        for (index, field) in wanted.enumerate() {
            match (field.shape, message.descriptors[index]) {
                (
                    Shape::Port(wanted),
                    Descriptor::Port {
                        handle,
                        disposition,
                    },
                ) if disposition == wanted => ports.extend(field.name.map(|_| handle)),
                (Shape::Memory { .. }, Descriptor::Ool { .. }) => {
                    regions.push(message.region(index));
                }
                _ => return Err(MigError::TypeError),
            }
        }
        let mut body = BodyReader {
            rest: message.body,
            regions: regions.into_iter(),
            mismatched: false,
            refused: None,
        };
        if !layout
            .iter()
            .all(|field| matches!(field.shape, Shape::Port(_)))
        {
            body.fixed::<NdrRecord>()?;
        }
        if layout.contains(&FieldLayout::STATUS) {
            body.value::<i32>()?;
        }
        let mut reader = Self {
            ports: ports.into_iter(),
            body,
        };
        let reply = fields(&mut reader)?;
        reader.body.finish()?;
        Ok(reply)
    }

    /// The next port that is a field.
    pub fn port(&mut self) -> PortHandle {
        self.ports.next().unwrap_or(PortHandle::NULL)
    }
}

/// A text as it was sent, which is not always UTF-8: the bytes of an inline string up to its first NUL.
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Text(Vec<u8>);

impl Text {
    /// The text, or `None` if it is not UTF-8, of which `CFStringCreateWithCString` makes no string.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        str::from_utf8(&self.0).ok()
    }

    /// Whether it has no bytes.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl AsRef<[u8]> for Text {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl From<&str> for Text {
    fn from(text: &str) -> Self {
        Self(text.into())
    }
}

impl From<String> for Text {
    fn from(text: String) -> Self {
        Self(text.into_bytes())
    }
}

/// With U+FFFD for what is not UTF-8.
impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&String::from_utf8_lossy(&self.0))
    }
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\"{}\"", self.0.escape_ascii())
    }
}

/// The fields of a body, each as [`BodyReader`] reads it.
impl MessageBuilder {
    /// Append the NDR record, which comes before the first field.
    #[must_use]
    pub fn ndr(self) -> Self {
        self.fixed(&NdrRecord::LITTLE_ENDIAN)
    }

    /// Append a field as its words.
    #[must_use]
    pub fn value(self, value: impl Words) -> Self {
        value.write(self)
    }

    /// Append a list: the count, then the values.
    #[must_use]
    pub fn list<T: Words + Copy>(self, values: &[T]) -> Self {
        values
            .iter()
            .fold(self.value(values.len() as u32), |message, &value| {
                message.value(value)
            })
    }

    /// Append inline bytes: the count, then the bytes, padded to four.
    #[must_use]
    pub fn bytes(self, bytes: &[u8]) -> Self {
        let padding = bytes.len().next_multiple_of(size_of::<U32>()) - bytes.len();
        self.value(bytes.len() as u32)
            .body(bytes)
            .body(&[0; size_of::<U32>()][..padding])
    }

    /// Append an inline string: an offset word of 0, then the text and its NUL as counted bytes.
    #[must_use]
    pub fn string(self, text: impl AsRef<[u8]>) -> Self {
        self.value(0u32).bytes(&[text.as_ref(), &[0]].concat())
    }

    /// Append an out-of-line region: a descriptor with the bytes, and a count of units of `unit` bytes in the body.
    #[must_use]
    pub fn counted_region(self, bytes: &[u8], unit: usize) -> Self {
        self.region(bytes).value((bytes.len() / unit) as u32)
    }
}

/// How one field of a message is laid out, for the `request!` and `reply!` macros: what the field is on the wire, where `T` is what it is
/// in the type. A codec is only named, so it has no values.
pub trait Codec<T> {
    /// What the field takes on the wire, which is what `read` takes and `write` appends.
    const SHAPE: Shape;
    /// Read the field from `body`.
    ///
    /// An out-of-line region of another size than its count reads as no bytes, which must not be an error here: it is
    /// refused at the end of the body ([`BodyReader::region`]).
    ///
    /// # Errors
    ///
    /// Returns the error the stub would reply.
    fn read(body: &mut BodyReader<'_>) -> Result<T, MigError>;
    /// Append the field to `message`.
    #[must_use]
    fn write(value: &T, message: MessageBuilder) -> MessageBuilder;
}

/// [`Codec`] of a fixed number of words, which is a field's if it names no other.
pub enum Plain {}

impl<T: Words + Copy> Codec<T> for Plain {
    const SHAPE: Shape = Shape::Fixed(T::RUNS);
    fn read(body: &mut BodyReader<'_>) -> Result<T, MigError> {
        body.value()
    }
    fn write(value: &T, message: MessageBuilder) -> MessageBuilder {
        message.value(*value)
    }
}

/// [`Codec`] of one number, of which `NONE` means that there is none. `NONE` has the number's bits, those of a float too, and no
/// more bits than the number.
pub enum NoneIs<const NONE: u64> {}

impl<T: Words + Copy, const NONE: u64> Codec<Option<T>> for NoneIs<NONE> {
    const SHAPE: Shape = {
        assert!(
            matches!(T::RUNS, [Run { times: 1, .. }]),
            "it is not one number"
        );
        Shape::Fixed(T::RUNS)
    };
    fn read(body: &mut BodyReader<'_>) -> Result<Option<T>, MigError> {
        let mut ahead = body.clone();
        let is_none = match T::RUNS {
            [
                Run {
                    number: Number::U8, ..
                },
            ] => u64::from(ahead.value::<u8>()?) == NONE,
            _ if T::WORDS == 1 => u64::from(ahead.value::<u32>()?) == NONE,
            _ => ahead.value::<u64>()? == NONE,
        };
        if is_none {
            *body = ahead;
            return Ok(None);
        }
        body.value().map(Some)
    }
    fn write(value: &Option<T>, message: MessageBuilder) -> MessageBuilder {
        match value {
            Some(value) => message.value(*value),
            None if T::WORDS == 1 => message.value(NONE as u32),
            None => message.value(NONE),
        }
    }
}

/// [`Codec`] of an inline string of at most `MAX` bytes with its NUL.
pub enum InlineText<const MAX: usize> {}

impl<const MAX: usize> Codec<Text> for InlineText<MAX> {
    const SHAPE: Shape = Shape::Text { max: MAX };
    fn read(body: &mut BodyReader<'_>) -> Result<Text, MigError> {
        body.string(MAX)
    }
    fn write(value: &Text, message: MessageBuilder) -> MessageBuilder {
        message.string(value)
    }
}

/// [`Codec`] of a list of at most `MAX` values.
pub enum List<const MAX: usize> {}

impl<T: Words + Copy, const MAX: usize> Codec<Vec<T>> for List<MAX> {
    const SHAPE: Shape = Shape::List {
        item: T::RUNS,
        max: MAX,
    };
    fn read(body: &mut BodyReader<'_>) -> Result<Vec<T>, MigError> {
        body.list(MAX)
    }
    fn write(value: &Vec<T>, message: MessageBuilder) -> MessageBuilder {
        message.list(value)
    }
}

/// [`Codec`] of at most `MAX` bytes in the body, as they are.
pub enum InlineBytes<const MAX: usize> {}

impl<const MAX: usize> Codec<Vec<u8>> for InlineBytes<MAX> {
    const SHAPE: Shape = Shape::Bytes { max: MAX };
    fn read(body: &mut BodyReader<'_>) -> Result<Vec<u8>, MigError> {
        body.bytes(MAX).map(<[u8]>::to_vec)
    }
    fn write(value: &Vec<u8>, message: MessageBuilder) -> MessageBuilder {
        message.bytes(value)
    }
}

/// [`Codec`] of a region of at most `MAX` bytes in the body.
pub enum InlineRegion<const MAX: usize> {}

impl<U, const MAX: usize> Codec<Region<U>> for InlineRegion<MAX> {
    const SHAPE: Shape = Shape::Bytes { max: MAX };
    fn read(body: &mut BodyReader<'_>) -> Result<Region<U>, MigError> {
        let bytes = body.bytes(MAX)?;
        Ok(body.region_in(bytes))
    }
    fn write(value: &Region<U>, message: MessageBuilder) -> MessageBuilder {
        message.bytes(&value.encode())
    }
}

/// [`Codec`] of out-of-line bytes, whose count is in the body where the field is.
pub enum OutOfLine {}

/// The bytes as they are: `Vec<u8>` itself, and each type that holds any bytes it is given.
impl<T: From<Vec<u8>> + AsRef<[u8]>> Codec<T> for OutOfLine {
    const SHAPE: Shape = Shape::Memory { unit: 1 };
    fn read(body: &mut BodyReader<'_>) -> Result<T, MigError> {
        body.region(1).map(|bytes| T::from(bytes.to_vec()))
    }
    fn write(value: &T, message: MessageBuilder) -> MessageBuilder {
        message.counted_region(value.as_ref(), 1)
    }
}

impl<U> Codec<Region<U>> for OutOfLine {
    const SHAPE: Shape = Shape::Memory { unit: 1 };
    fn read(body: &mut BodyReader<'_>) -> Result<Region<U>, MigError> {
        let bytes = body.region(1)?;
        Ok(body.region_in(bytes))
    }
    fn write(value: &Region<U>, message: MessageBuilder) -> MessageBuilder {
        message.counted_region(&value.encode(), 1)
    }
}

/// [`Codec`] of out-of-line bytes that the count in the body counts in units of `UNIT` bytes, such as pixels.
pub enum OutOfLineUnits<const UNIT: usize> {}

/// The bytes as they are, also what is left of a size that is not a multiple of the unit.
impl<const UNIT: usize> Codec<Vec<u8>> for OutOfLineUnits<UNIT> {
    const SHAPE: Shape = Shape::Memory { unit: UNIT };
    fn read(body: &mut BodyReader<'_>) -> Result<Vec<u8>, MigError> {
        body.region(UNIT).map(<[u8]>::to_vec)
    }
    fn write(value: &Vec<u8>, message: MessageBuilder) -> MessageBuilder {
        message.counted_region(value, UNIT)
    }
}

/// The bytes of one value.
const fn size_in_bytes<T: Words>() -> usize {
    T::WORDS * size_of::<U32>()
}

/// The values in out-of-line memory. What is left after the last whole one is not read.
fn values_in<T: Words>(bytes: &[u8]) -> Result<Vec<T>, MigError> {
    let values = bytes.chunks_exact(size_in_bytes::<T>());
    values
        .map(|bytes| {
            T::read(&mut BodyReader {
                rest: bytes,
                regions: Vec::new().into_iter(),
                mismatched: false,
                refused: None,
            })
        })
        .collect()
}

/// Append values as out-of-line memory, whose count is in units of `unit` bytes.
fn write_values<T: Words + Copy>(
    values: &[T],
    unit: usize,
    message: MessageBuilder,
) -> MessageBuilder {
    let words = values.iter().fold(
        MessageBuilder::request(sugarplum_models::MessageId(0)),
        |message, &value| message.value(value),
    );
    message.counted_region(words.written(), unit)
}

/// [`Codec`] of out-of-line values, whose number is in the body where the field is.
pub enum OutOfLineList {}

impl<T: Words + Copy> Codec<Vec<T>> for OutOfLineList {
    const SHAPE: Shape = Shape::Memory {
        unit: size_in_bytes::<T>(),
    };
    fn read(body: &mut BodyReader<'_>) -> Result<Vec<T>, MigError> {
        values_in(body.region(size_in_bytes::<T>())?)
    }
    fn write(value: &Vec<T>, message: MessageBuilder) -> MessageBuilder {
        write_values(value, size_in_bytes::<T>(), message)
    }
}

/// [`Codec`] of out-of-line values, whose size in bytes is in the body where the field is.
pub enum OutOfLineSized {}

impl<T: Words + Copy> Codec<Vec<T>> for OutOfLineSized {
    const SHAPE: Shape = Shape::Memory { unit: 1 };
    fn read(body: &mut BodyReader<'_>) -> Result<Vec<T>, MigError> {
        values_in(body.region(1)?)
    }
    fn write(value: &Vec<T>, message: MessageBuilder) -> MessageBuilder {
        write_values(value, 1, message)
    }
}

/// [`Codec`] of out-of-line structures, whose number is in the body where the field is. Memory that ends in a part of one is refused
/// as memory of another size is, with [`MigError::TypeError`], which [`OutOfLineList`] does not do.
pub enum OutOfLineStructures {}

impl<T: Words + Copy> Codec<Vec<T>> for OutOfLineStructures {
    const SHAPE: Shape = <OutOfLineList as Codec<Vec<T>>>::SHAPE;
    fn read(body: &mut BodyReader<'_>) -> Result<Vec<T>, MigError> {
        let bytes = body.region(size_in_bytes::<T>())?;
        body.mismatched |= !bytes.len().is_multiple_of(size_in_bytes::<T>());
        values_in(bytes)
    }
    fn write(value: &Vec<T>, message: MessageBuilder) -> MessageBuilder {
        OutOfLineList::write(value, message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: sugarplum_models::MessageId = sugarplum_models::MessageId(1);

    /// What `read` makes of a body of `fields` after the NDR record.
    fn read<T>(
        fields: &[u8],
        read: impl FnOnce(&mut BodyReader<'_>) -> Result<T, MigError>,
    ) -> Result<T, MigError> {
        let body = [&[0; 8], fields].concat();
        let mut reader = BodyReader::new(&message(&body))?;
        let value = read(&mut reader)?;
        reader.finish()?;
        Ok(value)
    }

    /// A message with this body, which need not be padded as a built one is.
    fn message(body: &[u8]) -> Message<'_> {
        Message {
            header: crate::message::Header {
                bits: crate::message::Bits::empty(),
                size: 0,
                id: ID,
            },
            descriptors: Vec::new(),
            body,
            blob: &[],
        }
    }

    /// The fields that `write` appends, without the NDR record.
    fn written(write: impl FnOnce(MessageBuilder) -> MessageBuilder) -> Vec<u8> {
        let payload = write(MessageBuilder::request(ID).ndr()).build();
        let body = Message::parse(&payload).unwrap().body;
        assert_eq!(body[..8], [0, 0, 0, 0, 1, 0, 0, 0]);
        body[8..].to_vec()
    }

    /// An inline string field with this offset word, count and bytes.
    fn string(offset: u32, count: u32, bytes: &[u8]) -> Vec<u8> {
        [&offset.to_le_bytes(), &count.to_le_bytes(), bytes].concat()
    }

    #[test]
    fn one_number_can_mean_that_there_is_none() {
        fn check<const NONE: u64, T: Words + Copy + PartialEq + std::fmt::Debug>(
            bytes: &[u8],
            value: Option<T>,
        ) {
            let back = read(bytes, NoneIs::<NONE>::read);
            assert_eq!(back, Ok(value));
            let fields = written(|message| NoneIs::<NONE>::write(&value, message));
            assert_eq!(fields, bytes);
        }
        check::<0, u32>(&[0; 4], None);
        check::<0, WindowId>(&[7, 0, 0, 0], Some(WindowId(7)));
        check::<0xffff_ffff, i32>(&[0xff; 4], None);
        check::<0xffff_ffff, i32>(&[0; 4], Some(0));
        check::<0xff, u8>(&[0xff, 0, 0, 0], None);
        check::<0x7f7f_ffff, f32>(&f32::MAX.to_le_bytes(), None);
        check::<0x7f7f_ffff, f32>(&1.5f32.to_le_bytes(), Some(1.5));
        // Both words count.
        check::<0, u64>(&[0; 8], None);
        check::<0, u64>(&[0, 0, 0, 0, 1, 0, 0, 0], Some(1 << 32));
        // Of a byte, what is behind it does not.
        let flag = read(&[0, 9, 9, 9], |body| {
            <NoneIs<0> as Codec<Option<u8>>>::read(body)
        });
        assert_eq!(flag, Ok(None));
        let short = read(&[0; 4], |body| {
            <NoneIs<0> as Codec<Option<u64>>>::read(body)
        });
        assert_eq!(short, Err(MigError::BadArguments));
    }

    #[test]
    fn strings_and_bytes_are_padded_to_four() {
        // The padded length of a text of 0 to 5 bytes, whose NUL is counted.
        for (text, padded) in [
            ("", 4),
            ("a", 4),
            ("ab", 4),
            ("abc", 4),
            ("abcd", 8),
            ("abcde", 8),
        ] {
            let mut want = string(0, text.len() as u32 + 1, text.as_bytes());
            want.resize(8 + padded, 0);
            let fields = written(|message| message.string(text));
            assert_eq!(fields, want, "{text:?}");
            let back = read(&fields, |body| body.string(8));
            assert_eq!(back, Ok(Text::from(text)));
        }
        // Bytes of 0 to 5, and a field after them that starts where the padding ends.
        for (len, padded) in [(0, 0), (1, 4), (2, 4), (3, 4), (4, 4), (5, 8)] {
            let bytes = vec![0xee; len];
            let mut want = (len as u32).to_le_bytes().to_vec();
            want.extend(&bytes);
            want.resize(4 + padded, 0);
            want.extend(7u32.to_le_bytes());
            let fields = written(|message| message.bytes(&bytes).value(7u32));
            assert_eq!(fields, want, "{len} bytes");
            let back = read(&fields, |body| Ok((body.bytes(5)?.to_vec(), body.value()?)));
            assert_eq!(back, Ok((bytes, 7u32)));
        }
    }

    #[test]
    fn values_and_lists_have_their_words_in_the_order_of_the_wire() {
        let process = ProcessSerialNumber { high: 1, low: 2 };
        let time = HostTime::from_nanos(0x4_0000_0003);
        let fields =
            written(|message| message.value(process).value(time).list(&[process, process]));
        assert_eq!(
            <[U32]>::ref_from_bytes(&fields).unwrap(),
            [1, 2, 3, 4, 2, 1, 2, 1, 2]
        );
        let back = read(&fields, |body| {
            Ok((body.value()?, body.value()?, body.list(2)?))
        });
        assert_eq!(back, Ok((process, time, vec![process, process])));
        // A flag is its low byte: the other three are not initialized.
        assert_eq!(read(&[0, 0xaa, 0xaa, 0xaa], |body| body.value()), Ok(false));
        assert_eq!(read(&[1, 0xaa, 0xaa, 0xaa], |body| body.value()), Ok(true));
    }

    #[test]
    fn a_64_bit_fraction_keeps_every_bit() {
        // 220.0, as a client sends it.
        assert_eq!(
            written(|message| message.value(220.0)),
            0x406b_8000_0000_0000_u64.to_le_bytes()
        );
        // A signaling NaN with a payload, a quiet one with a sign, the smallest number and a negative zero.
        for bits in [0x7ff0_0000_dead_beef, 0xfff8_0000_0000_0001, 1, 1 << 63_u64] {
            let fields = written(|message| message.value(f64::from_bits(bits)));
            assert_eq!(fields, bits.to_le_bytes());
            let back = read(&fields, |body| body.value().map(f64::to_bits));
            assert_eq!(back, Ok(bits), "{bits:#x}");
        }
    }

    #[test]
    fn a_size_is_its_width_and_then_its_height() {
        let size = Size2D::<f64, ()>::new(1.0, 2.0);
        let fields = written(|message| message.value(size));
        assert_eq!(fields, [1.0_f64, 2.0].map(f64::to_le_bytes).concat());
        assert_eq!(read(&fields, |body| body.value()), Ok(size));
    }

    #[test]
    fn a_rectangle_of_doubles_is_its_origin_and_then_its_size() {
        let rect = euclid::rect::<f64, ()>(1.0, 2.0, 3.0, 4.0);
        let fields = written(|message| message.value(rect));
        let doubles = [1.0_f64, 2.0, 3.0, 4.0].map(f64::to_le_bytes);
        assert_eq!(fields, doubles.concat());
        assert_eq!(read(&fields, |body| body.value()), Ok(rect));
    }

    #[test]
    fn the_count_of_memory_is_of_bytes_of_units_or_of_values() {
        /// The count that a codec writes for this value, and that it reads the value back from its message.
        fn count<C: Codec<T>, T: PartialEq + fmt::Debug>(value: &T, unit: usize) -> u32 {
            assert_eq!(C::SHAPE, Shape::Memory { unit });
            let payload = C::write(value, MessageBuilder::request(ID).ndr()).build();
            let message = Message::parse(&payload).unwrap();
            let mut body = BodyReader::with_regions(&message, 1).unwrap();
            assert_eq!(C::read(&mut body).as_ref(), Ok(value));
            assert_eq!(body.finish(), Ok(()));
            u32::from_le_bytes(message.body[8..].try_into().unwrap())
        }
        let bytes = vec![7_u8; 11];
        assert_eq!(count::<OutOfLine, _>(&bytes, 1), 11);
        assert_eq!(count::<OutOfLineUnits<4>, _>(&bytes, 4), 2);
        let windows = vec![WindowId(7), WindowId(8)];
        assert_eq!(count::<OutOfLineList, _>(&windows, 4), 2);
        assert_eq!(count::<OutOfLineSized, _>(&windows, 1), 8);
        let spaces = vec![SpaceId(7), SpaceId(1 << 32)];
        assert_eq!(count::<OutOfLineList, _>(&spaces, 8), 2);
        assert_eq!(count::<OutOfLineSized, _>(&spaces, 1), 16);
    }

    #[test]
    fn a_byte_is_the_low_one_of_its_word() {
        assert_eq!(written(|message| message.value(0xab_u8)), [0xab, 0, 0, 0]);
        assert_eq!(read(&[0xab, 1, 2, 3], |body| body.value()), Ok(0xab_u8));
    }

    #[test]
    fn a_wrapped_number_and_a_flag_set_are_carried_as_they_are() {
        let pid = Pid(0xffff_fffe);
        let mask = EventMask::from_bits_retain(0x8000_0001);
        let space = SpaceId(0x4_0000_0003);
        let fields = written(|message| message.value(pid).value(mask).value(space));
        assert_eq!(
            <[U32]>::ref_from_bytes(&fields).unwrap(),
            [0xffff_fffe, 0x8000_0001, 3, 4]
        );
        let back = read(&fields, |body| {
            Ok((body.value()?, body.value()?, body.value()?))
        });
        assert_eq!(back, Ok((pid, mask, space)));
    }

    #[test]
    fn a_count_above_the_limit_or_the_bytes_present_is_refused() {
        let bad = MigError::BadArguments;
        for count in [3, 0x4000_0000, 0x8000_0000, u32::MAX] {
            // Two words follow, whatever the count says, and the limit is no help.
            let fields = [count, 1, 2].map(U32::new);
            let fields = zerocopy::IntoBytes::as_bytes(&fields);
            for max in [2, usize::MAX] {
                let list = read(fields, |body| body.list::<u32>(max));
                assert_eq!(list, Err(bad), "a list of {count:#x}");
                let pairs = read(fields, |body| body.list::<u64>(max));
                assert_eq!(pairs, Err(bad), "a list of {count:#x} pairs");
            }
            let long = string(0, count.saturating_add(6), b"abcd\0\0\0\0");
            for max in [0x80, usize::MAX] {
                assert!(read(&long, |body| body.string(max).map(|_| ())).is_err());
                assert!(read(&long[4..], |body| body.bytes(max).map(|_| ())).is_err());
            }
        }
        // A count at the limit is taken and one above it is not, though its bytes are there.
        let eight = string(0, 8, b"abcdefg\0");
        assert!(read(&eight, |body| body.string(8).map(|_| ())).is_ok());
        assert!(read(&eight[4..], |body| body.bytes(8).map(|_| ())).is_ok());
        assert_eq!(read(&eight, |body| body.string(7).map(|_| ())), Err(bad));
        assert_eq!(
            read(&eight[4..], |body| body.bytes(7).map(|_| ())),
            Err(bad)
        );
        let two = written(|message| message.list(&[1u32, 2]));
        assert_eq!(read(&two, |body| body.list(2)), Ok(vec![1u32, 2]));
        assert_eq!(read(&two, |body| body.list::<u32>(1)), Err(bad));
    }

    #[test]
    fn a_body_that_ends_early_or_late_is_refused() {
        let all = |body: &mut BodyReader<'_>| {
            Ok((
                body.value::<u32>()?,
                body.fixed::<[U32; 2]>()?.map(U32::get),
                body.list::<u32>(4)?,
                body.string(8)?,
                body.bytes(8)?.to_vec(),
            ))
        };
        let fields = written(|message| {
            message
                .value(1u32)
                .fixed(&[2, 3].map(U32::new))
                .list(&[4u32, 5])
                .string("name")
                .bytes(b"bytes")
        });
        let whole = (1, [2, 3], vec![4, 5], Text::from("name"), b"bytes".to_vec());
        assert_eq!(read(&fields, all), Ok(whole));
        // Cut anywhere, inside a field, between two or in the last one's padding.
        for len in 0..fields.len() {
            let cut = read(&fields[..len], all);
            assert_eq!(cut, Err(MigError::BadArguments), "{len} bytes");
        }
        for extra in 1..=4 {
            let long = [&fields[..], &vec![0; extra]].concat();
            assert_eq!(read(&long, all), Err(MigError::BadArguments));
        }
        // No room for the NDR record.
        for len in 0..8 {
            assert!(BodyReader::new(&message(&[0; 8][..len])).is_err());
        }
    }

    #[test]
    fn a_string_ends_at_its_first_nul() {
        let text = |fields: &[u8]| read(fields, |body| body.string(8));
        // The offset word is not read.
        assert_eq!(text(&string(9, 3, b"ab\0\0")), Ok("ab".into()));
        // The NUL is only in the padding.
        assert_eq!(text(&string(0, 3, b"abc\0")), Ok("abc".into()));
        // There is one in the middle.
        assert_eq!(text(&string(0, 6, b"ab\0cd\0\0\0")), Ok("ab".into()));
        // There is none, or no bytes to have one.
        for none in [string(0, 4, b"abcd"), string(0, 0, b"")] {
            assert_eq!(text(&none), Err(MigError::BadArguments));
        }
    }

    #[test]
    fn a_text_that_is_not_utf_8_is_kept_as_it_was_sent() {
        let fields = string(0, 3, b"a\xff\0\0");
        let text: Text = read(&fields, InlineText::<3>::read).unwrap();
        assert_eq!(AsRef::<[u8]>::as_ref(&text), b"a\xff");
        assert_eq!(text.as_str(), None);
        assert_eq!(text.to_string(), "a\u{fffd}");
        assert_eq!(format!("{text:?}"), r#""a\xff""#);
        assert_eq!(written(|message| message.string(&text)), fields);
        // What follows the NUL is not part of the text, so it need not be UTF-8.
        let text = read(&string(0, 4, b"a\0\xff\xff"), InlineText::<4>::read);
        assert_eq!(text, Ok(Text::from("a")));
    }
}
