//! What the replies of the routines about the look of a window are made of.

use sugarplum_skylight_protocol_base::replies::WordsRoutine;

use crate::GetWindowDepth;

impl WordsRoutine for GetWindowDepth {
    const REPLY_WORDS: usize = 1;
}
