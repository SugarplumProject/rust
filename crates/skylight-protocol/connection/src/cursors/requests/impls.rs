//! How the request that registers a cursor is converted.

use sugarplum_skylight_protocol_base::message::MigError;

use super::{RegisterCursorImages, RegisterCursorImagesWire};
use crate::CursorImage;

/// The bytes of a cursor's pixel.
const PIXEL_BYTES: usize = 4;

/// Four words are an image, which has to be inside the pixels (else status 1001). The stub ignores the words after the last whole
/// image.
impl TryFrom<RegisterCursorImagesWire> for RegisterCursorImages {
    type Error = MigError;

    fn try_from(wire: RegisterCursorImagesWire) -> Result<Self, MigError> {
        let RegisterCursorImagesWire {
            name,
            for_session,
            make_current,
            size,
            hot_spot,
            frames,
            frame_time,
            images,
            pixels,
        } = wire;
        let (images, _) = images.as_chunks();
        let images: Vec<_> = images.iter().copied().map(CursorImage::from).collect();
        let held = pixels.len() / PIXEL_BYTES;
        if !images.iter().all(|image| image.fits(held)) {
            return Err(MigError::CgIllegalArgument);
        }
        Ok(Self {
            name,
            for_session,
            make_current,
            size,
            hot_spot,
            frames,
            frame_time,
            images,
            pixels,
        })
    }
}

impl From<&RegisterCursorImages> for RegisterCursorImagesWire {
    fn from(request: &RegisterCursorImages) -> Self {
        let RegisterCursorImages {
            name,
            for_session,
            make_current,
            size,
            hot_spot,
            frames,
            frame_time,
            images,
            pixels,
        } = request;
        let images = images.iter().copied().flat_map(<[u32; 4]>::from);
        Self {
            name: name.clone(),
            for_session: *for_session,
            make_current: *make_current,
            size: *size,
            hot_spot: *hot_spot,
            frames: *frames,
            frame_time: *frame_time,
            images: images.collect(),
            pixels: pixels.clone(),
        }
    }
}
