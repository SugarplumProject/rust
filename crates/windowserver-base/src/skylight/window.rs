//! Apple's window routines.
//!
//! A routine about one window implements [`WindowHandler`](handler::WindowHandler), which checks that the window is
//! there and that the sender may do what it asks. The handler calls the method of [`WindowServer`](crate::WindowServer)
//! that does it, or reads the window's state. What nothing acts on is stored in the window's
//! [`WindowAttributes`](crate::WindowAttributes), so a getter returns what was set.

mod appearance;
mod events;
mod handler;
mod helpers;
mod lifetime;
mod lists;
mod ordering;
mod ownership;
mod placement;
mod properties;
mod shape;

use sugarplum_skylight_protocol::window::{WindowCall, WindowReply};

use crate::Backings;
use crate::skylight::handler::{Cx, dispatch};
use crate::skylight::refusal::Refusal;

pub(super) fn window_call<B: Backings>(
    call: WindowCall,
    cx: &mut Cx<'_, B>,
) -> Result<WindowReply, Refusal> {
    dispatch!(call, cx, WindowCall => WindowReply {
        SetWindowListTags,
        TerminateWindow,
        OrderWindow,
        OrderWindowList,
        TransactionCommitAsync,
        TransactionCommitSync,
        FindWindow,
        WindowRoutingRecordsForScreenLocation,
        GetWindowSnappingRects2,
        BlockWindowOrdering,
        SetMouseFocusWindow,
        CreateWindow,
        GetWindowShmemReference,
        ShapeWindow,
        GetWindowShapeBounds,
        GetWindowTransform,
        SetWindowTransform,
        GetScreenRectForWindow,
        SetWindowWarp,
        SetWindowListAlpha,
        GetWindowAlpha,
        SetWindowLevel,
        GetWindowLevel,
        GetWindowTags,
        SetWindowResolution,
        GetWindowResolution,
        SetWindowHasAlpha,
        GetWindowHasAlpha,
        GetWindowDepth,
        WindowIsOrderedIn,
        GetWindowColorProfile,
        PackagesEnableWindowOcclusionNotifications,
        GetWindowMovementGroup,
        AddWindowToWindowMovementGroup,
        RemoveWindowFromWindowMovementGroup,
        ClearWindowMovementGroup,
        GetWindowOrderingGroup,
        AddWindowToWindowOrderingGroup,
        RemoveWindowFromWindowOrderingGroup,
        SetWindowProperty,
        GetWindowProperty,
        GetWindowOwner,
        GetWindowRightHolder,
        WindowIDArrayIsDefaultScreenCapturable,
        CopyManagedDisplayForWindow,
        MoveWindowOnMatchingDisplayChangedSeed,
        SetWindowOriginRelativeToWindow,
        SetWindowRegionInline,
        DeleteWindowRegion,
        OrderFrontConditionally,
        DoDeferredOrdering,
        ReorderWindows,
        DeleteWindowProperty,
        SetWindowOpaqueShape,
        SetWindowEventShape,
        WindowSetShadowProperties,
        SetWindowCornerMask,
        SetWindowEventMask,
        SetWindowIsOneShot,
        SetWindowColorProfile,
        SetWindowShadowParametersWithStretch,
        WindowSetActiveShadowLegacy,
        SetWindowHasKeyAppearance,
        SetWindowHasMainAppearance,
        SetWindowLayerContext,
        WindowSetTrustedForObscuring,
        PackagesSetWindowConstraints,
        PackagesGetWindowConstraints,
        GetOnScreenWindowCount,
        GetWindowListWithTags,
    })
}
