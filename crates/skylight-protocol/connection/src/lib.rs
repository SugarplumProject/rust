//! The connection-level routines a client calls around its windows: event coalescing, update batching, hot keys,
//! connection properties, cursors, show/hide requests between processes and color spaces.
//!
//! Layouts are from the Big Sur recordings (`goal27-mig-paired-3` and `-nohost`, decoded with
//! `harness/macos-probe/mig-samples.py`). Every type says which fields are understood.
//! How that is known is in the book, or here for a request that has a type of our own. A request that the recordings show
//! without a reply port (header bits `0x1100`) gets no reply from the server whatever this crate could build: the relay
//! passes a zero token.
//!
//! [`event_stream`] is the format of what `GetPortStreamOutofline` returns.

#![forbid(unsafe_code)]

mod color_spaces;
mod cursors;
pub mod event_stream;
mod events;
mod hot_keys;
mod key_focus;
mod show_hide;
mod structural_regions;
mod updates;

/// What the build generates from the definitions of the messages.
#[doc(hidden)]
mod _generated {
    include!(concat!(env!("OUT_DIR"), "/_generated.rs"));
}

use derive_more::{AsRef, From};
use sugarplum_skylight_protocol_base::formats::plist::{PropertyList, Value};

pub use _generated::properties::{replies::*, requests::*};
pub use _generated::*;
pub use color_spaces::*;
pub use cursors::*;
pub use events::*;
pub use hot_keys::*;
pub use key_focus::*;
pub use show_hide::*;
pub use structural_regions::*;
pub use updates::*;

/// What a trackpad with pressure sensing does: a property list, or no bytes for no configuration.
#[derive(Clone, Debug, PartialEq, Eq, From, AsRef)]
#[from(PropertyList, Vec<u8>)]
#[as_ref([u8])]
pub struct PressureConfiguration(PropertyList);

impl PressureConfiguration {
    /// How many bytes it has.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.0.len()
    }

    /// Whether Apple's server takes it: none, or a dictionary with 1 for `Version` and, for `Behaviors`, an array of
    /// dictionaries that each have a number for `BehaviorID` (`_mthid_unserializeGestureConfiguration` in MultitouchSupport).
    /// That function also reads property lists that are not binary, which no client sends.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        fn is_configuration(value: &Value) -> bool {
            let entry = |key| value.as_dictionary()?.get(key);
            let is_behavior = |behavior: &Value| {
                let id = behavior.as_dictionary().and_then(|it| it.get("BehaviorID"));
                matches!(id, Some(Value::Integer(_) | Value::Real(_)))
            };
            entry("Version").and_then(Value::as_signed_integer) == Some(1)
                && entry("Behaviors")
                    .and_then(Value::as_array)
                    .is_some_and(|behaviors| behaviors.iter().all(is_behavior))
        }
        self.0.is_empty() || self.0.read().is_some_and(|value| is_configuration(&value))
    }
}

#[cfg(test)]
mod tests;
