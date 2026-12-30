//! The replies to the questions about the menu bar's status items.

use sugarplum_models::{AppearanceTheme, DisplayUuid};
use sugarplum_skylight_protocol_base::formats::plist::{Dictionary, PropertyList, Value};

pub use crate::_generated::replies::*;

/// The reply plist of [`CopySystemStatusBarMetrics`](crate::CopySystemStatusBarMetrics) for one display, which is
/// the active one: the appearances its status items are to be drawn for, and the one that is shown now.
#[must_use]
pub fn status_bar_metrics(
    display: DisplayUuid,
    appearances: &[AppearanceTheme],
    current: AppearanceTheme,
) -> PropertyList {
    let dictionary = |entries: Vec<(&str, Value)>| -> Value {
        Value::from(entries.into_iter().collect::<Dictionary>())
    };
    let appearances: Vec<_> = appearances
        .iter()
        .map(|theme| Value::from(theme.0))
        .collect();
    let shown = dictionary(vec![
        ("currentAppearance", Value::from(current.0)),
        ("appearances", Value::from(appearances)),
        ("identifier", Value::from(display.to_string())),
    ]);
    PropertyList::write(&dictionary(vec![
        ("activeDisplayIdentifier", Value::from(display.to_string())),
        ("displays", Value::from(vec![shown])),
    ]))
}
