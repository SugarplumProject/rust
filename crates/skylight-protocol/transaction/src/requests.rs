//! The requests that apply a transaction.

use sugarplum_skylight_protocol_base::message::MigError;

use crate::_generated::doc;
use crate::_generated::requests::{TransactionCommitAsyncWire, TransactionCommitSyncWire};

#[doc = doc!(TransactionCommitAsync)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransactionCommitAsync {
    /// The packed operations, which [`OperationList::read`](super::OperationList::read) reads.
    pub list: Vec<u8>,
}

#[doc = doc!(TransactionCommitSync)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransactionCommitSync {
    /// The packed operations, as in [`TransactionCommitAsync::list`].
    pub list: Vec<u8>,
}

impl TryFrom<TransactionCommitAsyncWire> for TransactionCommitAsync {
    type Error = MigError;

    fn try_from(wire: TransactionCommitAsyncWire) -> Result<Self, MigError> {
        let list = from_places(wire.list, wire.outside_list)?;
        Ok(Self { list })
    }
}

impl TryFrom<TransactionCommitSyncWire> for TransactionCommitSync {
    type Error = MigError;

    fn try_from(wire: TransactionCommitSyncWire) -> Result<Self, MigError> {
        let list = from_places(wire.list, wire.outside_list)?;
        Ok(Self { list })
    }
}

impl From<&TransactionCommitAsync> for TransactionCommitAsyncWire {
    fn from(TransactionCommitAsync { list }: &TransactionCommitAsync) -> Self {
        let (list, outside_list) = to_places(list, TransactionCommitAsync::MAX_LIST);
        Self { list, outside_list }
    }
}

impl From<&TransactionCommitSync> for TransactionCommitSyncWire {
    fn from(TransactionCommitSync { list }: &TransactionCommitSync) -> Self {
        let (list, outside_list) = to_places(list, TransactionCommitSync::MAX_LIST);
        Self { list, outside_list }
    }
}

/// The list, which is in one of two fields: exactly one of them has bytes.
fn from_places(list: Vec<u8>, outside_list: Vec<u8>) -> Result<Vec<u8>, MigError> {
    match (list.is_empty(), outside_list.is_empty()) {
        (false, true) => Ok(list),
        (true, false) => Ok(outside_list),
        (true, true) | (false, false) => Err(MigError::CgIllegalArgument),
    }
}

/// The two fields for a list. One longer than `max`, which is too long for the message, is in memory of its own.
fn to_places(list: &[u8], max: usize) -> (Vec<u8>, Vec<u8>) {
    if list.len() > max {
        (Vec::new(), list.to_vec())
    } else {
        (list.to_vec(), Vec::new())
    }
}
