//! What the render server knows of the windows that show layer contexts. It cannot see them change, so it is told.
//!
//! No request says that it changed something here. [`WindowServer::tell_render_server`] looks at every window once a client's
//! message is handled, and what is not as the render server was last told goes out.

use std::collections::BTreeMap;

use sugarplum_ipc::ServerMessage;
use sugarplum_models::{DisplayConfig, WindowId, WindowLayers};

use crate::connection::PresentsFor;
use crate::operations::expected_frame;
use crate::{Backings, Outgoing, Window, WindowServer};

/// The windows as the render server was last told of them.
#[derive(Debug, Default)]
pub(crate) struct ToldLayers {
    windows: BTreeMap<WindowId, WindowLayers>,
}

/// What the render server does not know yet.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct LayerNews {
    /// The windows that show no layer context any more, or are gone.
    pub gone: Vec<WindowId>,
    /// The windows that show other contexts than it knows of, or take other frames.
    pub changed: Vec<WindowLayers>,
}

impl ToldLayers {
    /// Forget everything: there is no render server, or a new one.
    pub fn clear(&mut self) {
        self.windows.clear();
    }

    /// Take the windows that show layer contexts now, and return what is new in them.
    pub fn update(&mut self, now: impl IntoIterator<Item = WindowLayers>) -> LayerNews {
        let now: BTreeMap<_, _> = now.into_iter().map(|layers| (layers.wid, layers)).collect();
        if now == self.windows {
            return LayerNews::default();
        }
        let before = std::mem::replace(&mut self.windows, now);
        let gone = before.keys().filter(|wid| !self.windows.contains_key(wid));
        let changed = self.windows.iter();
        let changed = changed.filter(|(wid, layers)| before.get(wid) != Some(layers));
        LayerNews {
            gone: gone.copied().collect(),
            changed: changed.map(|(_, layers)| layers.clone()).collect(),
        }
    }
}

impl<B: Backings> WindowServer<B> {
    /// Tell the render server, if there is one, what is new in the windows that show layer contexts. A window that shows none
    /// any more keeps its last frame, but its shared buffers go, and what its Mach client flushes counts again.
    pub(crate) fn tell_render_server(&mut self, fx: &mut Outgoing) {
        /// What the render server draws into a window, and the frames that the window takes. `None` if it shows no layer context.
        fn window_layers(win: &Window, display: DisplayConfig) -> Option<WindowLayers> {
            let contexts: Vec<_> = win.shown_contexts().collect();
            (!contexts.is_empty()).then(|| WindowLayers {
                wid: win.wid(),
                size: expected_frame(win, display).unwrap_or_default(),
                scale: display.window_scale(win.resolution()),
                contexts,
            })
        }

        let Some(render_server) = self.connections.presenter_of(PresentsFor::LayerContexts) else {
            return;
        };
        let display = self.display();
        let windows = self.scene.iter();
        let news = self
            .told_layers
            .update(windows.filter_map(|win| window_layers(win, display)));
        for wid in news.gone {
            // Not if the app's own presenter draws the window now.
            let key = self.find_window(wid).map(Window::key).filter(|&key| {
                let pair = self.shared_buffers.pair(key);
                pair.is_none_or(|pair| pair.presenter == render_server)
            });
            if let Some(key) = key {
                self.drop_window_buffers(key, fx);
                if let Some(win) = self.scene.get_mut(key) {
                    win.client_backing.presented = false;
                }
            }
            fx.send(render_server, ServerMessage::WindowGone { wid });
        }
        for layers in news.changed {
            fx.send(render_server, ServerMessage::WindowLayers(layers));
        }
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{ContextArea, ContextId, PixelScale, PixelSize, ShownContext};

    use super::*;

    fn layers(wid: u32, contexts: &[u32]) -> WindowLayers {
        let own = |&context| ShownContext {
            context: ContextId(context),
            area: ContextArea::Window,
        };
        WindowLayers {
            wid: WindowId(wid),
            size: PixelSize::new(4, 3),
            scale: PixelScale::new(1.0),
            contexts: contexts.iter().map(own).collect(),
        }
    }

    #[test]
    fn only_what_is_new_is_news() {
        let mut told = ToldLayers::default();
        assert_eq!(told.update([]), LayerNews::default());
        let first = [layers(5, &[1]), layers(6, &[2, 3])];
        let news = told.update(first.clone());
        assert_eq!((news.gone, news.changed), (vec![], first.to_vec()));
        assert_eq!(told.update(first), LayerNews::default());
        // One goes, one comes, and in one the contexts have another order.
        let next = [layers(6, &[3, 2]), layers(7, &[1])];
        let news = told.update(next.clone());
        assert_eq!(
            (news.gone, news.changed),
            (vec![WindowId(5)], next.to_vec())
        );
        // Another render server knows none of them.
        told.clear();
        assert_eq!(told.update(next.clone()).changed, next);
    }
}
