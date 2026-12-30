//! Every recorded reply is what the reply's type encodes from the values in it.
//!
//! The values are read from the recorded bytes, by the type too.

use skylight_idl::definitions::Way;
use skylight_idl::layout::Layouts;
use sugarplum_skylight_protocol::message::Message;
use sugarplum_skylight_protocol::request::CallReply;

use crate::definitions::{Recorded, Routine, load, routines, without_port_names};
use crate::exceptions::What;
use crate::report::{Report, describe, differing};

#[test]
fn every_recorded_reply_is_encoded_to_its_bytes() {
    let loaded = load();
    let mut report = Report::default();
    let mut compared = 0;
    for routine in &routines(&Layouts::new(&loaded.definitions)) {
        let name = routine.name;
        for vector in &routine.vectors {
            let label = format!("{name}.{}", vector.name());
            match vector.forwarded_reply() {
                Some(Ok(theirs)) => {
                    compared += 1;
                    if let Some(ours) = encode(&mut report, &label, routine, &theirs) {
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
    report.finish(|what| matches!(what, What::NoReply | What::ReplyBytes(_)));
}

/// What the type makes of the values in the reply `theirs`.
fn encode(
    report: &mut Report,
    label: &str,
    routine: &Routine<'_>,
    theirs: &[u8],
) -> Option<Vec<u8>> {
    let message = Message::parse(theirs);
    let read = message.map(|message| CallReply::read(routine.id, &message));
    let problem = match read {
        Ok(Some(Ok(reply))) => match reply.payload() {
            Some(ours) => return Some(without_port_names(&ours)),
            None => "it has a reply, and its type sends none".to_owned(),
        },
        Ok(Some(Err(error))) => format!("the reply's type can't read it: {error:?}"),
        Ok(None) => "it has a reply, and its type has none".to_owned(),
        Err(error) => format!("the reply is no message: {error}"),
    };
    report.problem(label, problem);
    None
}

fn compare(report: &mut Report, label: &str, ours: &[u8], theirs: &[u8]) {
    if ours != theirs {
        report.bytes(
            Way::Reply,
            label,
            &differing(ours, theirs),
            describe(ours, theirs),
        );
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
