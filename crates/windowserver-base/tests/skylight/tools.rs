//! The harness's tools: screenshots and the window list.

use sugarplum_ipc::Hello;
use sugarplum_ipc::render_server::FromRenderServer;
use sugarplum_ipc::tool::{FromTool, ToTool};
use sugarplum_models::{
    BufferId, ConnectionId, FrameNumber, Pid, PixelSize, Rows, ScreenshotError, ScreenshotFlags,
};
use sugarplum_windowserver_base::{Delivery, Outgoing, ToClient, WindowServer};

use crate::support::{SharedMemory, client_with_window, render_server, server};

const APP: u32 = 1900;

fn screenshot(name: &str) -> FromTool {
    FromTool::Screenshot {
        name: name.into(),
        flags: ScreenshotFlags::CURSOR,
    }
}

fn window_list(name: &str) -> FromTool {
    FromTool::WindowList { name: name.into() }
}

/// A new connection that has said that it is a tool's. Any process's may.
fn tool(server: &mut WindowServer<SharedMemory>) -> ConnectionId {
    let socket = server.connect(None).unwrap();
    let fx = server.handle(socket, Hello::Tool);
    assert!(fx.deliveries.is_empty() && fx.close.is_none());
    socket
}

/// The one message in the effects, which must be for the tool and answer its request.
fn refusal(fx: &Outgoing, tool: ConnectionId) -> ScreenshotError {
    assert!(fx.screenshots.is_empty() && fx.window_lists.is_empty());
    let [Delivery { to, message, .. }] = &fx.deliveries[..] else {
        panic!("one answer expected: {:?}", fx.deliveries)
    };
    assert_eq!(*to, tool);
    match message {
        ToClient::Tool(ToTool::Screenshot(Err(error)))
        | ToClient::Tool(ToTool::WindowList(Err(error))) => *error,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_bad_file_name_is_answered_at_once() {
    let mut server = server();
    let tool = tool(&mut server);
    for message in [screenshot("../a.png"), window_list("../w.json")] {
        let fx = server.handle(tool, message);
        assert_eq!(refusal(&fx, tool), ScreenshotError::Name);
    }
}

#[test]
fn a_tool_gets_its_answer_and_is_not_taken_for_an_app() {
    let mut server = server();
    let (app, wid) = client_with_window(&mut server, APP);
    let tool = tool(&mut server);

    let fx = server.handle(tool, screenshot("a.png"));
    assert!(fx.deliveries.is_empty(), "{:?}", fx.deliveries);
    let request = &fx.screenshots[0];
    assert_eq!(request.name.as_str(), "a.png");
    assert!(request.wants_cursor() && !request.wants_output());
    let size = PixelSize::new(1280, 800);
    let answer = request.answer(Ok(size));
    assert_eq!(answer.to, tool);
    assert_eq!(answer.message, ToClient::Tool(ToTool::Screenshot(Ok(size))));

    let fx = server.handle(tool, window_list("w.json"));
    assert!(fx.deliveries.is_empty(), "{:?}", fx.deliveries);
    let request = &fx.window_lists[0];
    assert_eq!(request.name.as_str(), "w.json");
    let list: serde_json::Value = serde_json::from_str(&request.json).unwrap();
    assert_eq!((&list["count"], request.count), (&1.into(), 1));
    assert_eq!(list["windows"][0]["number"], wid.0);
    let answer = request.answer(Ok(()));
    assert_eq!(answer.to, tool);
    assert_eq!(answer.message, ToClient::Tool(ToTool::WindowList(Ok(1))));

    // The app's process still has the one connection, and goes with it.
    assert_eq!(server.pid_of(tool), None);
    let _ = server.disconnect(app);
    assert!(!server.is_connected(Pid(APP)));
}

#[test]
fn the_render_server_may_not_ask_and_a_frame_of_another_client_is_dropped() {
    let mut server = server();
    let (app, wid) = client_with_window(&mut server, APP);
    let presenting = render_server(&mut server);
    for message in [screenshot("a.png"), window_list("w.json")] {
        let fx = server.handle(presenting, message);
        assert!(fx.deliveries.is_empty());
        assert!(fx.screenshots.is_empty() && fx.window_lists.is_empty());
        assert_eq!(fx.close, Some(presenting));
    }
    let stranger = server.connect(None).unwrap();
    let tool = tool(&mut server);
    for sender in [app, stranger, tool] {
        let frame = FromRenderServer::Flush {
            wid,
            buffer: BufferId(1),
            frame: FrameNumber(1),
            rows: Rows::NONE,
        };
        let fx = server.handle(sender, frame);
        assert!(fx.deliveries.is_empty() && !fx.redraw);
        assert_eq!(fx.close, Some(sender));
    }
}
