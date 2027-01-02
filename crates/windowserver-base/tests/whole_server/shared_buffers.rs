//! The shared buffers of the windows: who gets which, what the server copies out of them and when, and when they go.

use sugarplum_ipc::render_server::{FromRenderServer, ToRenderServer};
use sugarplum_models::{
    BufferId, FrameNumber, LayerContextId, PixelSize, RowBytes, Rows, WindowId, WindowLevel,
};
use sugarplum_windowserver_base::limits::MAX_CONTENT_BYTES_PER_PROCESS;
use sugarplum_windowserver_base::{Backings, ToClient, WindowKey};

use crate::support::{
    Client, Outcome, Server, add_window, connect, create, rect, release, resize, server,
    server_with_scale, set_context, set_resolution, tell_from_render_server,
};

/// The windows of most tests are this big, on a display whose scale is 1.
const SIZE: PixelSize = PixelSize::new(4, 3);
const ROW: usize = 16;

const fn rows(first: u32, count: u32) -> Rows {
    Rows { first, count }
}

fn request(server: &mut Server, window: WindowKey, size: PixelSize) -> ToClient {
    let message = FromRenderServer::RequestBuffers {
        wid: window.1,
        size,
    };
    let fx = tell_from_render_server(server, message);
    assert!(!fx.redraw);
    let [answer] = <[_; 1]>::try_from(fx.deliveries).expect("one answer");
    assert_eq!(answer.descriptors.len(), answer.message.descriptors());
    answer.message
}

/// The buffers that a window gets for frames of `size` pixels.
fn buffers(server: &mut Server, window: WindowKey, size: PixelSize) -> [BufferId; 2] {
    match request(server, window, size) {
        ToClient::RenderServer(ToRenderServer::WindowBuffers {
            wid,
            size: of,
            stride,
            buffers,
        }) => {
            assert_eq!(
                (wid, of, stride),
                (window.1, size, RowBytes::packed(size.width))
            );
            buffers
        }
        other => panic!("no buffers: {other:?}"),
    }
}

/// Present what is in a buffer. Returns whether the server took it, or `None` if it did not answer.
fn present(server: &mut Server, window: WindowKey, buffer: BufferId, rows: Rows) -> Option<bool> {
    let frame = FrameNumber(7);
    let message = FromRenderServer::Flush {
        wid: window.1,
        buffer,
        frame,
        rows,
    };
    let fx = tell_from_render_server(server, message);
    let answer = match &fx.deliveries[..] {
        [] => None,
        [answer] => match answer.message {
            ToClient::RenderServer(ToRenderServer::BufferReleased {
                wid,
                buffer: released,
                frame: of,
                taken,
            }) => {
                assert_eq!((wid, released, of), (window.1, buffer, frame));
                Some(taken)
            }
            ref other => panic!("{other:?}"),
        },
        more => panic!("{more:?}"),
    };
    assert_eq!(fx.redraw, answer == Some(true));
    answer
}

/// A frame with this byte everywhere.
fn fill(server: &Server, buffer: BufferId, size: PixelSize, byte: u8) {
    let bytes = vec![byte; Rows::all(size).bytes(RowBytes::packed(size.width)).len()];
    server.backings().write(buffer, 0, &bytes);
}

/// The first byte of each row of the server's own copy.
fn copied(server: &Server, window: WindowKey) -> Vec<u8> {
    let pixels = server.backings().pixels(window).unwrap_or_default();
    pixels.iter().step_by(ROW).copied().collect()
}

/// A server with a window of a process, and the window's buffers.
fn session() -> (Server, WindowKey, [BufferId; 2]) {
    let mut server = server();
    let app = connect(&mut server, 10);
    let window = create(&mut server, app, SIZE.width, SIZE.height);
    let pair = buffers(&mut server, window, SIZE);
    (server, window, pair)
}

#[test]
fn a_frame_is_copied_when_it_is_presented_and_the_buffer_is_never_read_again() {
    let (mut server, window, [first, second]) = session();
    assert!(copied(&server, window).is_empty());
    fill(&server, first, SIZE, 1);
    assert_eq!(
        present(&mut server, window, first, Rows::all(SIZE)),
        Some(true)
    );
    // Whatever is written from here on, the window shows the frame that was presented.
    fill(&server, first, SIZE, 9);
    assert_eq!(copied(&server, window), [1, 1, 1]);
    // Of the next one only the rows that it names are copied, from the buffer that it names.
    fill(&server, second, SIZE, 2);
    assert_eq!(present(&mut server, window, second, rows(1, 1)), Some(true));
    assert_eq!(copied(&server, window), [1, 2, 1]);
    assert_eq!(server.window(window).unwrap().backing_size(), SIZE);
}

#[test]
fn the_renderer_hears_of_every_row_that_changed_since_it_had_the_frame() {
    let (mut server, window, [first, second]) = session();
    let dirty = |server: &Server| {
        let mut windows = server.dirty_windows();
        windows.next().map(|win| win.dirty_rows())
    };
    assert_eq!(dirty(&server), None);
    let _ = present(&mut server, window, first, rows(2, 1));
    assert_eq!(dirty(&server), Some(Rows::all(SIZE)), "it has none yet");
    server.mark_presented(window);
    assert_eq!(dirty(&server), None);
    let _ = present(&mut server, window, second, rows(2, 1));
    assert_eq!(dirty(&server), Some(rows(2, 1)));
    let _ = present(&mut server, window, first, rows(1, 1));
    assert_eq!(dirty(&server), Some(rows(1, 2)));
}

#[test]
fn rows_outside_the_frame_are_refused_and_give_the_buffer_back() {
    let (mut server, window, [first, second]) = session();
    fill(&server, first, SIZE, 1);
    let _ = present(&mut server, window, first, Rows::all(SIZE));
    server.mark_presented(window);
    fill(&server, second, SIZE, 2);
    for outside in [rows(0, 0), rows(3, 1), rows(1, 3), rows(u32::MAX, u32::MAX)] {
        assert_eq!(
            present(&mut server, window, second, outside),
            Some(false),
            "{outside:?}"
        );
        assert_eq!(copied(&server, window), [1, 1, 1]);
        assert_eq!(server.dirty_windows().count(), 0);
    }
}

#[test]
fn a_frame_in_a_buffer_that_is_not_the_windows_own_changes_nothing() {
    let (mut server, window, [own, _]) = session();
    let app = connect(&mut server, 10);
    let sibling = create(&mut server, app, SIZE.width, SIZE.height);
    let of_sibling = buffers(&mut server, sibling, SIZE);
    let stranger = connect(&mut server, 20);
    let foreign = create(&mut server, stranger, SIZE.width, SIZE.height);
    let of_foreign = buffers(&mut server, foreign, SIZE);
    for buffer in [of_sibling[0], of_foreign[0], BufferId(0), BufferId(999)] {
        assert_eq!(
            present(&mut server, window, buffer, Rows::all(SIZE)),
            None,
            "{buffer}"
        );
    }
    // Nor does its own buffer draw another process's window.
    assert_eq!(present(&mut server, foreign, own, Rows::all(SIZE)), None);
    for window in [window, sibling, foreign] {
        assert!(copied(&server, window).is_empty());
    }
}

#[test]
fn a_window_gets_buffers_of_exactly_its_size_and_a_refusal_changes_nothing() {
    let (mut server, window, [first, _]) = session();
    for size in [
        PixelSize::new(4, 4),
        PixelSize::new(3, 3),
        PixelSize::new(0, 0),
        PixelSize::new(u32::MAX, u32::MAX),
    ] {
        let refused = ToClient::RenderServer(ToRenderServer::BuffersRefused {
            wid: window.1,
            size,
        });
        assert_eq!(request(&mut server, window, size), refused);
    }
    // The pair that it has is still good.
    assert_eq!(
        present(&mut server, window, first, Rows::all(SIZE)),
        Some(true)
    );
    // A window without an extent has no frames.
    let app = connect(&mut server, 10);
    let empty = create(&mut server, app, 0, 0);
    let none = PixelSize::new(0, 0);
    let refused = ToClient::RenderServer(ToRenderServer::BuffersRefused {
        wid: empty.1,
        size: none,
    });
    assert_eq!(request(&mut server, empty, none), refused);
    let unknown = WindowId(9999);
    assert_eq!(
        request(&mut server, (window.0, unknown), SIZE),
        ToClient::RenderServer(ToRenderServer::WindowGone { wid: unknown })
    );
}

#[test]
fn a_new_pair_replaces_the_old_one_at_once() {
    let (mut server, window, old) = session();
    let new = buffers(&mut server, window, SIZE);
    assert!(new.iter().all(|id| !old.contains(id)));
    assert_eq!(server.backings().buffers(), new);
    // A frame that crossed the new pair on its way.
    assert_eq!(present(&mut server, window, old[0], Rows::all(SIZE)), None);
    assert!(copied(&server, window).is_empty());
    assert_eq!(
        present(&mut server, window, new[0], Rows::all(SIZE)),
        Some(true)
    );
}

#[test]
fn a_resized_window_shows_its_last_frame_until_one_of_the_new_size_comes() {
    let mut server = server();
    let app = connect(&mut server, 10);
    let level = WindowLevel::NORMAL;
    let window = add_window(&mut server, app, "App", level, rect(0, 0, 4, 3));
    let old = buffers(&mut server, window, SIZE);
    fill(&server, old[0], SIZE, 1);
    let _ = present(&mut server, window, old[0], Rows::all(SIZE));
    server.mark_presented(window);

    let _ = resize(&mut server, window, 4, 5);
    // The renderer keeps the picture it has: the window is drawn, and nothing replaces the picture.
    let shown = |server: &Server| server.drawn_windows().any(|win| win.key() == window);
    assert!(shown(&server));
    assert_eq!(server.dirty_windows().count(), 0);
    // A frame drawn before the render server knew does not fit, and its buffer is gone.
    assert_eq!(present(&mut server, window, old[1], Rows::all(SIZE)), None);
    assert!(shown(&server) && server.dirty_windows().count() == 0);

    let size = PixelSize::new(4, 5);
    let new = buffers(&mut server, window, size);
    fill(&server, new[0], size, 2);
    assert_eq!(present(&mut server, window, new[0], rows(0, 1)), Some(true));
    assert_eq!(copied(&server, window), [2; 5], "the first frame is whole");
    let dirty = server.dirty_windows().next().unwrap();
    assert_eq!(dirty.dirty_rows(), Rows::all(size));
}

/// The window's size in pixels changes and is the old one again, in two requests.
const THERE_AND_BACK: [fn(&mut Server, WindowKey) -> [Outcome; 2]; 2] = [
    |server, window| {
        let away = resize(server, window, 9, 9);
        [away, resize(server, window, SIZE.width, SIZE.height)]
    },
    |server, window| [2.0, 1.0].map(|to| set_resolution(server, window, to)),
];

#[test]
fn a_window_that_gets_its_old_size_back_at_once_shows_its_last_frame_again() {
    for change in THERE_AND_BACK {
        let (mut server, window, pair) = session();
        fill(&server, pair[0], SIZE, 1);
        let _ = present(&mut server, window, pair[0], Rows::all(SIZE));
        // The renderer has not drawn the frame yet. The render server cannot see the change: the window has the size
        // that it knows.
        let [away, back] = change(&mut server, window);
        assert_eq!(server.dirty_windows().count(), 0, "the frame is lost");
        // So it is told, once.
        assert_eq!(away.buffers_dropped, [(window, pair)]);
        assert!(back.buffers_dropped.is_empty());
        assert!(server.backings().buffers().is_empty());
        // A frame that was under way changes nothing.
        assert_eq!(present(&mut server, window, pair[1], rows(1, 1)), None);
        // It presents what it has, in new buffers.
        let [new, _] = buffers(&mut server, window, SIZE);
        fill(&server, new, SIZE, 1);
        assert_eq!(
            present(&mut server, window, new, Rows::all(SIZE)),
            Some(true)
        );
        assert_eq!(copied(&server, window), [1, 1, 1]);
        let dirty = server.dirty_windows().next().unwrap();
        assert_eq!(dirty.dirty_rows(), Rows::all(SIZE));
    }
}

#[test]
fn buffers_that_a_window_was_never_shown_in_go_only_if_they_do_not_fit_it() {
    // An app sets the resolution of a new window after the server made its buffers. The display already has it.
    let mut server = server_with_scale(1280, 800, 2);
    let app = connect(&mut server, 10);
    let window = create(&mut server, app, SIZE.width, SIZE.height);
    let size = PixelSize::new(2 * SIZE.width, 2 * SIZE.height);
    let pair = buffers(&mut server, window, size);
    let same = set_resolution(&mut server, window, 2.0);
    assert!(same.buffers_dropped.is_empty());
    assert_eq!(server.backings().buffers(), pair);
    let other = set_resolution(&mut server, window, 3.0);
    assert_eq!(other.buffers_dropped, [(window, pair)]);
    assert!(server.backings().buffers().is_empty());
    // There is none left to tell of.
    let again = resize(&mut server, window, 9, 9);
    assert!(again.buffers_dropped.is_empty());
}

#[test]
fn the_buffers_go_with_the_window_and_with_its_layer_context_whose_last_frame_stays() {
    let (mut server, window, [first, _]) = session();
    let app = connect(&mut server, 10);
    let closing = create(&mut server, app, SIZE.width, SIZE.height);
    let of_closing = buffers(&mut server, closing, SIZE);
    let stranger = connect(&mut server, 20);
    let other = create(&mut server, stranger, SIZE.width, SIZE.height);
    let of_other = buffers(&mut server, other, SIZE);

    let _ = release(&mut server, closing);
    let left = server.backings().buffers();
    assert!(left.len() == 4 && left.iter().all(|id| !of_closing.contains(id)));

    fill(&server, first, SIZE, 1);
    let _ = present(&mut server, window, first, Rows::all(SIZE));
    let gone = set_context(&mut server, window, LayerContextId::NONE);
    assert_eq!(gone.buffers_dropped.len(), 1);
    assert_eq!(server.backings().buffers(), of_other);
    assert_eq!(copied(&server, window), [1, 1, 1]);
    // With the next context it gets new buffers. An old one is none of them.
    let _ = set_context(&mut server, window, LayerContextId(8));
    assert_eq!(present(&mut server, window, first, Rows::all(SIZE)), None);
    let [new, _] = buffers(&mut server, window, SIZE);
    fill(&server, new, SIZE, 3);
    assert_eq!(present(&mut server, window, new, rows(0, 1)), Some(true));
    assert_eq!(copied(&server, window), [3, 3, 3]);
}

/// Give a new window of the process the buffers for frames of `size` pixels. Returns it, or `None` if they are refused, which
/// may not change anything.
fn window_with_buffers(server: &mut Server, app: Client, size: PixelSize) -> Option<WindowKey> {
    let window = create(server, app, size.width, size.height);
    let before = server.backings().buffers();
    match request(server, window, size) {
        ToClient::RenderServer(ToRenderServer::WindowBuffers { .. }) => Some(window),
        ToClient::RenderServer(ToRenderServer::BuffersRefused { wid, size: of }) => {
            assert_eq!((wid, of), (window.1, size));
            assert_eq!(server.backings().buffers(), before);
            None
        }
        other => panic!("{other:?}"),
    }
}

/// The bytes of this many frames.
fn frames(count: usize, size: PixelSize) -> usize {
    count * Rows::all(size).bytes(RowBytes::packed(size.width)).len()
}

#[test]
fn the_windows_of_a_process_take_only_so_much_memory() {
    let mut server = server();
    let app = connect(&mut server, 10);
    // The largest window there is, and one a third of it: with two buffers and a copy of each, there is no room for a line.
    let largest = PixelSize::new(8192, 8192);
    let rest = MAX_CONTENT_BYTES_PER_PROCESS - frames(3, largest);
    let third = PixelSize::new(4096, 5461);
    let (line, dot) = (PixelSize::new(4096, 1), PixelSize::new(1, 1));
    assert!((frames(3, third)..frames(3, third) + frames(3, line)).contains(&rest));
    let big = window_with_buffers(&mut server, app, largest).expect("buffers");
    let small = window_with_buffers(&mut server, app, third).expect("buffers");
    // The pair that a new one replaces does not count.
    let _ = buffers(&mut server, big, largest);
    assert_eq!(window_with_buffers(&mut server, app, line), None);
    // Another process has its own share, and a window that goes frees its part.
    let stranger = connect(&mut server, 20);
    window_with_buffers(&mut server, stranger, dot).expect("buffers");
    let _ = release(&mut server, small);
    window_with_buffers(&mut server, app, line).expect("buffers");
}

#[test]
fn a_copy_counts_although_the_buffers_of_its_window_are_gone() {
    let mut server = server();
    let app = connect(&mut server, 10);
    // Two buffers and a copy of these take three quarters of what a process may have, and the copy alone a quarter.
    let largest = PixelSize::new(8192, 8192);
    let dot = PixelSize::new(1, 1);
    assert_eq!(frames(4, largest), MAX_CONTENT_BYTES_PER_PROCESS);
    let drawn = window_with_buffers(&mut server, app, largest).expect("buffers");
    let [buffer, _] = buffers(&mut server, drawn, largest);
    assert_eq!(present(&mut server, drawn, buffer, rows(0, 1)), Some(true));
    let _ = set_context(&mut server, drawn, LayerContextId::NONE);
    assert!(server.backings().buffers().is_empty());
    // The buffers are gone and the copy is not. There is room for one more window like this, and then for none.
    let _second = window_with_buffers(&mut server, app, largest).expect("buffers");
    assert_eq!(window_with_buffers(&mut server, app, dot), None);
    // Without the drawn window there is.
    let _ = release(&mut server, drawn);
    window_with_buffers(&mut server, app, dot).expect("buffers");
}

#[test]
fn a_system_without_memory_leaves_the_window_the_pair_it_has() {
    let (mut server, window, old) = session();
    let refused = ToClient::RenderServer(ToRenderServer::BuffersRefused {
        wid: window.1,
        size: SIZE,
    });
    // Also if there is enough for one of the two.
    for left in [0, 1] {
        server.backings().left.set(Some(left));
        assert_eq!(request(&mut server, window, SIZE), refused);
        assert_eq!(server.backings().buffers(), old);
    }
    assert_eq!(
        present(&mut server, window, old[0], Rows::all(SIZE)),
        Some(true)
    );
    server.backings().left.set(None);
    let _ = buffers(&mut server, window, SIZE);
}
