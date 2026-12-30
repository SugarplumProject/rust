//! How the requests that are types of our own are converted.

use sugarplum_skylight_protocol_base::formats::region::Region;
use sugarplum_skylight_protocol_base::message::MigError;

use super::{BindSurface, BindSurfaceWire, ShapeSurfaceInline, ShapeSurfaceInlineWire};
use crate::SurfaceContent;

/// The content is made from two fields that have another one between them.
impl TryFrom<BindSurfaceWire> for BindSurface {
    type Error = MigError;

    fn try_from(wire: BindSurfaceWire) -> Result<Self, MigError> {
        let BindSurfaceWire {
            window,
            surface,
            kind,
            unknown_44,
            content,
        } = wire;
        Ok(Self {
            window,
            surface,
            content: SurfaceContent::from_words(kind, content),
            unknown_44,
        })
    }
}

impl From<&BindSurface> for BindSurfaceWire {
    fn from(request: &BindSurface) -> Self {
        let &BindSurface {
            window,
            surface,
            content,
            unknown_44,
        } = request;
        let (kind, content) = content.words();
        Self {
            window,
            surface,
            kind,
            unknown_44,
            content,
        }
    }
}

/// The stub answers status 1000 for bytes that are no region, which no codec does, and no bytes are the whole surface.
impl TryFrom<ShapeSurfaceInlineWire> for ShapeSurfaceInline {
    type Error = MigError;

    fn try_from(wire: ShapeSurfaceInlineWire) -> Result<Self, MigError> {
        let ShapeSurfaceInlineWire {
            window,
            surface,
            bounds,
            shape,
        } = wire;
        let shape = (!shape.is_empty())
            .then(|| Region::decode(&shape))
            .transpose()
            .map_err(|_| MigError::CgFailure)?;
        Ok(Self {
            window,
            surface,
            bounds,
            shape,
        })
    }
}

impl From<&ShapeSurfaceInline> for ShapeSurfaceInlineWire {
    fn from(request: &ShapeSurfaceInline) -> Self {
        let ShapeSurfaceInline {
            window,
            surface,
            bounds,
            shape,
        } = request;
        Self {
            window: *window,
            surface: *surface,
            bounds: *bounds,
            shape: shape.as_ref().map_or_else(Vec::new, Region::encode),
        }
    }
}
