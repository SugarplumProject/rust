//! The request that applies a transaction.

mod impls;

use crate::_generated::doc;
use crate::_generated::requests::TransactionCommitAsyncWire;

#[doc = doc!(TransactionCommitAsync)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransactionCommitAsync {
    /// The packed operations, which [`OperationList::read`](super::OperationList::read) reads.
    pub list: Vec<u8>,
}
