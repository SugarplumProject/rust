//! The display and what is read off it: its scale and the pixels of the Dock.

use sugarplum_models::{
    DesktopPoint, DesktopSize, DisplayConfig, DisplayScale, DockOrientation, DockReason,
    OrderPlace, PixelSize, RefreshRate, WindowLevel,
};
use sugarplum_windowserver_base::Backings;

use crate::support::{
    Server, add_window, connect, create, flush, flush_pixels, order, rect, release, server,
    server_with_scale, server_with_size, set_resolution,
};

#[test]
fn dock_transparent_pixels_pass_through_to_window_below() {
    let mut server = server();
    let a = connect(&mut server, 10);
    let b = connect(&mut server, 20);
    let square = rect(0, 0, 100, 100);
    let below = add_window(&mut server, a, "App", WindowLevel::NORMAL, square);
    let dock = add_window(&mut server, b, "Dock", WindowLevel::DOCK, square);

    // Row 90, column 50 is opaque in the Dock's shelf.
    let mut pixels = vec![0; 100 * 100 * 4];
    pixels[(90 * 100 + 50) * 4 + 3] = 255;
    flush_pixels(&mut server, dock, PixelSize::new(100, 100), &pixels);

    assert_eq!(server.window_at(DesktopPoint::new(50, 10)), Some(below));
    assert_eq!(server.window_at(DesktopPoint::new(50, 90)), Some(dock));
}

#[test]
fn the_dock_is_where_its_visible_pixels_on_the_display_are() {
    let mut server = server_with_size(1440, 900);
    let dock = connect(&mut server, 20);
    let display = DisplayConfig {
        size: DesktopSize::new(1440, 900),
        refresh: RefreshRate(60),
        scale: DisplayScale::new(1),
    };
    assert_eq!(server.display(), display);

    let query = |server: &Server| {
        let place = server.dock_place();
        assert_eq!(
            (place.orientation, place.reason),
            (DockOrientation::BOTTOM, DockReason::NONE)
        );
        server.dock_bounds()
    };
    assert_eq!(query(&server), rect(0, 900, 1440, 0));
    let bounds = rect(30, 896, 10, 6);
    let window = add_window(&mut server, dock, "Dock", WindowLevel::DOCK, bounds);
    let mut pixels = vec![0; 40 * 6];
    pixels[3] = 255;
    pixels[7] = 40;
    pixels[3 * 40 + 5 * 4 + 3] = 255;
    pixels[4 * 40 + 9 * 4 + 3] = 255; // Below the desktop.
    let size = PixelSize::new(bounds.size.width, bounds.size.height);
    flush_pixels(&mut server, window, size, &pixels);
    assert_eq!(query(&server), rect(30, 896, 6, 4));

    let _ = order(&mut server, window, OrderPlace::Out);
    assert_eq!(query(&server), rect(0, 900, 1440, 0));
}

#[test]
fn retina_session_announces_scale_and_tracks_backing_pixels() {
    let mut server = server_with_scale(1280, 800, 2);
    let app = connect(&mut server, 10);
    assert_eq!(
        server.display(),
        DisplayConfig {
            size: DesktopSize::new(1280, 800),
            refresh: RefreshRate(60),
            scale: DisplayScale::new(2),
        }
    );

    let window = create(&mut server, app, 100, 50);
    let _ = set_resolution(&mut server, window, 2.0);
    // Pre-resolution 1x flush is rejected because both window resolution and display scale are 2.
    assert!(!flush(&mut server, window, 100, 50));
    assert!(server.window(window).unwrap().backing_size().is_empty());

    // Valid 2x flush gives the window pixels and sets backing_size.
    assert!(flush(&mut server, window, 200, 100));
    let win = server.window(window).unwrap();
    assert_eq!(win.rect().size, DesktopSize::new(100, 50));
    assert_eq!(win.backing_size(), PixelSize::new(200, 100));
    assert!(server.backings().pixels(window).is_some());

    // The display still requires 2x, so the same backing remains valid.
    let _ = set_resolution(&mut server, window, 1.0);
    assert!(server.backings().pixels(window).is_some());
    // A different destination size invalidates the backing.
    let _ = set_resolution(&mut server, window, 3.0);
    assert!(server.backings().pixels(window).is_none());
    assert!(server.window(window).unwrap().backing_size().is_empty());
}

#[test]
fn retina_dock_uses_backing_pixels_for_hit_testing_and_bounds() {
    let mut server = server_with_scale(1440, 900, 2);
    let app = connect(&mut server, 10);
    let dock = connect(&mut server, 20);
    let below = add_window(
        &mut server,
        app,
        "App",
        WindowLevel::NORMAL,
        rect(0, 0, 100, 100),
    );

    // At 2x, point (50, 90) maps to backing pixels (100..102, 180..182); mark subpixel (101, 181).
    let full_dock = add_window(
        &mut server,
        dock,
        "DockFull",
        WindowLevel::DOCK,
        rect(0, 0, 100, 100),
    );
    let mut full_pixels = vec![0; 200 * 200 * 4];
    full_pixels[(181 * 200 + 101) * 4 + 3] = 255;
    let size = PixelSize::new(200, 200);
    flush_pixels(&mut server, full_dock, size, &full_pixels);
    let _ = set_resolution(&mut server, full_dock, 2.0);
    assert_eq!(server.window_at(DesktopPoint::new(50, 10)), Some(below));
    assert_eq!(server.window_at(DesktopPoint::new(50, 90)), Some(full_dock));

    // Replace with a 2x Dock window at the bottom edge:
    // - Backing (1, 0) corresponds to desktop point (30, 896).
    // - Backing (10, 7) corresponds to desktop point (35, 899).
    // - The row below the desktop (py 8 -> point 900) must be ignored.
    let _ = release(&mut server, full_dock);
    let bounds = rect(30, 896, 10, 6);
    let bounded = add_window(&mut server, dock, "DockBounded", WindowLevel::DOCK, bounds);
    let _ = set_resolution(&mut server, bounded, 2.0);
    let stride = 80;
    let mut pixels = vec![0; stride * 12];
    pixels[7] = 255;
    pixels[7 * stride + 10 * 4 + 3] = 255;
    pixels[8 * stride + 18 * 4 + 3] = 255;
    flush_pixels(&mut server, bounded, PixelSize::new(20, 12), &pixels);
    assert_eq!(server.dock_bounds(), rect(30, 896, 6, 4));
}
