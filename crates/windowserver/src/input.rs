//! Smithay input events in the terms the server routes.

use std::time::Duration;

use smithay::backend::input::{
    Axis, AxisSource, ButtonState, InputBackend, InputEvent, KeyState, KeyboardKeyEvent,
    PointerAxisEvent, PointerButtonEvent,
};
use sugarplum_models::{DesktopPoint, DesktopVector, EvdevCode, HostTime, XkbKeycode};
use sugarplum_windowserver_base::{Input, ScrollReport};

/// The server's input for a backend event, or `None` for events it ignores.
/// `map_absolute` converts an absolute motion event to a desktop position.
/// Relative motion and scrolling ([`scroll_report`]) depend on the output's scale, so backends handle them.
pub fn translate<B: InputBackend>(
    event: InputEvent<B>,
    map_absolute: impl FnOnce(&B::PointerMotionAbsoluteEvent) -> DesktopPoint,
) -> Option<Input> {
    Some(match event {
        InputEvent::PointerMotionAbsolute { event, .. } => Input::Motion(map_absolute(&event)),
        InputEvent::PointerButton { event, .. } => Input::Button {
            code: EvdevCode(event.button_code()),
            down: event.state() == ButtonState::Pressed,
        },
        InputEvent::Keyboard { event, .. } => Input::Key {
            code: XkbKeycode(event.key_code().raw()),
            down: event.state() == KeyState::Pressed,
        },
        _ => return None,
    })
}

/// What a wheel or a trackpad did. `to_points` converts an amount in the backend's pixels.
///
/// A trackpad, or a wheel that does not say how many notches it turned, reports pixels. Smithay's amounts are positive
/// downwards and to the right, as those of the report.
pub fn scroll_report<B: InputBackend>(
    event: &impl PointerAxisEvent<B>,
    to_points: impl FnOnce(f64, f64) -> DesktopVector,
) -> ScrollReport {
    let time = HostTime::new(Duration::from_micros(event.time().micros()));
    let steps = |axis| event.amount_v120(axis);
    let (x, y) = (steps(Axis::Horizontal), steps(Axis::Vertical));
    if x.is_some() || y.is_some() {
        // winit has notches as fractions, whose steps can be a little off a whole number.
        let steps = |amount: Option<f64>| amount.unwrap_or_default().round() as i32;
        return ScrollReport::Wheel {
            steps: euclid::vec2(steps(x), steps(y)),
            time,
        };
    }
    let amount = |axis| event.amount(axis).unwrap_or_default();
    let moved = to_points(amount(Axis::Horizontal), amount(Axis::Vertical));
    match event.source() {
        AxisSource::Finger => ScrollReport::Fingers { moved, time },
        AxisSource::Wheel | AxisSource::WheelTilt | AxisSource::Continuous => {
            ScrollReport::Continuous(moved)
        }
    }
}

#[cfg(test)]
mod tests {
    use smithay::backend::input::{AxisRelativeDirection, Event, InputTime};
    use smithay::backend::winit::{WinitInput, WinitVirtualDevice};

    use super::*;

    /// What a device says, as `(horizontal, vertical)`.
    struct AxisEvent {
        source: AxisSource,
        steps: (Option<f64>, Option<f64>),
        pixels: (Option<f64>, Option<f64>),
    }

    impl Event<WinitInput> for AxisEvent {
        fn time(&self) -> InputTime {
            InputTime::from_micros(1_234_567)
        }

        fn device(&self) -> WinitVirtualDevice {
            WinitVirtualDevice
        }
    }

    impl PointerAxisEvent<WinitInput> for AxisEvent {
        fn amount(&self, axis: Axis) -> Option<f64> {
            match axis {
                Axis::Horizontal => self.pixels.0,
                Axis::Vertical => self.pixels.1,
            }
        }

        fn amount_v120(&self, axis: Axis) -> Option<f64> {
            match axis {
                Axis::Horizontal => self.steps.0,
                Axis::Vertical => self.steps.1,
            }
        }

        fn source(&self) -> AxisSource {
            self.source
        }

        fn relative_direction(&self, _: Axis) -> AxisRelativeDirection {
            AxisRelativeDirection::Identical
        }
    }

    /// The report of an event, with two pixels to a point.
    fn report(event: &AxisEvent) -> ScrollReport {
        scroll_report(event, |x, y| DesktopVector::new(x / 2.0, y / 2.0))
    }

    /// When every event happens.
    const TIME: HostTime = HostTime::from_nanos(1_234_567_000);

    #[test]
    fn a_wheel_reports_steps_and_the_time_of_the_device() {
        let time = TIME;
        let turned = |x, y| AxisEvent {
            source: AxisSource::Wheel,
            steps: (x, y),
            // Libinput has both, and the pixels say nothing about how far to scroll.
            pixels: (Some(15.0), Some(15.0)),
        };
        assert_eq!(
            report(&turned(None, Some(120.0))),
            ScrollReport::Wheel {
                steps: euclid::vec2(0, 120),
                time
            }
        );
        assert_eq!(
            report(&turned(Some(-240.0), Some(7.999_999))),
            ScrollReport::Wheel {
                steps: euclid::vec2(-240, 8),
                time
            }
        );
    }

    #[test]
    fn everything_else_reports_points() {
        let moved = |source, x, y| AxisEvent {
            source,
            steps: (None, None),
            pixels: (x, y),
        };
        let points = DesktopVector::new(-1.5, 4.0);
        assert_eq!(
            report(&moved(AxisSource::Finger, Some(-3.0), Some(8.0))),
            ScrollReport::Fingers {
                moved: points,
                time: TIME
            }
        );
        for source in [AxisSource::Continuous, AxisSource::Wheel] {
            assert_eq!(
                report(&moved(source, Some(-3.0), Some(8.0))),
                ScrollReport::Continuous(points)
            );
        }
        // The end of a gesture, on the only axis that moved.
        assert_eq!(
            report(&moved(AxisSource::Finger, None, Some(0.0))),
            ScrollReport::Fingers {
                moved: DesktopVector::zero(),
                time: TIME
            }
        );
    }
}
