//! Apple's server, its renderer and the connection to WindowServer, and the loop that draws.

use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use anyhow::Context as _;
use sugarplum_models::{ContextId, PixelBox, PixelScale, PixelSize};
use sugarplum_presenter::presenter::{Presenter, PresentsFor};
use sugarplum_sys::darwin::autorelease_pool;
use sugarplum_sys::render_server::{RenderServer, Renderer};
use sugarplum_sys::shm::Pixels;

use crate::bell::Bell;
use crate::windows::{Draw, Drawing, Windows};

/// Apple's renderer, and the server that has the contexts it draws.
struct Apple {
    server: RenderServer,
    renderer: Renderer,
}

impl Draw for Apple {
    fn draw(
        &mut self,
        context: ContextId,
        pixels: &Pixels,
        size: PixelSize,
        scale: PixelScale,
        area: PixelBox,
    ) -> Option<Drawing> {
        // Looked up for each drawing and not kept: a context goes with its app.
        let layers = self.server.context(context)?;
        self.renderer
            .draw(&layers, pixels, size, scale, area)
            .inspect_err(|error| {
                tracing::debug!(context = context.0, ?size, ?area, %error, "layer context not drawn");
            })
            .ok()
            .map(|next| Drawing { next })
    }
}

/// Host Apple's render server, and draw for the WindowServer that listens on `socket`. Returns only if that cannot begin.
pub(crate) fn run(socket: PathBuf) -> anyhow::Result<Infallible> {
    let bell = Arc::new(Bell::default());
    let commits = Arc::clone(&bell);
    let server = RenderServer::start(move |context| commits.committed(context))
        .context("Apple's render server does not run")?;
    let renderer = server
        .renderer()
        .context("Apple's renderer does not work")?;
    let mut apple = Apple { server, renderer };
    tracing::info!(socket = %socket.display(), "render server started");

    let news = Arc::clone(&bell);
    let presenter = Presenter::new(socket, PresentsFor::LayerContexts, move || news.news());
    presenter.ensure_running(tracing::dispatcher::get_default(Clone::clone));
    let mut windows = Windows::default();
    let mut next = None;
    let mut ready = false;
    loop {
        let commits = bell.wait(next);
        let (gone, news) = presenter.take_all();
        let now = Instant::now();
        if let Some(attached) = presenter.attached() {
            if !ready {
                ready = true;
                // The harness waits for this line.
                tracing::info!("render server ready");
            }
            windows.hear(attached.link, &gone, news, now);
        }
        windows.committed(&commits);
        next =
            autorelease_pool(|| windows.draw(now, &mut apple, |message| presenter.submit(message)));
    }
}
