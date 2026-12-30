//! Cursors: the names they are registered by, their images, and showing and hiding them.

mod requests;

use sugarplum_skylight_protocol_base::wire;

pub use crate::_generated::cursors::{replies::*, *};
pub use requests::*;

wire!(newtype Field: CursorSeed);

/// One drawing of a cursor, among the pixels of a [`RegisterCursorImages`]. A cursor has one for each scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorImage {
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels, of all frames together.
    pub height: u32,
    /// Its first pixel.
    pub first: u32,
    /// How many pixels it has: the width times the height in every sample. The server does not read it.
    pub count: u32,
}

impl CursorImage {
    /// Whether the image lies inside `pixels` pixels.
    const fn fits(self, pixels: usize) -> bool {
        let end = (self.width as u64 * self.height as u64).checked_add(self.first as u64);
        matches!(end, Some(end) if end <= pixels as u64)
    }
}

impl From<[u32; 4]> for CursorImage {
    fn from([width, height, first, count]: [u32; 4]) -> Self {
        Self {
            width,
            height,
            first,
            count,
        }
    }
}

impl From<CursorImage> for [u32; 4] {
    fn from(image: CursorImage) -> Self {
        [image.width, image.height, image.first, image.count]
    }
}

#[cfg(test)]
mod tests {
    use euclid::{point2, size2};
    use sugarplum_skylight_protocol_base::fields::Seconds;
    use sugarplum_skylight_protocol_base::message::{Message, MigError};
    use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

    use super::*;
    use crate::tests::{assert_recorded, words};

    /// Dock's cursor for the app switcher, as recorded in `goal27-mig-dock`, without its pixels.
    fn docks_cursor() -> RegisterCursorImages {
        let image = |size: u32, first| CursorImage {
            width: size,
            height: size,
            first,
            count: size * size,
        };
        RegisterCursorImages {
            name: "com.apple.cursor.13".into(),
            for_session: true,
            make_current: true,
            size: size2(32.0, 32.0),
            hot_spot: point2(13.0, 8.0),
            frames: 1,
            frame_time: Seconds::from_secs_f32(0.0),
            images: vec![image(32, 0), image(64, 32 * 32)],
            pixels: vec![0; 0x5000],
        }
    }

    #[test]
    fn a_cursor_is_registered_as_recorded() {
        let cursor = docks_cursor();
        let size = Message::parse(&cursor.encode()).unwrap().header.size;
        assert_eq!(size, 152);
        let name = b"com.apple.cursor.13\0".as_chunks().0.iter();
        let recorded: Vec<_> = [0, 0x14]
            .into_iter()
            .chain(name.map(|&word| u32::from_le_bytes(word)))
            .chain([1, 1, 0x4200_0000, 0x4200_0000, 0x4150_0000, 0x4100_0000])
            .chain([1, 0, 8, 0x20, 0x20, 0, 0x400, 0x40, 0x40, 0x400, 0x1000])
            .chain([0x1400])
            .collect();
        assert_recorded(&cursor, &recorded);
        let reply = ReplyMessage::encode(&RegisterCursorImagesReply {
            seed: CursorSeed(14),
        });
        assert_eq!((reply.len(), words(&reply)), (40, vec![0, 14]));
    }

    #[test]
    fn a_cursors_images_lie_inside_its_pixels() {
        let decode = |image: CursorImage| {
            let cursor = RegisterCursorImages {
                images: vec![image],
                ..docks_cursor()
            };
            let bytes = cursor.encode();
            RegisterCursorImages::decode(&Message::parse(&bytes).unwrap()).map(|_| ())
        };
        let image = |width, height, first| CursorImage {
            width,
            height,
            first,
            count: 0,
        };
        assert_eq!(decode(image(0x1400, 1, 0)), Ok(()), "all of the pixels");
        for outside in [
            image(0x1400, 1, 1),
            image(1, 1, u32::MAX),
            image(u32::MAX, u32::MAX, u32::MAX),
        ] {
            let refused = Err(MigError::CgIllegalArgument);
            assert_eq!(decode(outside), refused, "{outside:?}");
        }
    }
}
