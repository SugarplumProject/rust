//! What a scroll is to the server: amounts as macOS has them. How far a turn of a wheel or a move on a trackpad scrolls is
//! for whoever reads the device to say.

use euclid::Vector2D;
use sugarplum_models::Desktop;

/// The unit of a distance in lines of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {}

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

/// Where a [`Scroll`] is in a gesture on a trackpad, numbered as `kCGScrollPhase`.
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
