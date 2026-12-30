//! What the render server draws into a window: the CoreAnimation layer contexts that the window shows.

use euclid::Rect;
use serde::{Deserialize, Serialize};

use crate::{LayerContextId, PixelScale, PixelSize, WindowId, WindowLocal};

/// The layer contexts that a window shows, and the frames that WindowServer takes of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowLayers {
    /// The window.
    pub wid: WindowId,
    /// The size that a frame must have now. Empty while the window takes none, because it has no extent.
    pub size: PixelSize,
    /// Pixels of a frame per point of the window.
    pub scale: PixelScale,
    /// What to draw, the lowest first.
    pub contexts: Vec<ShownContext>,
}

/// A layer context that a window shows, and where.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownContext {
    /// The context.
    pub context: LayerContextId,
    /// The part of the window that its layers are visible in.
    pub area: ContextArea,
}

/// The part of a window that the layers of a context are visible in. Their origin is the window's whichever part it is: the
/// area only cuts them off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContextArea {
    /// All of it: the context is the window's own.
    Window,
    /// The bounds of the surface that is bound to the context, in points from the top left of the window. They are as the app
    /// sent them: they can be empty, have a negative size or lie outside the window.
    Surface(Rect<i32, WindowLocal>),
}
