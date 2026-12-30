//! Every recorded request decodes, and encodes back to the bytes it arrived as, but for padding that the client did not
//! clear.

use skylight_idl::definitions::Way;
use skylight_idl::layout::Layouts;
use sugarplum_models::{MessageId, PortKind, ReturnCode};
use sugarplum_skylight_protocol::request::{Call, decode};

use crate::definitions::{Recorded, load, routines};
use crate::exceptions::What;
use crate::report::{Report, describe, differing};

#[test]
fn every_recorded_request_encodes_back_to_its_bytes() {
    let loaded = load();
    let mut report = Report::default();
    let mut compared = 0;
    for routine in routines(&Layouts::new(&loaded.definitions)) {
        let name = routine.name;
        if routine.vectors.is_empty() {
            report.unless_excepted(&What::NoVector, name, "it has no vector");
        }
        for vector in &routine.vectors {
            let label = format!("{name}.{}", vector.name());
            for &port in &routine.ports {
                compare(&mut report, &label, vector, port, routine.id);
            }
            compared += 1;
        }
    }
    println!("{compared} requests");
    report.finish(|what| matches!(what, What::NoVector | What::Refused | What::RequestBytes(_)));
}

fn compare(report: &mut Report, label: &str, vector: &Recorded<'_>, port: PortKind, id: MessageId) {
    let payload = match vector.forwarded_request() {
        Ok(payload) => payload,
        Err(error) => return report.problem(label, format!("the vector can't be read: {error}")),
    };
    let call = match decode(port, id, &payload) {
        Ok(call) => call,
        // Big Sur refused it with the same error.
        Err(refusal) if vector.status() == Some(ReturnCode(refusal.error().into())) => return,
        Err(refusal) => return report.problem(label, format!("it is refused: {refusal}")),
    };
    if let Some(status) = vector.status() {
        let text = format!("Big Sur refused it with {status}, and it decodes");
        report.unless_excepted(&What::Refused, label, text);
    }
    let Some(encoded) = call.encode() else {
        let Call::Unhandled(routine) = call else {
            unreachable!("only a request without a type is not encoded");
        };
        return report.problem(label, format!("no type decodes {}", routine.name));
    };
    if encoded != payload {
        let ranges = differing(&encoded, &payload);
        report.bytes(Way::Request, label, &ranges, describe(&encoded, &payload));
    }
}
