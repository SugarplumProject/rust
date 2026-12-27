//! How far a turn of a wheel scrolls: further the faster it turns, by the numbers of Big Sur.
//!
//! It is derived from recordings of Big Sur 20G1443 and the constants Apple publishes in `IOHIDFamily` (APSL 2.0). It gives the
//! whole lines and points of every notch of `scroll-wheel-3`. The setting of the acceleration is Big Sur's default, 0.3125, the
//! only one recorded.

use std::collections::VecDeque;
use std::time::Duration;

use sugarplum_models::HostTime;

use super::FixedLines;

/// The steps of a notch ([`WheelStep`](super::WheelStep)).
const STEPS_PER_NOTCH: i32 = 120;

/// How many turns count for the speed.
const HISTORY: usize = 8;
/// A turn longer than this after the one before starts anew.
const PAUSE: Duration = Duration::from_millis(500);
/// The turns that count for the speed are those of about this time.
const WINDOW: Duration = Duration::from_millis(500);
/// The longest time between two turns that count. No turn before such a gap does.
const LONGEST_GAP: Duration = Duration::from_millis(150);

/// A quadratic in the mean gap in ms, highest power first, which gives the speed of one notch for each turn.
const SPEED: [f64; 3] = [2.0 / 65536.0, -955.0 / 65536.0, 98369.0 / 65536.0];
/// The least speed.
const SLOWEST: f64 = 1.0 / 65536.0;

/// The scrolling speed that is set: 0 has no acceleration, 1 has all of [`FASTEST`].
const SETTING: f64 = 0.3125;
/// Distances for speeds at the setting 1, both in the units of the table that Apple publishes.
const FASTEST: [(f64, f64); 9] = [
    (0.4423, 0.375),
    (4.3074, 16.5),
    (12.0, 95.0),
    (22.9201, 139.0),
    (29.2306, 148.5),
    (34.4568, 150.0),
    (36.384, 150.0),
    (38.0, 150.0),
    (40.0, 150.0),
];
/// The counts per inch of a wheel, the frames per second and the points per inch of a screen to which the table applies.
const WHEEL_RESOLUTION: f64 = 9.0;
const FRAME_RATE: f64 = 67.0;
const SCREEN_RESOLUTION: f64 = 96.0;

/// The points that a speed scrolls, as the corners of a line that starts at `(0, 0)`. It goes on after the last corner as
/// between the last two.
const CURVE: [(f64, f64); FASTEST.len()] = {
    let mut curve = FASTEST;
    let mut at = 0;
    while at < curve.len() {
        let (speed, fastest) = curve[at];
        // Without acceleration, the distance is the speed.
        let distance = speed + (fastest - speed) * SETTING;
        curve[at] = (
            speed * WHEEL_RESOLUTION / FRAME_RATE,
            distance * SCREEN_RESOLUTION / FRAME_RATE,
        );
        at += 1;
    }
    curve
};

/// What a point is in 16.16 lines: a tenth, rounded up.
const FIXED_LINES_PER_POINT: f64 = 6554.0;

/// A distance along one axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Distance {
    pub lines: i32,
    pub fixed_lines: FixedLines,
    pub points: i32,
}

/// A turn that counts for the speed.
#[derive(Clone, Copy, Debug)]
struct Turn {
    /// The time since the turn before, the longest there is for the first.
    gap: Duration,
    /// How far it went, whichever way.
    notches: f64,
}

/// One axis of a wheel, and how it turned lately.
///
/// Big Sur was recorded with whole notches only. Here the parts of a notch that a high-resolution wheel reports add up until
/// they make one, which then counts as one of an ordinary wheel. That is our choice: such a wheel scrolls as far and as fast
/// as any other, and turning it back takes back a part that has not scrolled yet.
#[derive(Debug, Default)]
pub(crate) struct WheelAxis {
    /// Steps that make no notch yet.
    rest: i32,
    /// When it last turned a notch, and whether that was in the positive direction.
    last: Option<(HostTime, bool)>,
    /// The latest turns, the newest last.
    history: VecDeque<Turn>,
}

impl WheelAxis {
    /// The wheel turned by `steps` at `time`. Returns how far that scrolls, which is nothing until there is a whole notch.
    pub fn turn(&mut self, steps: i32, time: HostTime) -> Distance {
        self.rest = self.rest.saturating_add(steps);
        let notches = self.rest / STEPS_PER_NOTCH;
        self.rest %= STEPS_PER_NOTCH;
        if notches == 0 {
            return Distance::default();
        }
        let points = curve(self.speed(notches, time)).max(1.0);
        let fixed_lines = points * FIXED_LINES_PER_POINT;
        let sign = notches.signum();
        // A float too large for the integer becomes its largest value.
        Distance {
            lines: sign * ((fixed_lines / 65536.0) as i32).max(1),
            fixed_lines: FixedLines(sign * fixed_lines as i32),
            points: sign * points.ceil() as i32,
        }
    }

    /// Add a turn to the history, and return the speed with it.
    fn speed(&mut self, notches: i32, time: HostTime) -> f64 {
        let positive = notches > 0;
        let (gap, same_direction) = match self.last.replace((time, positive)) {
            Some((last, direction)) => {
                (time.saturating_duration_since(last), direction == positive)
            }
            None => (Duration::MAX, true),
        };
        if !same_direction || gap > PAUSE {
            self.history.clear();
        }
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(Turn {
            gap,
            notches: f64::from(notches.unsigned_abs()),
        });

        let (mut count, mut elapsed, mut turned) = (0.0, Duration::ZERO, 0.0);
        for turn in self.history.iter().rev() {
            count += 1.0;
            turned += turn.notches;
            elapsed += turn.gap.min(LONGEST_GAP);
            if turn.gap > LONGEST_GAP || elapsed >= WINDOW {
                break;
            }
        }
        // The mean in ms, which is what the quadratic takes. It is at most LONGEST_GAP.
        let gap = (elapsed.as_secs_f64() * 1000.0 / count).max(1.0);
        let [square, linear, constant] = SPEED;
        let per_notch = (square * gap + linear) * gap + constant;
        let speed = (per_notch * turned / count).max(SLOWEST);
        if count > 2.0 {
            speed * f64::sqrt(count)
        } else {
            speed
        }
    }
}

/// The points that a speed scrolls ([`CURVE`]).
fn curve(speed: f64) -> f64 {
    let mut from = (0.0, 0.0);
    let mut slope = 0.0;
    for to in CURVE {
        slope = (to.1 - from.1) / (to.0 - from.0);
        if speed <= to.0 {
            break;
        }
        from = to;
    }
    from.1 + slope * (speed - from.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTCH: i32 = STEPS_PER_NOTCH;

    fn at(ms: f64) -> HostTime {
        HostTime::new(Duration::from_secs_f64(ms / 1000.0))
    }

    /// The points of whole notches at these times in ms.
    fn points(axis: &mut WheelAxis, notch: i32, times: &[f64]) -> Vec<i32> {
        times
            .iter()
            .map(|&ms| axis.turn(notch, at(ms)).points)
            .collect()
    }

    #[test]
    fn every_recorded_notch_scrolls_as_far_as_on_big_sur() {
        let recorded = include_str!("../../tests/fixtures/scroll-wheel-3.txt");
        let (mut vertical, mut horizontal) = (WheelAxis::default(), WheelAxis::default());
        let mut count = 0;
        for line in recorded.lines().filter(|line| !line.starts_with('#')) {
            let [time, axis, lines, fixed_lines, points] = line.split(' ').collect::<Vec<_>>()[..]
            else {
                panic!("five columns in {line}");
            };
            let fixed_lines: f64 = fixed_lines.parse().unwrap();
            let axis = match axis {
                "vertical" => &mut vertical,
                "horizontal" => &mut horizontal,
                _ => panic!("no axis in {line}"),
            };
            let notch = if fixed_lines > 0.0 { NOTCH } else { -NOTCH };
            let ours = axis.turn(notch, at(time.parse().unwrap()));
            assert_eq!(ours.lines, lines.parse::<i32>().unwrap(), "{line}");
            if points != "?" {
                assert_eq!(ours.points, points.parse::<i32>().unwrap(), "{line}");
            }
            // The recorded times are rounded to 0.1 ms.
            let difference = f64::from(ours.fixed_lines.0) / 65536.0 - fixed_lines;
            assert!(difference.abs() < 0.003, "{difference} in {line}");
            count += 1;
        }
        assert_eq!(count, 91);
    }

    #[test]
    fn a_slow_notch_is_a_point_and_a_tenth_of_a_line() {
        let slow = Distance {
            lines: 1,
            fixed_lines: FixedLines(6554),
            points: 1,
        };
        let mut axis = WheelAxis::default();
        assert_eq!(axis.turn(NOTCH, at(0.0)), slow);
        assert_eq!(axis.turn(NOTCH, at(400.0)), slow);
    }

    #[test]
    fn turning_back_and_a_long_pause_start_anew() {
        let steady = [0.0, 20.0, 40.0, 60.0];
        let mut axis = WheelAxis::default();
        let first = points(&mut axis, NOTCH, &steady);
        assert!(first.is_sorted() && first[3] > 30, "{first:?}");
        // What came before the pause does not count.
        assert_eq!(
            points(&mut axis, NOTCH, &steady.map(|ms| ms + 1000.0)),
            first
        );
        // Nor what was turned the other way, here at once.
        let back = points(&mut axis, -NOTCH, &[1080.0, 1100.0]);
        let mut fresh = WheelAxis::default();
        let _ = fresh.turn(NOTCH, at(1060.0));
        assert_eq!(back, points(&mut fresh, -NOTCH, &[1080.0, 1100.0]));
        assert!(back[0] < 0 && back[0].abs() < first[3]);
    }

    #[test]
    fn parts_of_a_notch_add_up_to_what_a_whole_one_scrolls() {
        let (mut whole, mut parts) = (WheelAxis::default(), WheelAxis::default());
        for notch in 1..10 {
            let time = f64::from(notch) * 40.0;
            for part in 1..8 {
                let none = parts.turn(NOTCH / 8, at(time - 40.0 + f64::from(part) * 5.0));
                assert_eq!(none, Distance::default());
            }
            let last = parts.turn(NOTCH / 8, at(time));
            assert_eq!(last, whole.turn(NOTCH, at(time)), "notch {notch}");
        }
        // Half a notch back and forth is nothing.
        let mut axis = WheelAxis::default();
        for steps in [60, -60, 60, -60, -60] {
            assert_eq!(axis.turn(steps, at(0.0)), Distance::default());
        }
        assert_eq!(axis.turn(-60, at(0.0)).lines, -1);
    }

    #[test]
    fn several_notches_in_one_turn_are_faster_than_one() {
        let twice = |notches: i32| {
            let mut axis = WheelAxis::default();
            points(&mut axis, notches * NOTCH, &[0.0, 50.0])[1]
        };
        assert!(twice(3) > twice(1));
        // No turn is too large.
        assert_eq!(
            WheelAxis::default().turn(i32::MIN, at(0.0)).lines.signum(),
            -1
        );
    }

    #[test]
    fn the_curve_goes_on_after_its_last_corner() {
        let [.., (before, low), (last, high)] = CURVE;
        assert!((curve(last) - high).abs() < 1e-9);
        let further = curve(2.0f64.mul_add(last, -before));
        assert!((further - (2.0f64.mul_add(high, -low))).abs() < 1e-9);
        assert!(curve(0.0).abs() < 1e-9);
    }
}
