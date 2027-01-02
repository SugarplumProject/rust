//! How a window looks: its opacity, resolution, color space and shadow, and the layer context that fills it.

use sugarplum_models::PixelScale;
use sugarplum_skylight_protocol::window::{
    GetWindowAlpha, GetWindowAlphaReply, GetWindowColorProfile, GetWindowColorProfileReply,
    GetWindowDepth, GetWindowDepthReply, GetWindowHasAlpha, GetWindowResolution,
    GetWindowResolutionReply, SetWindowColorProfile, SetWindowHasAlpha, SetWindowHasKeyAppearance,
    SetWindowHasMainAppearance, SetWindowLayerContext, SetWindowListAlpha, SetWindowResolution,
    SetWindowShadowParametersWithStretch, WindowSetActiveShadowLegacy, WindowSetShadowProperties,
};

use crate::limits::MAX_BLOB_BYTES;
use crate::scene::DEFAULT_COLOR_SPACE;
use crate::skylight::handler::{Answer, Cx};
use crate::skylight::window::handler::{WindowHandler, on_window, stored};
use crate::{Backings, Window, WindowKey};

impl WindowHandler for SetWindowListAlpha {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        match self.duration.time() {
            Some(duration) if !self.opacity.is_nan() => {
                cx.fx.redraw |= cx
                    .server
                    .scene
                    .set_window_alpha(key, self.opacity, duration);
            }
            _ => peer_warn!(
                cx.server,
                cx.client,
                "window alpha",
                cid = cx.client.0,
                pid = cx.pid.0,
                wid = self.window.0,
                alpha = self.opacity,
                duration_secs = self.duration.as_sent(),
                "window alpha refused: the opacity or the duration is no usable number"
            ),
        }
        Ok(())
    }
}

/// The opacity that it is drawn with now, also while it fades. Whether Big Sur gives the one that the fade goes to is not known.
impl WindowHandler for GetWindowAlpha {
    on_window!(Read, Answered);

    /// Big Sur's stub answers status 0 and does not write the opacity.
    fn for_missing_window(&self) -> Option<Answer<Self>> {
        Some(Ok(GetWindowAlphaReply { alpha: 0.0 }))
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let alpha = cx.server.window(key).map_or(0.0, Window::alpha);
        Ok(GetWindowAlphaReply { alpha })
    }
}

impl WindowHandler for SetWindowResolution {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.set_window_resolution(key, self.resolution, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}

impl WindowHandler for GetWindowResolution {
    on_window!(Read, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let win = cx.server.window(key);
        let resolution = win.map_or_else(|| PixelScale::new(1.0), Window::resolution);
        Ok(GetWindowResolutionReply { resolution })
    }
}

impl WindowHandler for SetWindowHasAlpha {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.scene.set_window_opaque(key, !self.has_alpha);
        Ok(())
    }
}

impl WindowHandler for GetWindowHasAlpha {
    on_window!(Read, Answered);

    /// Big Sur's stub answers status 0 and does not write the flag.
    fn for_missing_window(&self) -> Option<Answer<Self>> {
        Some(Ok(false))
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(cx.server.window(key).is_some_and(Window::has_alpha))
    }
}

/// Provisional: 4 in 12 of 12 recorded replies.
impl WindowHandler for GetWindowDepth {
    on_window!(Read, Provisional);

    fn handle<B: Backings>(self, _: WindowKey, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(GetWindowDepthReply { depth: 4 })
    }
}

impl WindowHandler for GetWindowColorProfile {
    on_window!(Read, Stored);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let win = cx.server.window(key);
        let color_space = win.map_or(DEFAULT_COLOR_SPACE, |win| win.attributes.color_space);
        Ok(GetWindowColorProfileReply { color_space })
    }
}

impl WindowHandler for SetWindowLayerContext {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.set_layer_context(key, self.context);
        Ok(())
    }
}

stored! {
    Change:
    WindowSetShadowProperties => |held, sent| held.shadow_properties = sent.properties,
        limit (sent.properties.len() > MAX_BLOB_BYTES).then_some("shadow properties bytes");
    SetWindowColorProfile => |held, sent| held.color_space = sent.color_space;
    SetWindowShadowParametersWithStretch => |held, sent| {
        let [a, b, c, d, e, f] = sent.unknown_36;
        held.shadow_parameters = [a, b, c, d, e, f, sent.unknown_60];
    };
    WindowSetActiveShadowLegacy => |held, sent| held.active_shadow = sent.active;
}

stored! {
    Own:
    SetWindowHasKeyAppearance => |held, sent| held.key_appearance = sent.key;
    SetWindowHasMainAppearance => |held, sent| held.main_appearance = sent.main;
}
