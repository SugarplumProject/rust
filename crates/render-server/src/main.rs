//! `sugarplum-render-server`: hosts Apple's CoreAnimation render server, `com.apple.CARenderServer`, and draws the windows that
//! show layer contexts of it, for WindowServer to show. It runs as a launchd job, which declares the service.
//!
//! An app commits its layers to Apple's server, which QuartzCore runs on a thread of its own in this process. The app tells
//! WindowServer which context fills a window and which ones its surfaces show, and WindowServer tells this process. The main
//! thread draws: it sleeps until an app commits, WindowServer says something or an animation goes on, and then draws the
//! [windows](windows::Windows) that are due.
//!
//! A context that is shown inside a layer of another one is only drawn with the one that WindowServer names: a commit to
//! it alone is not noticed.

#![forbid(unsafe_code)]

#[cfg(target_os = "macos")]
mod bell;
#[cfg(target_os = "macos")]
mod host;
#[cfg(target_os = "macos")]
mod pace;
#[cfg(target_os = "macos")]
mod windows;

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    use std::process::ExitCode;

    use sugarplum_paths as paths;

    let _guard = match sugarplum_logging::init(paths::render_server_log().as_ref()) {
        Ok(guard) => guard,
        Err(error) => {
            eprintln!("could not start logging: {error}");
            return ExitCode::FAILURE;
        }
    };
    let Err(error) = host::run(paths::render_server_socket().into_path_buf());
    tracing::error!(error = format!("{error:#}"), "render server stopped");
    ExitCode::FAILURE
}

#[cfg(not(target_os = "macos"))]
fn main() -> std::process::ExitCode {
    eprintln!("sugarplum-render-server runs on macOS, inside Darling");
    std::process::ExitCode::FAILURE
}
