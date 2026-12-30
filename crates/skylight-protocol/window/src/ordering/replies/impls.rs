//! What the replies of the routines about the order of the windows are made of.

use sugarplum_skylight_protocol_base::replies::WordsRoutine;

use crate::BlockWindowOrdering;

impl WordsRoutine for BlockWindowOrdering {
    const REPLY_WORDS: usize = 1;
}
