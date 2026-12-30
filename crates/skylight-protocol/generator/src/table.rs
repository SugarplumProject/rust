//! The table of the server's routines.

use std::collections::BTreeSet;

use skylight_idl::definitions::{Row, Table};

use crate::problem::Problem;
use crate::roots::Part;

/// The table in Rust, sorted by the message's id.
pub(crate) fn routine_table(table: &Table) -> Result<Part, Problem> {
    /// Who sends the messages of a subsystem.
    enum Subsystem {
        /// A client does, so the server has the routine.
        Served(&'static str),
        /// WindowServer does, and the routine is a callback in the client.
        Callback,
    }

    fn subsystem(name: &str) -> Option<Subsystem> {
        Some(match name {
            "CGXCGXRendezvous_subsystem" => Subsystem::Served("Rendezvous"),
            "CGXCGXServices_subsystem" => Subsystem::Served("Services"),
            "CGXCGXWindowServer_subsystem" => Subsystem::Served("WindowServer"),
            "WSXServicesRelocated_subsystem" => Subsystem::Served("ServicesRelocated"),
            "WSXServerRelocated_subsystem" => Subsystem::Served("ServerRelocated"),
            "CGYCGYEventTap_subsystem" | "CGYCGYSpinControl_subsystem" => Subsystem::Callback,
            _ => return None,
        })
    }

    /// The bytes that a stub accepts, which it need not say.
    fn size(row: &Row) -> String {
        match (row.least, row.most) {
            (None, _) => "Unknown".to_owned(),
            (Some(size), _) if row.is_fixed => format!("Fixed({size})"),
            (Some(least), None) => format!("AtLeast({least})"),
            (Some(least), Some(most)) => format!("Between({least}, {most})"),
        }
    }

    let mut served = Vec::new();
    for (name, row) in &table.rows {
        match subsystem(&row.subsystem) {
            Some(Subsystem::Served(subsystem)) => served.push((row.id, subsystem, name, row)),
            Some(Subsystem::Callback) => {}
            None => {
                let message = format!(
                    "the table has the subsystem {}, and nothing here knows who sends its messages",
                    row.subsystem
                );
                return Err(Problem::new(message));
            }
        }
    }
    served.sort_by_key(|(id, ..)| *id);
    let ids: BTreeSet<_> = served.iter().map(|(id, ..)| id).collect();
    if ids.len() != served.len() {
        return Err(Problem::new("the table has two requests with one id"));
    }
    let lines = served.iter().map(|(id, subsystem, name, row)| {
        format!(
            "    Routine {{ subsystem: Subsystem::{subsystem}, id: MessageId({id}), name: \"{name}\", \
             size: RequestSize::{}, complex: {:?} }},\n",
            size(row),
            row.is_complex
        )
    });
    let start = format!(
        "/// Every routine, sorted by message id.\n#[rustfmt::skip]\npub static ROUTINES: [Routine; {}] = [\n",
        served.len()
    );
    let of_routine = ["RequestSize", "Routine", "Subsystem"];
    let mut imports: BTreeSet<_> = of_routine
        .map(|name| format!("crate::routine::{name}"))
        .into();
    imports.insert("sugarplum_models::MessageId".to_owned());
    Ok(Part {
        text: format!("{start}{}];", lines.collect::<String>()).into(),
        imports,
        declares: None,
    })
}

#[cfg(test)]
mod tests {
    use skylight_idl::source::Source;

    use super::*;

    const HEAD: &str = "subsystem\tmsgh_id\troutine\tmin_request_size\tmax_request_size\trequest_size_kind\trequest_complex\tmax_reply_size\n";
    const ROWS: &str = "\
CGXCGXWindowServer_subsystem\t29800\tNewConnectionPort\t68\t1092\trange\tyes\t0
CGXCGXRendezvous_subsystem\t29010\tGetSessionPort\t24\t24\tfixed\tno\t0
CGYCGYEventTap_subsystem\t1\tPostEventTapData\t48\t48\tfixed\tno\t0
CGXCGXServices_subsystem\t29244\tSessionQueueBarrier\t\t\t\t\t0
WSXServerRelocated_subsystem\t29900\tGetMost\t48\t\trange\tyes\t0
";

    fn written(more: &str) -> Result<String, Problem> {
        let source = Source::new("made-up.tsv", format!("{HEAD}{ROWS}{more}"));
        let table = Table::parse("made-up", &source).expect("a table");
        Ok(routine_table(&table)?.text.as_str().to_owned())
    }

    #[test]
    fn the_table_has_what_clients_send() {
        let text = written("").expect("a table in Rust");
        let lines: Vec<_> = text
            .lines()
            .filter(|line| line.contains(" name: "))
            .collect();
        assert_eq!(
            lines,
            [
                "    Routine { subsystem: Subsystem::Rendezvous, id: MessageId(29010), name: \"GetSessionPort\", size: RequestSize::Fixed(24), complex: Some(false) },",
                "    Routine { subsystem: Subsystem::Services, id: MessageId(29244), name: \"SessionQueueBarrier\", size: RequestSize::Unknown, complex: None },",
                "    Routine { subsystem: Subsystem::WindowServer, id: MessageId(29800), name: \"NewConnectionPort\", size: RequestSize::Between(68, 1092), complex: Some(true) },",
                "    Routine { subsystem: Subsystem::ServerRelocated, id: MessageId(29900), name: \"GetMost\", size: RequestSize::AtLeast(48), complex: Some(true) },",
            ]
        );
        assert!(text.contains("[Routine; 4]"), "{text}");
    }

    #[test]
    fn a_table_that_nobody_understands_is_refused() {
        for (row, wanted) in [
            (
                "Other_subsystem\t1\tOther\t24\t24\tfixed\tno\t0\n",
                "Other_subsystem",
            ),
            (
                "CGXCGXServices_subsystem\t29010\tTwice\t24\t24\tfixed\tno\t0\n",
                "one id",
            ),
        ] {
            let problem = written(row).expect_err("a problem").to_string();
            assert!(problem.contains(wanted), "{problem}");
        }
    }
}
