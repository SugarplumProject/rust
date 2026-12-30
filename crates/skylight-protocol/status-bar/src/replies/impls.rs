//! The unit of the metrics' count.

use sugarplum_skylight_protocol_base::formats::plist::PropertyList;
use sugarplum_skylight_protocol_base::replies::ArrayRoutine;

use crate::requests::CopySystemStatusBarMetrics;

// The count is the byte length: 226 in 11 of 11 replies.
impl ArrayRoutine for CopySystemStatusBarMetrics {
    type Array = PropertyList;
    const BYTES_PER_COUNT: usize = 1;
}
