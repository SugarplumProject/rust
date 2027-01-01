//! The tags and the named properties of a window.

use std::time::Duration;

use sugarplum_models::{ReturnCode, WindowId};
use sugarplum_skylight_protocol::window::{
    DeleteWindowProperty, GetWindowProperty, GetWindowPropertyReply, GetWindowTags,
    GetWindowTagsReply, PropertyValue, SetWindowListTags, SetWindowProperty,
};

use crate::limits::{MAX_PROPERTIES_PER_CONNECTION, MAX_PROPERTIES_PER_WINDOW, MAX_PROPERTY_BYTES};
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::Reason;
use crate::skylight::window::handler::{WindowHandler, on_window};
use crate::skylight::window::helpers::fade_duration;
use crate::{Backings, Window, WindowKey};

/// On a list of windows: each one the sender may change is changed; if there is none the request fails, as for an unknown
/// window. An empty list changes nothing and succeeds, as in the stub.
impl Handler for SetWindowListTags {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let owned: Vec<WindowId> = self
            .windows
            .iter()
            .copied()
            .filter(|&wid| cx.server.may_change_window(cx.client, cx.pid, wid))
            .collect();
        if owned.is_empty() && !self.windows.is_empty() {
            return Err(Reason::OtherWindows(self.windows.len()).with(ReturnCode::CG_FAILURE));
        }
        for wid in owned {
            cx.server
                .set_window_tags((cx.pid, wid), self.tags, self.clear);
        }
        Ok(())
    }
}

impl WindowHandler for GetWindowTags {
    on_window!(Read, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let win = cx.server.window(key);
        let tags = win.map(Window::tags).unwrap_or_default();
        Ok(GetWindowTagsReply { tags })
    }
}

/// Keep the property, and act on the title and the fade ones. A key that is not UTF-8 sets nothing, as on Big Sur, where no string
/// is made of it.
impl WindowHandler for SetWindowProperty {
    on_window!(Change, Stored);

    fn over_limit<B: Backings>(&self, key: WindowKey, cx: &Cx<'_, B>) -> Option<&'static str> {
        let name = self.key.as_str()?;
        let set = cx.server.window(key).map(|win| &win.attributes);
        let size = match &self.value {
            PropertyValue::Other(plist) => plist.len(),
            PropertyValue::String(text) => text.len(),
            PropertyValue::Bool(_) | PropertyValue::Real(_) => 8,
        };
        let held = set.map_or(0, |set| set.properties.len());
        let new = set.is_none_or(|set| !set.properties.contains_key(name));
        let on_connection: usize = cx
            .server
            .scene
            .iter()
            .filter(|win| win.owner() == cx.client)
            .map(|win| win.attributes.properties.len())
            .sum();
        if size > MAX_PROPERTY_BYTES {
            Some("property value bytes")
        } else if new && held >= MAX_PROPERTIES_PER_WINDOW {
            Some("properties per window")
        } else if new && on_connection >= MAX_PROPERTIES_PER_CONNECTION {
            Some("properties per connection")
        } else {
            None
        }
    }

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        tracing::debug!(wid = self.window.0, key = %self.key, "SetWindowProperty");
        let Some(name) = self.key.as_str() else {
            return Ok(());
        };
        match (name, &self.value) {
            ("kCGSWindowTitle", PropertyValue::String(title)) => {
                cx.server.change_title(key, title.clone(), cx.fx);
            }
            // HIToolbox sets the two to 0.236 and true before it orders a menu out, and the second back to false after.
            ("FadeOnOrderOut", value) => {
                let fades = matches!(value, PropertyValue::Bool(true));
                cx.server.scene.set_fade_on_order_out(key, fades);
            }
            ("FadeDuration", PropertyValue::Real(seconds)) => {
                cx.server
                    .scene
                    .set_fade_duration(key, fade_duration(*seconds));
            }
            _ => {}
        }
        cx.server.set_on_window(key, |attributes| {
            attributes.properties.insert(name.to_owned(), self.value);
        });
        Ok(())
    }
}

/// What was set, and nothing for a property that is not. Unlike on Big Sur, every app gets the title of every window: there is no
/// right to record the screen here.
impl WindowHandler for GetWindowProperty {
    on_window!(Read, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let Some(name) = self.key.as_str() else {
            return Err(Reason::PropertyKey(self.key).with(ReturnCode::CG_FAILURE));
        };
        let set = cx.server.window(key).map(|win| &win.attributes.properties);
        let value = set.and_then(|set| set.get(name));
        Ok(GetWindowPropertyReply {
            value: value.map(PropertyValue::to_plist).unwrap_or_default(),
        })
    }
}

/// Deleting a property the server acts on puts that state back to its default through the setter's own function. No property has a
/// key that is not UTF-8.
impl WindowHandler for DeleteWindowProperty {
    on_window!(Change, Stored);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        tracing::debug!(wid = self.window.0, key = %self.key, "DeleteWindowProperty");
        let Some(name) = self.key.as_str() else {
            return Ok(());
        };
        match name {
            "kCGSWindowTitle" => cx.server.change_title(key, String::new(), cx.fx),
            "FadeOnOrderOut" => cx.server.scene.set_fade_on_order_out(key, false),
            "FadeDuration" => cx.server.scene.set_fade_duration(key, Duration::ZERO),
            _ => {}
        }
        cx.server.set_on_window(key, |attributes| {
            attributes.properties.remove(name);
        });
        Ok(())
    }
}
