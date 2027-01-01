//! Apple's transactions: several operations on windows applied as one.

mod helpers;

use sugarplum_skylight_protocol::transaction::{TransactionCommitAsync, TransactionCommitSync};

use crate::Backings;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::transaction::helpers::commit;

impl Handler for TransactionCommitAsync {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        commit(&self.list, cx);
        Ok(())
    }
}

/// The client waits for the status. Here it is 0 also if an operation was skipped.
impl Handler for TransactionCommitSync {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        commit(&self.list, cx);
        Ok(())
    }
}
