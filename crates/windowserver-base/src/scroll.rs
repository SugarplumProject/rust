//! What a scroll is to the server: amounts as macOS has them. A [`Scroller`] says how far a turn of a wheel or a move on a
//! trackpad scrolls, for whoever reads the devices.

mod scroller;
mod wheel;

use euclid::Vector2D;
use sugarplum_models::Desktop;

pub use scroller::{ScrollReport, Scroller};

/// The unit of a distance in lines of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {}

/// The unit of how far a wheel turned: a 120th of a notch, as evdev and libinput count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelStep {}

/// A number of lines as signed 16.16 fixed point: 65536 is one line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(transparent)]
pub struct FixedLines(pub i32);

/// One step of scrolling.
///
/// `y` is vertical and `x` horizontal. An amount is positive towards the top and the left of the document, and it is what the
/// app scrolls by: where the device's direction is inverted, that was done already. The three amounts are the same distance
/// in the units of different apps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scroll {
    /// In whole lines.
    pub lines: Vector2D<i32, Line>,
    /// In lines and parts of them.
    pub fixed_lines: Vector2D<FixedLines, Line>,
    /// In points.
    pub points: Vector2D<i32, Desktop>,
    /// The device measures in points, as a trackpad does, and not in the notches of a wheel.
    pub continuous: bool,
    /// The amounts are the opposite of the device's direction, as with natural scrolling.
    pub inverted: bool,
    /// Where this is in a gesture.
    pub phase: ScrollPhase,
}

impl Scroll {
    /// This and the scroll that comes right after it as one, which goes as far as the two together. `None` if they are not
    /// alike, or if one of them begins or ends a gesture, which an app must be told of.
    pub(crate) fn merged(self, later: Self) -> Option<Self> {
        let alike = (self.continuous, self.inverted, self.phase)
            == (later.continuous, later.inverted, later.phase);
        (alike && self.is_only_an_amount()).then(|| Self {
            lines: self.lines.zip(later.lines, i32::saturating_add).cast_unit(),
            fixed_lines: self
                .fixed_lines
                .zip(later.fixed_lines, |one, other| {
                    FixedLines(one.0.saturating_add(other.0))
                })
                .cast_unit(),
            points: self
                .points
                .zip(later.points, i32::saturating_add)
                .cast_unit(),
            ..later
        })
    }

    /// Whether this says nothing but how far to scroll, so that it neither begins nor ends a gesture.
    pub(crate) const fn is_only_an_amount(self) -> bool {
        matches!(self.phase, ScrollPhase::None | ScrollPhase::Changed)
    }

    /// The end of the gesture that this scroll belongs to, which moves nothing.
    pub(crate) fn end(self) -> Self {
        Self {
            continuous: self.continuous,
            inverted: self.inverted,
            phase: ScrollPhase::Ended,
            ..Self::default()
        }
    }
}

/// Where a [`Scroll`] is in a gesture on a trackpad. The numbers are those of `kCGScrollPhase`, which Apple publishes. No event
/// with one was recorded.
///
/// It is written by hand, because it has only the phases that this server sends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum ScrollPhase {
    /// In none, as for a wheel.
    #[default]
    None = 0,
    /// `kCGScrollPhaseBegan`: the first of the gesture.
    Began = 1,
    /// `kCGScrollPhaseChanged`: the fingers moved on.
    Changed = 2,
    /// `kCGScrollPhaseEnded`: the fingers were lifted.
    Ended = 4,
}
