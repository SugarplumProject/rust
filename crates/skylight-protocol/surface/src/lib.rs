//! The routines of a window's surfaces: layers of a window that each show something of its own, such as what CoreAnimation
//! draws in a context. Dock draws all of its windows this way.
//!
//! Layouts are from the disassembly of the server stubs in SkyLight 20G1443 and agree with the Big Sur recording
//! `goal27-mig-dock`, in which Dock restarts twice: the sample counts are from there. No recording has [`RemoveSurface`],
//! [`RemoveAllSurfaces`] or [`SetSurfaceResolution`].

#![forbid(unsafe_code)]

mod generated {
    include!(concat!(env!("OUT_DIR"), "/generated.rs"));
}
mod replies;
mod requests;

use sugarplum_models::{DisplayId, LayerContextId, WindowId};
use sugarplum_skylight_protocol_base::{newtype, wire};

pub use generated::*;
pub use replies::*;
pub use requests::*;

/// What a surface shows: a kind and an id, whose type the kind decides. The names are ours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceContent {
    /// Kind 1: another window.
    Window(WindowId),
    /// Kind 2: a display.
    Display(DisplayId),
    /// Kind 4: a `CAContext`, the only one in the samples.
    LayerContext(LayerContextId),
    /// Any other kind, with the id as sent: [`NOTHING`](Self::NOTHING), [`REFUSED`](Self::REFUSED), or one that the server
    /// takes and that changes nothing.
    Other {
        /// The kind.
        kind: u32,
        /// The id, which means nothing.
        id: u32,
    },
}

impl SurfaceContent {
    /// The kind of no content, which ends a binding.
    pub const NOTHING: u32 = SurfaceContentKind::NOTHING.0;
    /// The kind that the server refuses with status 1001.
    pub const REFUSED: u32 = 3;

    /// The content of a kind and an id.
    const fn from_words(kind: SurfaceContentKind, id: u32) -> Self {
        match kind {
            SurfaceContentKind::WINDOW => Self::Window(WindowId(id)),
            SurfaceContentKind::DISPLAY => Self::Display(DisplayId(id)),
            SurfaceContentKind::LAYER_CONTEXT => Self::LayerContext(LayerContextId(id)),
            SurfaceContentKind(kind) => Self::Other { kind, id },
        }
    }

    /// Its kind and its id.
    const fn words(self) -> (SurfaceContentKind, u32) {
        match self {
            Self::Window(window) => (SurfaceContentKind::WINDOW, window.0),
            Self::Display(display) => (SurfaceContentKind::DISPLAY, display.0),
            Self::LayerContext(context) => (SurfaceContentKind::LAYER_CONTEXT, context.0),
            Self::Other { kind, id } => (SurfaceContentKind(kind), id),
        }
    }
}

include!(concat!(env!("OUT_DIR"), "/generated/SurfaceContentKind.rs"));

wire!(newtype Field: SurfaceContentKind);

#[cfg(test)]
mod tests;
