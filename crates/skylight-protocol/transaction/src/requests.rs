//! The request that applies a transaction.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/requests/generated.rs"));
}
mod impls;

use generated::TransactionCommitAsyncWire;

#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/TransactionCommitAsync.txt"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransactionCommitAsync {
    /// The packed operations, which [`OperationList::read`](super::OperationList::read) reads.
    pub list: Vec<u8>,
}
