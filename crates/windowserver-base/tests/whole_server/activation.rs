//! Which app is in front, and which window has the keyboard.

use sugarplum_models::{
    AppType, ConnectionId, EventNumber, FrontOptions, HostTime, MouseButton, OrderPlace, Pid,
    PortKind, ProcessSerialNumber, ShowHideOperation, WindowId, WindowLevel, WindowTags,
};
use sugarplum_skylight_protocol::connection::{
    AppShowHideOp, CompleteServiceReq, DequeueHideOrShowServiceReq, ServiceRequestId,
};
use sugarplum_skylight_protocol::fields::WideBool;
use sugarplum_skylight_protocol::session::SetLastDeactivated;
use sugarplum_skylight_protocol::window::DoDeferredOrdering;
use sugarplum_windowserver_base::{Input, Window, WindowKey};

use crate::support::{
    Client, Event, Outcome, Server, activations, add_window, add_window_quietly, at, connect,
    events_to, highlight_x, inputs, key_event, left, menu_bars, move_pointer, order, psn_of, rect,
    release, request_front, send, send_bytes, server, set_app_type, set_menu_bar, set_tags,
    succeeded, two_apps,
};

#[test]
fn activate_pid_raises_target_windows_and_updates_active_pid() {
    let mut server = server();
    let calculator = connect(&mut server, 10);
    let finder = connect(&mut server, 20);
    let dock = connect(&mut server, 30);
    let normal = WindowLevel::NORMAL;
    let small = rect(100, 100, 200, 200);
    let calculator_window = add_window(&mut server, calculator, "Calculator", normal, small);
    let large = rect(100, 100, 400, 400);
    let finder_window = add_window(&mut server, finder, "Finder", normal, large);
    let screen = rect(0, 0, 1280, 800);
    add_window(&mut server, dock, "Dock", WindowLevel::DOCK, screen);
    assert_eq!(server.active_pid(), Some(finder.pid));

    assert!(request_front(&mut server, dock, Pid(10), FrontOptions::ALL_WINDOWS).redraw);
    assert_eq!(server.active_pid(), Some(Pid(10)));
    assert_eq!(server.front_window(), Some(calculator_window));
    assert_eq!(server.front_window_for(Pid(20)), Some(finder_window));
}

#[test]
fn closing_the_front_window_activates_the_next_app_once_whether_ordered_out_or_released() {
    let mut server = server();
    let a = connect(&mut server, 10);
    let b = connect(&mut server, 20);
    let normal = WindowLevel::NORMAL;
    add_window(&mut server, a, "A", normal, rect(0, 0, 300, 300));
    let b_window = add_window(&mut server, b, "B", normal, rect(100, 100, 300, 300));
    assert_eq!(server.active_pid(), Some(b.pid));

    // AppKit orders the window out and then releases it.
    let out = order(&mut server, b_window, OrderPlace::Out);
    assert_eq!(server.active_pid(), Some(a.pid));
    assert_eq!(activations(&out), [(b.id, false), (a.id, true)]);
    let released = release(&mut server, b_window);
    assert!(activations(&released).is_empty());
    assert_eq!(server.active_pid(), Some(a.pid));
}

#[test]
fn releasing_the_front_window_without_ordering_it_out_still_activates_the_next_app() {
    let mut server = server();
    let a = connect(&mut server, 10);
    let b = connect(&mut server, 20);
    let normal = WindowLevel::NORMAL;
    add_window(&mut server, a, "A", normal, rect(0, 0, 300, 300));
    let b_window = add_window(&mut server, b, "B", normal, rect(100, 100, 300, 300));
    let released = release(&mut server, b_window);
    assert_eq!(activations(&released), [(b.id, false), (a.id, true)]);
}

#[test]
fn a_menu_ordered_out_never_moves_activation_or_the_key_window() {
    let mut server = server();
    let a = connect(&mut server, 10);
    let b = connect(&mut server, 20);
    let normal = WindowLevel::NORMAL;
    add_window(&mut server, a, "A", normal, rect(0, 0, 300, 300));
    let b_window = add_window(&mut server, b, "B", normal, rect(100, 100, 300, 300));
    let menu = add_window(
        &mut server,
        b,
        "Menu",
        WindowLevel::POP_UP_MENU,
        rect(120, 120, 80, 80),
    );
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(server.front_window(), Some(b_window));
    let out = order(&mut server, menu, OrderPlace::Out);
    assert!(activations(&out).is_empty());
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(server.front_window(), Some(b_window));
    assert!(activations(&release(&mut server, menu)).is_empty());
    assert_eq!(server.active_pid(), Some(b.pid));
}

#[test]
fn a_menu_of_an_app_with_only_a_desktop_window_does_not_activate_another_app() {
    let mut server = server();
    let finder = connect(&mut server, 10);
    let calculator = connect(&mut server, 20);
    // The desktop window is the lowest, so a click on it activates Finder with Calculator's window above.
    let desktop = rect(0, 0, 1280, 800);
    add_window(
        &mut server,
        finder,
        "Desktop",
        WindowLevel::DESKTOP_ICON,
        desktop,
    );
    let calculator_rect = rect(0, 0, 300, 300);
    add_window(
        &mut server,
        calculator,
        "Calculator",
        WindowLevel::NORMAL,
        calculator_rect,
    );
    let popup = WindowLevel::POP_UP_MENU;
    let menu = add_window(&mut server, finder, "Menu", popup, rect(500, 400, 80, 80));
    let _ = move_pointer(&mut server, 900, 700, at(1));
    let _ = server.input(left(true), at(2));
    let _ = server.input(left(false), at(3));
    assert_eq!(server.active_pid(), Some(finder.pid));
    let out = order(&mut server, menu, OrderPlace::Out);
    assert!(activations(&out).is_empty());
    assert_eq!(server.active_pid(), Some(finder.pid));
}

#[test]
fn ordering_a_window_out_and_in_again_keeps_the_app_active_when_it_has_another() {
    let mut server = server();
    let a = connect(&mut server, 10);
    let b = connect(&mut server, 20);
    let normal = WindowLevel::NORMAL;
    add_window(&mut server, a, "A", normal, rect(0, 0, 300, 300));
    add_window(&mut server, b, "B1", normal, rect(100, 100, 300, 300));
    let second = add_window(&mut server, b, "B2", normal, rect(150, 150, 300, 300));
    assert_eq!(server.active_pid(), Some(b.pid));
    let out = order(&mut server, second, OrderPlace::Out);
    assert!(activations(&out).is_empty());
    let back = order(&mut server, second, OrderPlace::Above);
    assert!(activations(&back).is_empty());
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(server.front_window(), Some(second));
}

const KEY_LEFTMETA: u32 = 125;

/// The index of the first event in `fx` that `matches`.
fn position(fx: &Outcome, matches: impl Fn(&Event) -> bool) -> Option<usize> {
    fx.events.iter().position(|(_, event)| matches(event))
}

/// `client` asks for the activation of a click in `window` while it handles the press.
fn deferred_ordering(server: &mut Server, client: Client, window: WindowKey) -> Outcome {
    let request = DoDeferredOrdering {
        psn: ProcessSerialNumber::default(),
        force: WideBool(false),
        activate: WideBool(false),
        window: window.1,
        time: HostTime::default(),
        event_number: EventNumber(0),
        activation_number: 0,
    };
    send(server, client, &request)
}

const fn button_input(button: MouseButton, down: bool) -> Input {
    Input::Button {
        code: button.evdev(),
        down,
    }
}

/// The pointer over A's visible part, away from B.
fn point_at_a(server: &mut Server) {
    let _ = move_pointer(server, 10, 110, at(1));
}

#[test]
fn a_front_request_before_the_first_window_activates_the_target_and_raises_nothing() {
    let (mut server, a, b, a_window, b_window) = two_apps();
    let agent = connect(&mut server, 30);
    // The agent has no window, but a record naming a highlight, which shows once it owns the bar.
    let record = menu_bars((agent.pid, WindowId::NONE), Some(130.0));
    let _ = set_menu_bar(&mut server, agent, record);
    assert_eq!(highlight_x(&server), None);

    let fx = request_front(&mut server, agent, agent.pid, FrontOptions::empty());
    assert_eq!(server.active_pid(), Some(agent.pid));
    assert_eq!(activations(&fx), [(b.id, false), (agent.id, true)]);
    assert!(fx.redraw);
    assert_eq!(highlight_x(&server), Some(130.0));
    // Nothing was raised.
    assert_eq!(server.front_window(), Some(b_window));
    assert_eq!(server.front_window_for(a.pid), Some(a_window));

    // The same request again changes nothing.
    let again = request_front(&mut server, agent, agent.pid, FrontOptions::empty());
    assert!(activations(&again).is_empty());
    assert!(!again.redraw);
}

#[test]
fn only_the_all_windows_option_raises_the_targets_windows() {
    let (mut server, a, b, a_window, b_window) = two_apps();
    let a_second = add_window(
        &mut server,
        a,
        "A2",
        WindowLevel::NORMAL,
        rect(0, 400, 100, 100),
    );
    // A's own order-in put A2 on top; put B back on top.
    let _ = order(&mut server, b_window, OrderPlace::Front);
    assert_eq!(server.front_window(), Some(b_window));

    let fx = request_front(&mut server, b, a.pid, FrontOptions::empty());
    assert_eq!(server.active_pid(), Some(a.pid));
    assert!(fx.redraw);
    assert_eq!(server.front_window(), Some(b_window));

    let _ = request_front(&mut server, a, b.pid, FrontOptions::empty());
    let all = request_front(&mut server, b, a.pid, FrontOptions::ALL_WINDOWS);
    assert!(all.redraw);
    assert_eq!(server.front_window(), Some(a_second));
    assert_eq!(server.front_window_for(a.pid), Some(a_second));
    // Both of A's windows are above B's, in their old order.
    let shown: Vec<_> = server.visible_windows().map(Window::key).collect();
    assert_eq!(shown, [b_window, a_window, a_second]);
    // Already active: raising alone still counts as a change on screen.
    let _ = order(&mut server, b_window, OrderPlace::Front);
    assert!(request_front(&mut server, b, a.pid, FrontOptions::ALL_WINDOWS).redraw);
}

/// `_SLPSSetFrontProcessWithOptions` writes the window at 40 and the options at 44, and Dock sends no window and 0x100.
#[test]
fn the_options_are_the_last_word_of_a_front_request() {
    /// A request for the process with the number 0x100a, which is that of the pid 10.
    #[rustfmt::skip]
    const DOCK: [u8; 48] = [
        0x12, 0x11, 0, 0, 48, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x86, 0x72, 0, 0,
        0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0x0a, 0x10, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0,
    ];
    #[rustfmt::skip]
    const OTHER_WAY_ROUND: [u8; 48] = [
        0x12, 0x11, 0, 0, 48, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x86, 0x72, 0, 0,
        0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0x0a, 0x10, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0,
    ];
    let shown_after = |request: &[u8]| {
        let (mut server, a, b, a_window, b_window) = two_apps();
        let bounds = rect(0, 400, 100, 100);
        let a_second = add_window(&mut server, a, "A2", WindowLevel::NORMAL, bounds);
        let _ = order(&mut server, b_window, OrderPlace::Front);
        let _ = send_bytes(&mut server, b, PortKind::Connection, request);
        assert_eq!(server.active_pid(), Some(a.pid));
        let shown: Vec<_> = server.visible_windows().map(Window::key).collect();
        (shown, [a_window, a_second, b_window])
    };
    let (shown, [a_window, a_second, b_window]) = shown_after(&DOCK);
    assert_eq!(shown, [b_window, a_window, a_second]);
    let (shown, before) = shown_after(&OTHER_WAY_ROUND);
    assert_eq!(shown, before);
}

#[test]
fn a_front_request_for_a_process_with_no_connection_is_dropped() {
    let (mut server, _, b, _, _) = two_apps();
    let fx = request_front(&mut server, b, Pid(99), FrontOptions::ALL_WINDOWS);
    assert!(fx.events.is_empty());
    assert!(!fx.redraw);
    assert_eq!(server.active_pid(), Some(b.pid));
    let none = request_front(&mut server, b, Pid::default(), FrontOptions::empty());
    assert!(none.events.is_empty());
}

#[test]
fn a_windows_first_flush_or_order_in_does_not_activate_its_app() {
    let mut server = server();
    let a = connect(&mut server, 10);
    let first = add_window_quietly(
        &mut server,
        a,
        "A",
        WindowLevel::NORMAL,
        rect(0, 0, 100, 100),
    );
    assert_eq!(server.active_pid(), None);
    let fx = order(&mut server, first, OrderPlace::Above);
    assert!(activations(&fx).is_empty());
    assert_eq!(server.active_pid(), None);
    // Without an active app, the owner of the front window still gets keys, and a press activates it.
    let _ = server.input(key_event(30, true), at(1));
    assert_eq!(server.active_pid(), Some(a.pid));
}

#[test]
fn a_left_press_activates_at_the_release_and_raises_the_window_then() {
    let (mut server, a, b, a_window, b_window) = two_apps();
    point_at_a(&mut server);
    let press = server.input(left(true), at(2));
    assert!(activations(&press).is_empty());
    assert!(!press.redraw);
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(server.front_window(), Some(b_window));
    assert_eq!(events_to(&press, a.id).len(), 1);

    let release = server.input(left(false), at(3));
    assert_eq!(activations(&release), [(b.id, false), (a.id, true)]);
    assert!(release.redraw);
    assert_eq!(server.active_pid(), Some(a.pid));
    assert_eq!(server.front_window(), Some(a_window));
    // The activation comes ahead of the release the app receives.
    let activated = position(&release, |m| matches!(m, Event::Activation(true)));
    let delivered = position(&release, |m| matches!(m, Event::Input(_)));
    assert!(activated < delivered);
}

#[test]
fn deferred_ordering_during_the_press_activates_at_once_and_the_release_does_nothing_more() {
    let (mut server, a, b, a_window, _) = two_apps();
    point_at_a(&mut server);
    let _ = server.input(left(true), at(2));
    // Not the owner of the pending click: nothing happens.
    let stray = deferred_ordering(&mut server, b, a_window);
    assert!(activations(&stray).is_empty());
    assert_eq!(server.active_pid(), Some(b.pid));

    let fx = deferred_ordering(&mut server, a, a_window);
    assert_eq!(activations(&fx), [(b.id, false), (a.id, true)]);
    assert!(fx.redraw);
    assert_eq!(server.active_pid(), Some(a.pid));
    assert_eq!(server.front_window(), Some(a_window));

    // Asking twice, or for a window without a pending click, does nothing.
    assert!(activations(&deferred_ordering(&mut server, a, a_window)).is_empty());
    let release = server.input(left(false), at(3));
    assert!(activations(&release).is_empty());
    assert!(!release.redraw);
    assert_eq!(events_to(&release, a.id).len(), 1);
}

#[test]
fn a_new_press_replaces_the_pending_click_and_a_gone_window_cancels_it() {
    let (mut server, a, b, a_window, b_window) = two_apps();
    point_at_a(&mut server);
    let _ = server.input(left(true), at(2));
    // A second press on B's window (the first release was lost) replaces the pending click on A.
    let _ = move_pointer(&mut server, 250, 150, at(3));
    let _ = server.input(left(true), at(4));
    let stale = deferred_ordering(&mut server, a, a_window);
    assert!(activations(&stale).is_empty());
    let _ = server.input(left(false), at(5));
    assert_eq!(server.active_pid(), Some(b.pid));

    // The window goes away before the release.
    point_at_a(&mut server);
    let _ = server.input(left(true), at(6));
    let _ = release(&mut server, a_window);
    let fx = server.input(left(false), at(7));
    assert!(activations(&fx).is_empty());
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(server.front_window(), Some(b_window));
}

#[test]
fn right_middle_and_command_left_presses_are_delivered_but_never_activate() {
    let (mut server, a, b, a_window, _) = two_apps();
    for button in [MouseButton::Right, MouseButton::Center] {
        point_at_a(&mut server);
        let press = server.input(button_input(button, true), at(2));
        assert_eq!(events_to(&press, a.id).len(), 1);
        let release = server.input(button_input(button, false), at(3));
        assert_eq!(events_to(&release, a.id).len(), 1);
        assert!(activations(&release).is_empty());
        assert_eq!(server.active_pid(), Some(b.pid));
        // Not even when the app asks.
        assert!(activations(&deferred_ordering(&mut server, a, a_window)).is_empty());
    }

    let _ = server.input(key_event(KEY_LEFTMETA, true), at(4));
    let press = server.input(left(true), at(5));
    assert_eq!(events_to(&press, a.id).len(), 1);
    assert!(activations(&deferred_ordering(&mut server, a, a_window)).is_empty());
    let release = server.input(left(false), at(6));
    assert_eq!(events_to(&release, a.id).len(), 1);
    assert!(activations(&release).is_empty());
    let _ = server.input(key_event(KEY_LEFTMETA, false), at(7));
    assert_eq!(server.active_pid(), Some(b.pid));
    // A plain click then does.
    let _ = server.input(left(true), at(8));
    let _ = server.input(left(false), at(9));
    assert_eq!(server.active_pid(), Some(a.pid));
}

/// A is an app with a window and a nonactivating panel (tag bit 16); B, with the window on top, is
/// the front app and has the bar.
fn panel_setup() -> (Server, Client, Client, WindowKey, WindowKey) {
    let mut server = server();
    let a = connect(&mut server, 10);
    let b = connect(&mut server, 20);
    let normal = WindowLevel::NORMAL;
    let panel = add_window(&mut server, a, "Panel", normal, rect(500, 100, 100, 100));
    set_tags(&mut server, panel, WindowTags::PREVENTS_ACTIVATION);
    let b_window = add_window(&mut server, b, "B", normal, rect(100, 100, 200, 200));
    let _ = set_menu_bar(
        &mut server,
        a,
        menu_bars((a.pid, WindowId::NONE), Some(5.0)),
    );
    let _ = set_menu_bar(
        &mut server,
        b,
        menu_bars((b.pid, WindowId::NONE), Some(216.0)),
    );
    assert_eq!(server.active_pid(), Some(b.pid));
    (server, a, b, panel, b_window)
}

fn click(server: &mut Server, x: i32, y: i32, time: HostTime) -> (Outcome, Outcome) {
    let later = |nanos| at(time.as_nanos() + nanos);
    let _ = move_pointer(server, x, y, time);
    (
        server.input(left(true), later(1)),
        server.input(left(false), later(2)),
    )
}

fn key_targets(fx: &Outcome) -> Vec<ConnectionId> {
    inputs(fx).iter().map(|&(to, _)| to).collect()
}

#[test]
fn a_click_in_a_nonactivating_panel_gives_it_the_keys_while_the_front_app_keeps_the_front() {
    let (mut server, a, b, panel, b_window) = panel_setup();
    let (press, release) = click(&mut server, 510, 110, at(1));
    assert!(activations(&press).is_empty() && activations(&release).is_empty());
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(highlight_x(&server), Some(216.0));
    // The panel was raised, and B's window is still where it was below it.
    assert_eq!(server.front_window(), Some(panel));
    assert!(server.window(b_window).is_some());

    // Keys go to the panel's app, and never activate it.
    let down = server.input(key_event(30, true), at(5));
    assert_eq!(key_targets(&down), [a.id]);
    assert!(activations(&down).is_empty());
    let up = server.input(key_event(30, false), at(6));
    assert_eq!(key_targets(&up), [a.id]);
    assert_eq!(server.active_pid(), Some(b.pid));
    assert_eq!(highlight_x(&server), Some(216.0));

    // A click on the front app's own window returns the keys to it.
    let (_, release) = click(&mut server, 150, 150, at(10));
    assert!(activations(&release).is_empty());
    assert_eq!(
        key_targets(&server.input(key_event(30, true), at(20))),
        [b.id]
    );
}

#[test]
fn a_release_follows_the_press_when_the_keys_move_in_between() {
    let (mut server, a, b, _, _) = panel_setup();
    let _ = click(&mut server, 510, 110, at(1));
    let down = server.input(key_event(30, true), at(5));
    assert_eq!(key_targets(&down), [a.id]);
    let _ = click(&mut server, 150, 150, at(10));
    let up = server.input(key_event(30, false), at(20));
    assert_eq!(key_targets(&up), [a.id]);
    assert_eq!(
        key_targets(&server.input(key_event(30, true), at(21))),
        [b.id]
    );
}

#[test]
fn the_panels_release_or_order_out_returns_the_keys_to_the_front_app() {
    for released in [false, true] {
        let (mut server, a, b, panel, _) = panel_setup();
        let _ = click(&mut server, 510, 110, at(1));
        assert_eq!(
            key_targets(&server.input(key_event(30, true), at(5))),
            [a.id]
        );
        let _ = server.input(key_event(30, false), at(6));
        let _ = if released {
            release(&mut server, panel)
        } else {
            order(&mut server, panel, OrderPlace::Out)
        };
        assert_eq!(server.active_pid(), Some(b.pid));
        assert_eq!(
            key_targets(&server.input(key_event(30, true), at(7))),
            [b.id]
        );
        let _ = server.input(key_event(30, false), at(8));
        // Ordering the panel in again does not bring the override back.
        if !released {
            let _ = order(&mut server, panel, OrderPlace::Above);
            assert_eq!(
                key_targets(&server.input(key_event(30, true), at(9))),
                [b.id]
            );
        }
    }
}

#[test]
fn a_front_request_ends_the_key_focus() {
    let (mut server, a, b, _, _) = panel_setup();
    let _ = click(&mut server, 510, 110, at(1));
    assert_eq!(
        key_targets(&server.input(key_event(30, true), at(5))),
        [a.id]
    );
    let _ = server.input(key_event(30, false), at(6));
    let _ = request_front(&mut server, a, a.pid, FrontOptions::empty());
    assert_eq!(server.active_pid(), Some(a.pid));
    let _ = request_front(&mut server, a, b.pid, FrontOptions::empty());
    assert_eq!(
        key_targets(&server.input(key_event(30, true), at(7))),
        [b.id]
    );
}

#[test]
fn tag_bits_other_than_16_are_stored_but_change_nothing_about_a_click() {
    let (mut server, a, _, a_window, _) = two_apps();
    for tag in [
        WindowTags::AVOIDS_ACTIVATION,
        WindowTags::DEFER_ORDERING,
        WindowTags::DEFER_ACTIVATION,
        WindowTags::IGNORE_AS_FRONT_WINDOW,
    ] {
        set_tags(&mut server, a_window, tag);
    }
    assert_eq!(
        server.window(a_window).unwrap().tags().bits(),
        (1 << 15) | (1 << 19) | (1 << 20) | (1 << 21)
    );
    let _ = click(&mut server, 10, 110, at(30));
    assert_eq!(server.active_pid(), Some(a.pid));
}

#[test]
fn a_click_on_a_desktop_window_activates_its_app_but_stays_below_app_windows() {
    let mut server = server();
    let finder = connect(&mut server, 10);
    let b = connect(&mut server, 20);
    let desktop = add_window(
        &mut server,
        finder,
        "Desktop",
        WindowLevel::DESKTOP_ICON,
        rect(0, 0, 1280, 800),
    );
    let window = add_window(
        &mut server,
        b,
        "B",
        WindowLevel::NORMAL,
        rect(100, 100, 200, 200),
    );
    assert_eq!(server.active_pid(), Some(b.pid));
    let _ = click(&mut server, 800, 500, at(1));
    assert_eq!(server.active_pid(), Some(finder.pid));
    let order: Vec<_> = server.visible_windows().map(Window::key).collect();
    assert_eq!(order, [desktop, window]);
}

#[test]
fn an_all_windows_request_raises_each_window_within_its_level() {
    let mut server = server();
    let a = connect(&mut server, 10);
    let b = connect(&mut server, 20);
    let desktop = add_window(
        &mut server,
        a,
        "Desktop",
        WindowLevel::DESKTOP_ICON,
        rect(0, 0, 1280, 800),
    );
    let a_window = add_window(
        &mut server,
        a,
        "A",
        WindowLevel::NORMAL,
        rect(0, 300, 100, 100),
    );
    let b_window = add_window(
        &mut server,
        b,
        "B",
        WindowLevel::NORMAL,
        rect(100, 100, 200, 200),
    );
    let _ = request_front(&mut server, b, a.pid, FrontOptions::ALL_WINDOWS);
    let order: Vec<_> = server.visible_windows().map(Window::key).collect();
    assert_eq!(order, [desktop, b_window, a_window]);
}

/// An app that is a UI element, with a window that can take the keyboard. It does not ask for the front.
fn ui_element(server: &mut Server, pid: u32) -> (Client, WindowKey) {
    let app = connect(server, pid);
    let _ = set_app_type(server, app, AppType::UiElement);
    let bounds = rect(0, 0, 400, 400);
    let window = add_window_quietly(server, app, "UI element", WindowLevel::NORMAL, bounds);
    (app, window)
}

/// A regular app in front, with a window.
fn regular_app(server: &mut Server, pid: u32) -> (Client, WindowKey) {
    let app = connect(server, pid);
    let bounds = rect(0, 0, 300, 300);
    let window = add_window(server, app, "App", WindowLevel::NORMAL, bounds);
    assert_eq!(server.active_pid(), Some(app.pid));
    (app, window)
}

/// The ways in which an app leaves the front: it quits, or its only window goes.
const WAYS_TO_LEAVE: [fn(&mut Server, Client, WindowKey) -> Outcome; 3] = [
    |server, app, _| server.disconnect(app.id),
    |server, _, window| order(server, window, OrderPlace::Out),
    |server, _, window| release(server, window),
];

#[test]
fn the_next_app_after_a_regular_one_is_the_regular_app_with_the_topmost_window() {
    for leave in WAYS_TO_LEAVE {
        let mut server = server();
        let (earlier, _) = regular_app(&mut server, 10);
        let _ = ui_element(&mut server, 20);
        let (next, next_window) = regular_app(&mut server, 30);
        let _ = request_front(&mut server, earlier, earlier.pid, FrontOptions::empty());
        let (dock, dock_window) = ui_element(&mut server, 40);
        let (front, front_window) = regular_app(&mut server, 50);
        let fx = leave(&mut server, front, front_window);
        assert_eq!(server.front_window(), Some(dock_window));
        assert_eq!(server.active_pid(), Some(next.pid));
        assert_eq!(server.front_window_for(next.pid), Some(next_window));
        assert_eq!(activations(&fx).last(), Some(&(next.id, true)));
        assert!(activations(&fx).iter().all(|&(to, _)| to != dock.id));
        // Also from under the window of the UI element.
        let fx = leave(&mut server, next, next_window);
        assert_eq!(server.front_window(), Some(dock_window));
        assert_eq!(server.active_pid(), Some(earlier.pid));
        assert_eq!(activations(&fx).last(), Some(&(earlier.id, true)));
    }
}

#[test]
fn an_app_that_quits_is_followed_by_a_regular_one_without_a_window_but_a_closed_window_is_not() {
    for (leave, quits) in WAYS_TO_LEAVE.into_iter().zip([true, false, false]) {
        let mut server = server();
        let [earlier, latest] = [10, 11].map(|pid| {
            let app = connect(&mut server, pid);
            let _ = request_front(&mut server, app, app.pid, FrontOptions::empty());
            app
        });
        let (agent, _) = ui_element(&mut server, 20);
        let _ = request_front(&mut server, agent, agent.pid, FrontOptions::empty());
        let (front, window) = regular_app(&mut server, 30);
        let fx = leave(&mut server, front, window);
        let next = if quits { latest } else { front };
        assert_eq!(server.active_pid(), Some(next.pid));
        assert_eq!(activations(&fx).len(), usize::from(quits));
        assert!(server.is_connected(earlier.pid));
    }
}

#[test]
fn the_owner_of_the_menu_bar_follows_a_ui_element_whichever_window_is_on_top() {
    for leave in WAYS_TO_LEAVE {
        let mut server = server();
        let (owner, owner_window) = regular_app(&mut server, 10);
        let _ = set_menu_bar(&mut server, owner, menu_bars(owner_window, Some(130.0)));
        let (agent, window) = ui_element(&mut server, 20);
        let other = connect(&mut server, 30);
        let bounds = rect(0, 0, 300, 300);
        add_window_quietly(&mut server, other, "Other", WindowLevel::NORMAL, bounds);
        let _ = order(&mut server, window, OrderPlace::Front);

        let fx = request_front(&mut server, agent, agent.pid, FrontOptions::empty());
        assert_eq!(server.active_pid(), Some(agent.pid));
        assert_eq!(activations(&fx), [(owner.id, false), (agent.id, true)]);
        let _ = move_pointer(&mut server, 500, 5, at(1));
        let on_bar = server.input(left(true), at(2));
        assert_eq!(events_to(&on_bar, owner.id).len(), 1, "it has the bar");
        let _ = server.input(left(false), at(3));

        let _ = leave(&mut server, agent, window);
        assert_eq!(server.active_pid(), Some(owner.pid));
        assert_eq!(highlight_x(&server), Some(130.0));
    }
}

/// Ask an app to hide, and let it say that it is done. Its windows stay where they are: the app orders them out itself.
fn hide(server: &mut Server, app: Client) -> Outcome {
    let request = AppShowHideOp {
        operation: ShowHideOperation::HIDE,
        process: psn_of(app.pid),
    };
    assert!(succeeded(&send(server, app, &request)));
    let _ = send(server, app, &DequeueHideOrShowServiceReq);
    let done = CompleteServiceReq {
        id: ServiceRequestId(1),
        result: 0,
    };
    send(server, app, &done)
}

#[test]
fn a_hidden_front_app_is_always_followed_by_another() {
    for with_windows in [true, false] {
        let mut server = server();
        let open = |server: &mut Server, pid| {
            if with_windows {
                regular_app(server, pid).0
            } else {
                let app = connect(server, pid);
                let _ = request_front(server, app, app.pid, FrontOptions::empty());
                app
            }
        };
        let [first, second, third] = [10, 11, 12].map(|pid| open(&mut server, pid));
        // One behind the front app leaves it there, whichever window is on top.
        let fx = hide(&mut server, first);
        assert_eq!(activations(&fx), []);
        // The window of the front app is still on top.
        let fx = hide(&mut server, third);
        assert_eq!(server.active_pid(), Some(second.pid));
        assert_eq!(
            activations(&fx),
            [(third.id, false), (second.id, true)],
            "with windows: {with_windows}"
        );
        // A hidden app is next only if no other is left.
        let _ = server.disconnect(second.id);
        assert!(server.active_pid().is_some_and(|pid| pid != second.pid));
    }
}

#[test]
fn an_app_behind_the_window_of_another_gives_up_the_front_when_it_is_hidden() {
    let mut server = server();
    let (other, window) = regular_app(&mut server, 10);
    let (front, front_window) = regular_app(&mut server, 11);
    let _ = order(&mut server, window, OrderPlace::Front);
    assert_eq!(server.active_pid(), Some(front.pid));
    let _ = order(&mut server, front_window, OrderPlace::Out);
    assert_eq!(
        server.active_pid(),
        Some(front.pid),
        "nothing says why it went"
    );
    let _ = hide(&mut server, front);
    assert_eq!(server.active_pid(), Some(other.pid));
}

#[test]
fn a_ui_element_can_not_be_hidden() {
    let mut server = server();
    let _ = regular_app(&mut server, 10);
    let (agent, _) = ui_element(&mut server, 20);
    let request = AppShowHideOp {
        operation: ShowHideOperation::HIDE,
        process: psn_of(agent.pid),
    };
    assert!(!succeeded(&send(&mut server, agent, &request)));
}

/// The type is the process's, also when the connection that registered its application is not the last to close.
#[test]
fn a_ui_element_is_one_until_its_last_connection_closes() {
    let mut server = server();
    let (owner, _) = regular_app(&mut server, 10);
    let (agent, _) = ui_element(&mut server, 20);
    let second = connect(&mut server, 20);
    let other = connect(&mut server, 30);
    let bounds = rect(0, 0, 300, 300);
    add_window_quietly(&mut server, other, "Other", WindowLevel::NORMAL, bounds);
    let _ = request_front(&mut server, agent, agent.pid, FrontOptions::empty());
    let _ = server.disconnect(agent.id);
    assert_eq!(server.active_pid(), Some(agent.pid));
    let _ = server.disconnect(second.id);
    assert_eq!(server.active_pid(), Some(owner.pid));
}

#[test]
fn with_only_ui_elements_left_no_app_is_in_front_and_a_key_brings_none_there() {
    let mut server = server();
    let (agent, window) = ui_element(&mut server, 20);
    let (front, _) = regular_app(&mut server, 10);
    let _ = server.disconnect(front.id);
    assert_eq!(server.active_pid(), None);
    assert_eq!(server.front_window(), Some(window));
    let fx = server.input(key_event(30, true), at(1));
    assert!(fx.events.is_empty());
    assert_eq!(server.active_pid(), None);
    // It can come to the front all the same if it asks.
    let _ = request_front(&mut server, agent, agent.pid, FrontOptions::empty());
    assert_eq!(server.active_pid(), Some(agent.pid));
}

#[test]
fn a_background_only_app_comes_to_the_front_only_if_no_other_app_is_visible() {
    let mut server = server();
    let (regular, _) = regular_app(&mut server, 10);
    let agent = connect(&mut server, 20);
    let _ = set_app_type(&mut server, agent, AppType::BackgroundOnly);
    let bounds = rect(0, 0, 300, 300);
    let window = add_window_quietly(&mut server, agent, "Agent", WindowLevel::NORMAL, bounds);
    let fx = request_front(&mut server, agent, agent.pid, FrontOptions::ALL_WINDOWS);
    assert_eq!(crate::client::retcode(fx.reply.as_ref().unwrap()), -606);
    assert_eq!(activations(&fx), []);
    assert_eq!(server.active_pid(), Some(regular.pid));
    // Nor does a click on its window bring it there.
    assert_eq!(server.front_window(), Some(window));
    let _ = move_pointer(&mut server, 50, 50, at(1));
    let _ = server.input(left(true), at(2));
    let _ = server.input(left(false), at(3));
    assert_eq!(server.active_pid(), Some(regular.pid));

    let _ = server.disconnect(regular.id);
    let fx = request_front(&mut server, agent, agent.pid, FrontOptions::empty());
    assert!(succeeded(&fx));
    assert_eq!(server.active_pid(), Some(agent.pid));
}

#[test]
fn a_background_only_app_in_front_does_not_give_way_to_a_hidden_one() {
    let mut server = server();
    let (hidden, _) = regular_app(&mut server, 10);
    let (agent, _) = regular_app(&mut server, 20);
    let _ = hide(&mut server, hidden);
    let _ = set_app_type(&mut server, agent, AppType::BackgroundOnly);
    assert_eq!(server.active_pid(), Some(agent.pid));
}

#[test]
fn a_dormant_app_is_a_regular_one_again_once_it_comes_to_the_front() {
    let mut server = server();
    let (idle, idle_window) = regular_app(&mut server, 10);
    let _ = set_menu_bar(&mut server, idle, menu_bars(idle_window, Some(130.0)));
    let (other, _) = regular_app(&mut server, 20);
    let (front, _) = regular_app(&mut server, 30);
    let _ = request_front(&mut server, idle, idle.pid, FrontOptions::empty());
    let _ = request_front(&mut server, front, front.pid, FrontOptions::empty());
    let _ = set_app_type(&mut server, idle, AppType::Dormant);
    // It was in front later than the other, but is no regular app now.
    let _ = hide(&mut server, front);
    assert_eq!(server.active_pid(), Some(other.pid));
    let fx = request_front(&mut server, idle, idle.pid, FrontOptions::empty());
    assert!(succeeded(&fx));
    assert_eq!(activations(&fx), [(other.id, false), (idle.id, true)]);
    assert_eq!(highlight_x(&server), Some(130.0), "it has the menu bar");
}

#[test]
fn a_front_app_that_turns_into_a_background_only_one_is_followed_by_another() {
    for app_type in [AppType::BackgroundOnly, AppType::Dormant] {
        let mut server = server();
        let (next, _) = regular_app(&mut server, 10);
        let (front, _) = regular_app(&mut server, 20);
        let fx = set_app_type(&mut server, front, app_type);
        assert_eq!(server.active_pid(), Some(next.pid));
        // The next one hears of it once the relay has answered.
        assert_eq!(activations(&fx), [(front.id, false)]);
        // Without another one it stays.
        let _ = set_app_type(&mut server, next, app_type);
        assert_eq!(server.active_pid(), Some(next.pid));
    }
}

#[test]
fn an_app_that_says_that_it_is_deactivated_stays_in_front() {
    let mut server = server();
    let _ = regular_app(&mut server, 10);
    let (front, _) = regular_app(&mut server, 20);
    let process = psn_of(front.pid);
    let fx = send(&mut server, front, &SetLastDeactivated { process });
    assert!(succeeded(&fx));
    assert_eq!(activations(&fx), []);
    assert_eq!(server.active_pid(), Some(front.pid));
}
