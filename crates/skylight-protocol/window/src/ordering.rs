//! The order of the windows: levels, ordering in and out, and the groups that are ordered together.

mod requests;

pub use crate::_generated::ordering::replies::*;
pub use requests::*;

#[cfg(test)]
mod tests {
    use sugarplum_models::{GroupOrdering, WindowId};
    use sugarplum_skylight_protocol_base::message::Message;
    use sugarplum_skylight_protocol_base::routine::{ReplyMessage, RequestMessage};

    use super::*;
    use crate::tests::recorded_request;

    #[test]
    fn an_ordering_group_is_changed_and_listed_as_recorded() {
        let attach = AddWindowToWindowOrderingGroup {
            window: WindowId(0x4b),
            place: GroupOrdering::Above,
            parent: WindowId(0x49),
        };
        let bytes = recorded_request(AddWindowToWindowOrderingGroup::ID, &[0, 1, 0x4b, 1, 0x49]);
        assert_eq!(attach.encode(), bytes);
        let decoded = AddWindowToWindowOrderingGroup::decode(&Message::parse(&bytes).unwrap());
        assert_eq!(decoded, Ok(attach));
        let window = WindowId(0x47);
        for (id, bytes) in [
            (
                GetWindowOrderingGroup::ID,
                GetWindowOrderingGroup { window }.encode(),
            ),
            (
                RemoveWindowFromWindowOrderingGroup::ID,
                RemoveWindowFromWindowOrderingGroup { window }.encode(),
            ),
        ] {
            assert_eq!(bytes, recorded_request(id, &[0, 1, 0x47]));
        }

        // Two of the recorded groups, and the empty one of a window in none.
        for group in [&[0x48, 0x47, 0x3f][..], &[0x4b, 0x49, 0x3f], &[]] {
            let windows = group.iter().copied().map(WindowId).collect();
            let reply = GetWindowOrderingGroupReply { windows }.encode();
            let message = Message::parse(&reply).unwrap();
            let ids: Vec<u8> = group.iter().flat_map(|id| u32::to_le_bytes(*id)).collect();
            assert_eq!(
                (message.header.size, message.region(0)),
                (56, Some(&ids[..]))
            );
            let count = &message.body[message.body.len() - 4..];
            assert_eq!(count, (ids.len() as u32).to_le_bytes());
        }
    }
}
