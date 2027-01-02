//! What WindowServer and the harness's tools send each other. The tools are subcommands of WindowServer itself. One sends
//! [`Hello::Tool`](crate::Hello::Tool) and one request, and reads the answer.

use serde::{Deserialize, Serialize};
use sugarplum_models::{PixelSize, ScreenshotError, ScreenshotFlags};

/// A message from a tool to WindowServer, which takes them from every program that can open its socket.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FromTool {
    /// Save the desktop to a PNG file. Answered with [`Screenshot`](ToTool::Screenshot).
    Screenshot {
        /// The file's name.
        name: String,
        /// What to include.
        flags: ScreenshotFlags,
    },
    /// Save the window list (stacking order, front to back) to a JSON file next to the screenshots. Answered with
    /// [`WindowList`](ToTool::WindowList).
    WindowList {
        /// The file's name.
        name: String,
    },
}

/// A message from WindowServer to a tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToTool {
    /// Answers [`Screenshot`](FromTool::Screenshot): the size of the image that was written.
    Screenshot(Result<PixelSize, ScreenshotError>),
    /// Answers [`WindowList`](FromTool::WindowList): how many windows are in the list that was written.
    WindowList(Result<u32, ScreenshotError>),
}
