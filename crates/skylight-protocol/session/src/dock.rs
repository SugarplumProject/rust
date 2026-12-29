//! Where the Dock is.

mod replies;
mod requests;

use euclid::Rect;
use sugarplum_models::{Desktop, DockOrientation, DockReason};
use sugarplum_skylight_protocol_base::body::{BodyReader, Words};
use sugarplum_skylight_protocol_base::layout::Run;
use sugarplum_skylight_protocol_base::message::{MessageBuilder, MigError};

pub use replies::*;
pub use requests::*;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/DockFrame.txt"))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockFrame {
    /// The Dock's bounds in points.
    pub frame: Rect<f32, Desktop>,
    /// Why it has them.
    pub reason: DockReason,
    /// Which edge it is on.
    pub orientation: DockOrientation,
}

/// The bounds, the reason and the orientation.
impl Words for DockFrame {
    const RUNS: &'static [Run] = &[
        Rect::<f32, Desktop>::RUNS[0],
        DockReason::RUNS[0],
        DockOrientation::RUNS[0],
    ];
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        Ok(Self {
            frame: body.value()?,
            reason: body.value()?,
            orientation: body.value()?,
        })
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        let Self {
            frame,
            reason,
            orientation,
        } = self;
        message.value(frame).value(reason).value(orientation)
    }
}

#[cfg(test)]
mod tests;
