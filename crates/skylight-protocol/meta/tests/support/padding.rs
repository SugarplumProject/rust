//! The padding of requests that clients do not clear.

use sugarplum_models::MessageId;
use sugarplum_skylight_protocol::routine::RequestMessage;
use sugarplum_skylight_protocol::transaction::{TransactionCommitAsync, TransactionCommitSync};

/// The request with zeros after the list of a transaction, where the client does not clear its padding and we do.
pub fn with_clear_padding(id: MessageId, mut request: Vec<u8>) -> Vec<u8> {
    if [TransactionCommitAsync::ID, TransactionCommitSync::ID].contains(&id) {
        // The list follows its size.
        let (sizes, list) = request.split_at_mut(56);
        let size = u32::from_le_bytes(sizes[52..].try_into().unwrap()) as usize;
        list[size..size.next_multiple_of(4)].fill(0);
    }
    request
}
