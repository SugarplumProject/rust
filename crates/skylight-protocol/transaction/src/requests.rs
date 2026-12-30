//! The request that applies a transaction.

use sugarplum_skylight_protocol_base::message::MigError;

use crate::_generated::doc;
use crate::_generated::requests::TransactionCommitAsyncWire;

#[doc = doc!(TransactionCommitAsync)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransactionCommitAsync {
    /// The packed operations, which [`OperationList::read`](super::OperationList::read) reads.
    pub list: Vec<u8>,
}

/// The list is in one of two fields, and exactly one of them has bytes.
impl TryFrom<TransactionCommitAsyncWire> for TransactionCommitAsync {
    type Error = MigError;

    fn try_from(wire: TransactionCommitAsyncWire) -> Result<Self, MigError> {
        let TransactionCommitAsyncWire { list, outside_list } = wire;
        match (list.is_empty(), outside_list.is_empty()) {
            (false, true) => Ok(Self { list }),
            (true, false) => Ok(Self { list: outside_list }),
            (true, true) | (false, false) => Err(MigError::CgIllegalArgument),
        }
    }
}

/// A list that is too long for the message is in memory of its own.
impl From<&TransactionCommitAsync> for TransactionCommitAsyncWire {
    fn from(TransactionCommitAsync { list }: &TransactionCommitAsync) -> Self {
        let (list, outside_list) = if list.len() > TransactionCommitAsync::MAX_LIST {
            (Vec::new(), list.clone())
        } else {
            (list.clone(), Vec::new())
        };
        Self { list, outside_list }
    }
}
