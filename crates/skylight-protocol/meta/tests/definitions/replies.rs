//! Every recorded reply is what the reply's type encodes from the values in it.
//!
//! The replies that `reply!` lays out, and the shared ones, can be read back, so they are taken from the bytes. The others
//! only have an encoder, and `replies_by_hand` has their values.

use skylight_idl::layout::Layouts;
use sugarplum_skylight_protocol::layout::ReplyLayout;
use sugarplum_skylight_protocol::message::Message;
use sugarplum_skylight_protocol::request::{Call, CallReply};

use crate::definitions::{Recorded, Routine, load, routines, without_port_names};
use crate::exceptions::What;
use crate::replies_by_hand::ByHand;
use crate::report::{Report, describe, differing};

#[test]
fn every_recorded_reply_is_encoded_to_its_bytes() {
    let loaded = load();
    let mut report = Report::default();
    let mut by_hand = ByHand::default();
    let mut compared = 0;
    for routine in &routines(&Layouts::new(&loaded.definitions)) {
        let name = routine.name;
        for vector in &routine.vectors {
            let label = format!("{name}.{}", vector.name());
            match vector.forwarded_reply() {
                Some(Ok(theirs)) => {
                    compared += 1;
                    if let Some(ours) = encode(&mut report, &mut by_hand, &label, routine, &theirs)
                    {
                        compare(&mut report, &label, &ours, &theirs);
                    }
                }
                Some(Err(error)) => {
                    report.problem(&label, format!("the vector can't be read: {error}"));
                }
                None => without_reply(&mut report, &label, routine, vector),
            }
        }
    }
    println!("{compared} replies");
    by_hand.finish(&mut report);
    report.finish(|what| matches!(what, What::NoReply | What::ReplyBytes(_)));
}

/// What the type makes of the values in the reply `theirs`.
fn encode(
    report: &mut Report,
    by_hand: &mut ByHand,
    label: &str,
    routine: &Routine<'_>,
    theirs: &[u8],
) -> Option<Vec<u8>> {
    let layout = Call::LAYOUTS
        .iter()
        .copied()
        .flatten()
        .find(|known| known.id == routine.id)?;
    let ours = if layout.reply == ReplyLayout::ByHand {
        by_hand.reply(label)
    } else {
        match Message::parse(theirs).map(|message| CallReply::read(routine.id, &message)) {
            Ok(Some(Ok(reply))) => reply.payload(),
            Ok(Some(Err(error))) => {
                report.problem(label, format!("the reply's type can't read it: {error:?}"));
                return None;
            }
            Ok(None) => None,
            Err(error) => {
                report.problem(label, format!("the reply is no message: {error}"));
                return None;
            }
        }
    };
    if ours.is_none() {
        let text = match layout.reply {
            ReplyLayout::ByHand => "replies_by_hand.rs has no value for it",
            _ => "it has a reply, and its type has none",
        };
        report.problem(label, text);
    }
    ours.map(|ours| without_port_names(&ours))
}

fn compare(report: &mut Report, label: &str, ours: &[u8], theirs: &[u8]) {
    if ours != theirs {
        report.bytes(label, &differing(ours, theirs), describe(ours, theirs));
    }
}

/// A refused request has only a status for a reply, which the test of the requests compares.
fn without_reply(report: &mut Report, label: &str, routine: &Routine<'_>, vector: &Recorded<'_>) {
    if vector.has_no_reply() {
        report.unless_excepted(&What::NoReply, label, "the recording has no reply");
    } else if vector.status().is_none() && routine.reply.is_some() {
        report.problem(label, "the vector has no reply, and does not say why");
    }
}
