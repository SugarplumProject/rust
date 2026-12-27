//! From what devices report to [`Scroll`]s.

use std::time::Duration;

use euclid::Vector2D;
use sugarplum_models::{Desktop, DesktopVector, HostTime};

use super::wheel::{Distance, WheelAxis};
use super::{FixedLines, Scroll, ScrollPhase, WheelStep};

/// The points of a line, for a device that measures in points. A wheel has the same relation between the two.
const POINTS_PER_LINE: i32 = 10;

/// After this long without a report, fingers that move begin another gesture: the report that they were lifted was lost, or
/// they rested. How long is our choice, not Apple's. It only has to be longer than a pause in the middle of a gesture.
const LONGEST_REST: Duration = Duration::from_secs(1);

/// What a device for scrolling reported. An amount is positive downwards and to the right, as in Wayland and libinput.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrollReport {
    /// A wheel turned.
    Wheel {
        /// How far.
        steps: Vector2D<i32, WheelStep>,
        /// When, by the device's clock. How fast it turns decides how far it scrolls.
        time: HostTime,
    },
    /// Fingers on a trackpad moved.
    Fingers {
        /// How far. No movement on either axis says that they were lifted, or stopped scrolling.
        moved: DesktopVector,
        /// When, by the device's clock.
        time: HostTime,
    },
    /// Something else that measures in points moved this far. It does not say when it stops.
    Continuous(DesktopVector),
}

/// Turns the reports of all devices into scrolls. The direction is always the natural one: the document moves as the fingers
/// do, and turning a wheel down moves towards its start.
///
/// Phases are only given to fingers, since nothing else says when it stops. They were not recorded: a gesture has the phases
/// that Apple's documentation of `kCGScrollPhase` describes, and there is no momentum after it.
///
/// An amount that is no finite number counts as no movement on its axis.
#[derive(Debug, Default)]
pub struct Scroller {
    vertical: WheelAxis,
    horizontal: WheelAxis,
    fingers: Movement,
    /// Whether a gesture of fingers is under way, so that they have scrolled and not been lifted.
    in_gesture: bool,
    /// When fingers last reported anything.
    fingers_seen: HostTime,
    /// What moved that is neither a wheel nor fingers.
    continuous: Movement,
}

/// What of a movement in points has not scrolled yet, because there are only whole points and lines in a [`Scroll`].
#[derive(Clone, Copy, Debug, Default)]
struct Movement {
    /// Less than a point on each axis.
    points: DesktopVector,
    /// Points that make no line yet.
    line: Vector2D<i32, Desktop>,
}

impl Scroller {
    /// What a report scrolls, in order. That is nothing if it is less than a point, for example: then it adds to the next one.
    /// It is two scrolls if fingers move after a long rest, which ends one gesture and begins another.
    pub fn report(&mut self, report: ScrollReport) -> impl Iterator<Item = Scroll> + use<> {
        let scrolls = match report {
            ScrollReport::Wheel { steps, time } => [None, self.wheel(steps, time)],
            ScrollReport::Fingers { moved, time } => {
                let rested = time.saturating_duration_since(self.fingers_seen) > LONGEST_REST;
                self.fingers_seen = time;
                [
                    rested.then(|| self.end_gesture()).flatten(),
                    self.fingers(moved),
                ]
            }
            ScrollReport::Continuous(moved) => [None, self.continuous.by(moved)],
        };
        scrolls.into_iter().flatten()
    }

    /// Forget the gesture under way, as the server does at [`Input::ReleaseAll`](crate::Input::ReleaseAll), where it also ends
    /// it for the app. Fingers that go on moving begin another one.
    pub fn release(&mut self) {
        self.fingers = Movement::default();
        self.in_gesture = false;
    }

    fn wheel(&mut self, steps: Vector2D<i32, WheelStep>, time: HostTime) -> Option<Scroll> {
        // An axis that did not turn must not count as a turn of nothing.
        let turn = |axis: &mut WheelAxis, steps| match steps {
            0 => Distance::default(),
            steps => axis.turn(steps, time),
        };
        let x = turn(&mut self.horizontal, steps.x);
        let y = turn(&mut self.vertical, steps.y);
        ((x, y) != Default::default()).then(|| Scroll {
            lines: Vector2D::new(x.lines, y.lines),
            fixed_lines: Vector2D::new(x.fixed_lines, y.fixed_lines),
            points: Vector2D::new(x.points, y.points),
            continuous: false,
            inverted: true,
            phase: ScrollPhase::None,
        })
    }

    /// A gesture begins with the first whole point, so a touch that moves less is none.
    fn fingers(&mut self, moved: DesktopVector) -> Option<Scroll> {
        if moved == DesktopVector::zero() {
            return self.end_gesture();
        }
        let scroll = self.fingers.by(moved)?;
        let phase = if self.in_gesture {
            ScrollPhase::Changed
        } else {
            ScrollPhase::Began
        };
        self.in_gesture = true;
        Some(Scroll { phase, ..scroll })
    }

    /// Forget the gesture under way. Returns its end, if there is one.
    fn end_gesture(&mut self) -> Option<Scroll> {
        let was_in_gesture = self.in_gesture;
        self.release();
        was_in_gesture.then_some(Scroll {
            continuous: true,
            inverted: true,
            phase: ScrollPhase::Ended,
            ..Scroll::default()
        })
    }
}

impl Movement {
    /// Something moved on by this many points. Returns the whole ones as a scroll of no phase, if there are any.
    fn by(&mut self, moved: DesktopVector) -> Option<Scroll> {
        fn fixed_lines(points: i32) -> FixedLines {
            let fixed = i64::from(points) * 65536 / i64::from(POINTS_PER_LINE);
            FixedLines(i32::try_from(fixed).unwrap_or(if fixed < 0 { i32::MIN } else { i32::MAX }))
        }

        // A sum with one that is not finite would never be finite again.
        self.points += moved.map(|points| if points.is_finite() { points } else { 0.0 });
        // A float too large for the integer becomes its largest value.
        let points = self.points.map(|points| points as i32);
        if points == Vector2D::zero() {
            return None;
        }
        self.points = self.points.map(f64::fract);
        let line = self
            .line
            .zip(points, |rest, points| rest.saturating_add(points));
        self.line = line.map(|points| points % POINTS_PER_LINE).cast_unit();
        Some(Scroll {
            lines: line.map(|points| points / POINTS_PER_LINE).cast_unit(),
            fixed_lines: points.map(fixed_lines).cast_unit(),
            points,
            continuous: true,
            inverted: true,
            phase: ScrollPhase::None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOWN: Vector2D<i32, WheelStep> = Vector2D::new(0, 120);

    /// The only scroll of a report, if it has one.
    fn one(mut scrolls: impl Iterator<Item = Scroll>) -> Option<Scroll> {
        let first = scrolls.next();
        assert_eq!(scrolls.next(), None);
        first
    }

    const fn at(ms: u64) -> HostTime {
        HostTime::new(Duration::from_millis(ms))
    }

    /// What fingers scroll that moved this far, all at the same time.
    fn fingers(scroller: &mut Scroller, x: f64, y: f64) -> Option<Scroll> {
        one(scroller.report(ScrollReport::Fingers {
            moved: DesktopVector::new(x, y),
            time: at(1),
        }))
    }

    fn wheel(scroller: &mut Scroller, steps: Vector2D<i32, WheelStep>, ms: u64) -> Option<Scroll> {
        one(scroller.report(ScrollReport::Wheel {
            steps,
            time: at(ms),
        }))
    }

    #[test]
    fn a_wheel_scrolls_each_axis_at_its_own_speed_and_has_no_phase() {
        let mut scroller = Scroller::default();
        // Down and to the right are positive, as they were on Big Sur.
        let notch = Scroll {
            lines: Vector2D::new(0, 1),
            fixed_lines: Vector2D::new(FixedLines(0), FixedLines(6554)),
            points: Vector2D::new(0, 1),
            continuous: false,
            inverted: true,
            phase: ScrollPhase::None,
        };
        assert_eq!(wheel(&mut scroller, DOWN, 1000), Some(notch));
        let fast = wheel(&mut scroller, DOWN, 1020).unwrap();
        assert!(fast.points.y > 5, "{fast:?}");
        let both = wheel(&mut scroller, Vector2D::new(-120, 120), 1040).unwrap();
        assert!(both.points.y > fast.points.y, "{both:?}");
        // The first notch of the other axis is as slow as any.
        assert_eq!((both.lines.x, both.points.x), (-1, -1));
        assert_eq!(both.fixed_lines.x, FixedLines(-6554));
        // Neither a part of a notch nor nothing scrolls.
        assert_eq!(wheel(&mut scroller, Vector2D::new(0, 60), 1060), None);
        assert_eq!(wheel(&mut scroller, Vector2D::zero(), 1070), None);
    }

    #[test]
    fn fingers_begin_change_and_end_a_gesture() {
        let mut scroller = Scroller::default();
        let began = fingers(&mut scroller, 0.0, 12.0).unwrap();
        assert_eq!(
            began,
            Scroll {
                lines: Vector2D::new(0, 1),
                fixed_lines: Vector2D::new(FixedLines(0), FixedLines(78643)),
                points: Vector2D::new(0, 12),
                continuous: true,
                inverted: true,
                phase: ScrollPhase::Began,
            }
        );
        let changed = fingers(&mut scroller, -3.0, 9.0).unwrap();
        assert_eq!(changed.phase, ScrollPhase::Changed);
        assert_eq!(changed.points, Vector2D::new(-3, 9));
        // The two points of the first that made no line count here.
        assert_eq!(changed.lines, Vector2D::new(0, 1));
        let ended = fingers(&mut scroller, 0.0, 0.0).unwrap();
        assert_eq!(
            ended,
            Scroll {
                continuous: true,
                inverted: true,
                phase: ScrollPhase::Ended,
                ..Scroll::default()
            }
        );
        // It ends once, and the next movement begins another one.
        assert_eq!(fingers(&mut scroller, 0.0, 0.0), None);
        let next = fingers(&mut scroller, 0.0, 9.0).unwrap();
        assert_eq!((next.phase, next.lines.y), (ScrollPhase::Began, 0));
    }

    #[test]
    fn parts_of_a_point_add_up_and_too_few_make_no_gesture() {
        let mut scroller = Scroller::default();
        let mut scrolled = Vec::new();
        for _ in 0..8 {
            scrolled.extend(fingers(&mut scroller, 0.0, -0.375));
        }
        assert_eq!(
            scrolled
                .iter()
                .map(|scroll| (scroll.points.y, scroll.phase))
                .collect::<Vec<_>>(),
            [
                (-1, ScrollPhase::Began),
                (-1, ScrollPhase::Changed),
                (-1, ScrollPhase::Changed)
            ]
        );
        assert!(fingers(&mut scroller, 0.0, 0.0).is_some());
        assert_eq!(fingers(&mut scroller, 0.5, 0.5), None);
        assert_eq!(fingers(&mut scroller, 0.0, 0.0), None);
        // What was left of that touch is not part of the next.
        assert_eq!(fingers(&mut scroller, 0.75, 0.75), None);
    }

    #[test]
    fn a_released_gesture_is_over_and_moving_on_begins_another() {
        let mut scroller = Scroller::default();
        assert!(fingers(&mut scroller, 0.0, 5.0).is_some());
        scroller.release();
        assert_eq!(fingers(&mut scroller, 0.0, 0.0), None);
        assert!(fingers(&mut scroller, 0.0, 5.0).is_some());
        scroller.release();
        let on = fingers(&mut scroller, 0.0, 5.0).unwrap();
        assert_eq!(on.phase, ScrollPhase::Began);
    }

    #[test]
    fn what_says_no_end_has_no_phase() {
        let mut scroller = Scroller::default();
        let mut by = |y| one(scroller.report(ScrollReport::Continuous(DesktopVector::new(0.0, y))));
        assert_eq!(by(0.5), None);
        for points in [1, 1] {
            let scroll = by(1.0).unwrap();
            assert_eq!((scroll.points.y, scroll.phase), (points, ScrollPhase::None));
            assert!(scroll.continuous && scroll.inverted);
        }
        assert_eq!(by(0.0), None);
        let most = by(1e300).unwrap();
        assert_eq!((most.points.y, most.fixed_lines.y.0), (i32::MAX, i32::MAX));
    }

    #[test]
    fn a_gesture_ends_for_fingers_that_move_again_after_more_than_a_second() {
        let mut scroller = Scroller::default();
        let mut by = |y, ms| {
            let moved = DesktopVector::new(0.0, y);
            let report = ScrollReport::Fingers {
                moved,
                time: at(ms),
            };
            scroller
                .report(report)
                .map(|scroll| (scroll.phase, scroll.points.y))
                .collect::<Vec<_>>()
        };
        let (began, changed) = (ScrollPhase::Began, ScrollPhase::Changed);
        let ended = (ScrollPhase::Ended, 0);
        assert_eq!(by(5.0, 5000), [(began, 5)]);
        // Less than a point is a report too.
        assert_eq!(by(0.5, 5900), []);
        assert_eq!(by(5.0, 6900), [(changed, 5)]);
        assert_eq!(by(5.75, 7901), [ended, (began, 5)]);
        // Neither the part of a point before the rest nor one that begins no gesture counts after it.
        assert_eq!(by(0.75, 9000), [ended]);
        assert_eq!(by(0.75, 10_001), []);
        // Fingers that rested and then were lifted end it once.
        assert_eq!(by(5.0, 10_002), [(began, 5)]);
        assert_eq!(by(0.0, 12_000), [ended]);
        assert_eq!(by(0.0, 14_000), []);
        // A clock that goes back is no rest.
        assert_eq!(by(5.0, 14_001), [(began, 5)]);
        assert_eq!(by(5.0, 1000), [(changed, 5)]);
    }

    #[test]
    fn an_amount_that_is_not_finite_moves_nothing_and_breaks_nothing() {
        for odd in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut scroller = Scroller::default();
            assert_eq!(
                fingers(&mut scroller, 0.0, 5.0).unwrap().phase,
                ScrollPhase::Began
            );
            // It is not the end of the gesture, and the other axis goes on.
            assert_eq!(fingers(&mut scroller, odd, odd), None);
            let other = fingers(&mut scroller, 3.0, odd).unwrap();
            assert_eq!(
                (other.points, other.phase),
                (Vector2D::new(3, 0), ScrollPhase::Changed)
            );
            let next = fingers(&mut scroller, 0.0, 4.0).unwrap();
            assert_eq!(
                (next.points, next.phase),
                (Vector2D::new(0, 4), ScrollPhase::Changed)
            );

            let mut by =
                |x, y| one(scroller.report(ScrollReport::Continuous(DesktopVector::new(x, y))));
            assert_eq!(by(odd, odd), None);
            assert_eq!(by(odd, 2.0).unwrap().points, Vector2D::new(0, 2));
            assert_eq!(by(2.0, 2.0).unwrap().points, Vector2D::new(2, 2));
        }
    }
}
