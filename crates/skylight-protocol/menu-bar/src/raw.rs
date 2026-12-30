//! The attributes of [`SetMenuBars`] as it is laid out, and how the request is decoded and
//! encoded.

use color::AlphaColor;
use sugarplum_models::{MessageId, WindowId};
use sugarplum_skylight_protocol_base::body::{BodyReader, Codec, OutOfLineStructures};
use sugarplum_skylight_protocol_base::message::{Message, MessageBuilder, MigError};
use sugarplum_skylight_protocol_base::routine::RequestMessage;
use zerocopy::little_endian::{F32, I32, U32};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use super::{MenuBarAttributes, SetMenuBars};

/// A boolean as the client sends it: one byte, the only one the stub reads, and padding.
#[derive(Clone, Copy, FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct RawBool {
    value: u8,
    pad: [u8; 3],
}

impl RawBool {
    const fn get(self) -> bool {
        self.value != 0
    }
}

impl From<bool> for RawBool {
    fn from(value: bool) -> Self {
        Self {
            value: value.into(),
            pad: [0; 3],
        }
    }
}

/// The attributes: the message body after the number of bars.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct RawAttributes {
    full_screen_fill_window: U32,
    full_screen_apple_window: U32,
    filter: U32,
    active_material: I32,
    inactive_material: I32,
    title_material: I32,
    title_tint: [F32; 4],
    has_hidden_bar: RawBool,
    right_to_left: RawBool,
    increased_contrast: RawBool,
    reduce_transparency: RawBool,
}
const _: () = assert!(size_of::<RawAttributes>() == 56);

impl From<&RawAttributes> for MenuBarAttributes {
    fn from(raw: &RawAttributes) -> Self {
        Self {
            full_screen_fill_window: WindowId(raw.full_screen_fill_window.get()),
            full_screen_apple_window: WindowId(raw.full_screen_apple_window.get()),
            filter: raw.filter.get(),
            active_material: raw.active_material.get(),
            inactive_material: raw.inactive_material.get(),
            title_material: raw.title_material.get(),
            title_tint: AlphaColor::new(raw.title_tint.map(F32::get)),
            has_hidden_bar: raw.has_hidden_bar.get(),
            right_to_left: raw.right_to_left.get(),
            increased_contrast: raw.increased_contrast.get(),
            reduce_transparency: raw.reduce_transparency.get(),
        }
    }
}

impl From<&MenuBarAttributes> for RawAttributes {
    fn from(attributes: &MenuBarAttributes) -> Self {
        Self {
            full_screen_fill_window: attributes.full_screen_fill_window.0.into(),
            full_screen_apple_window: attributes.full_screen_apple_window.0.into(),
            filter: attributes.filter.into(),
            active_material: attributes.active_material.into(),
            inactive_material: attributes.inactive_material.into(),
            title_material: attributes.title_material.into(),
            title_tint: attributes.title_tint.components.map(F32::new),
            has_hidden_bar: attributes.has_hidden_bar.into(),
            right_to_left: attributes.right_to_left.into(),
            increased_contrast: attributes.increased_contrast.into(),
            reduce_transparency: attributes.reduce_transparency.into(),
        }
    }
}

impl RequestMessage for SetMenuBars {
    const ID: MessageId = MessageId(29490);
    type Reply = ();

    /// A region that ends in part of a bar is `MIG_TYPE_ERROR` too. (The stub lets it, but the client never sends one.)
    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let mut body = BodyReader::with_regions(message, 1)?;
        let bars = OutOfLineStructures::read(&mut body)?;
        let attributes: RawAttributes = body.fixed()?;
        body.finish()?;
        Ok(Self {
            bars,
            attributes: (&attributes).into(),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let message = MessageBuilder::request(Self::ID).ndr();
        OutOfLineStructures::write(&self.bars, message)
            .fixed(&RawAttributes::from(&self.attributes))
            .build()
    }
}
