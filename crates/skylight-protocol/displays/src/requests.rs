//! The requests about the displays, and the enum that decodes them.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/requests/generated.rs"));
}

use sugarplum_skylight_protocol_base::calls;

pub use generated::*;

calls! {
    /// A decoded routine about the displays.
    DisplayCall -> DisplayReply {
        SystemState(GetDisplaySystemState),
        SeedValid(DisplayChangedSeedCheckValidity),
        RefreshTiming(DisplayGetRefreshTiming),
        PresetCount(DisplayGetPresetCount),
        ThermallyLimited(DisplayIsThermallyLimited),
        DisplayInfo(CopyDisplayInfoDictionary),
        Accelerator(AcceleratorForDisplayNumber),
        DisplayService(ServiceForDisplayNumber),
    }
}
