//! The limit of the requests about hot keys.

use sugarplum_models::HotKeyId;

/// The highest symbolic hot key id the stubs of the symbolic hot key routines know.
pub const LAST_SYMBOLIC_HOT_KEY: HotKeyId = HotKeyId(0xbd);
