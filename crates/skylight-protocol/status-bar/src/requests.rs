//! The requests about the menu bar's status items, and the enum that decodes them.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/requests/generated.rs"));
}

use sugarplum_skylight_protocol_base::calls;

pub use generated::*;

calls! {
    /// A decoded question about the menu bar's status items.
    StatusBarCall -> StatusBarReply {
        PreferredPosition(SystemStatusBarGetWindowPreferredPosition),
        Metrics(CopySystemStatusBarMetrics),
    }
}
