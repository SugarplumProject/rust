//! The enums that decode the requests: one for the crates of each setting, and `Call` for all others and for these.

use std::collections::BTreeSet;

use indexmap::IndexMap;

use crate::context::{Context, crate_name};
use crate::links::crate_of_subject;
use crate::problem::Problem;
use crate::roots::{Part, Roots};
use crate::settings::words;

const CALLS: &str = "sugarplum_skylight_protocol_base::calls";

/// The enum of one group as a variant of `Call`.
struct Group {
    lines: [String; 2],
    imports: [String; 2],
}

pub(crate) fn parts(context: &Context<'_>, roots: &mut Roots) -> Result<(), Problem> {
    let mut of_crate: IndexMap<&str, Vec<&str>> = IndexMap::new();
    for (subject, names) in context.settings.subjects.iter() {
        let requests = of_crate.entry(crate_of_subject(subject)).or_default();
        requests.extend(names.iter());
    }
    let mut groups = Vec::new();
    for (name, settings) in context.settings.calls.iter() {
        let crates = settings.crates.as_ref();
        let crates = crates.map(|crates| crates.get().as_slice());
        let group = words(settings.group.as_ref());
        let about = words(settings.about.as_ref());
        let (Some(crates @ [first, ..]), Some(group), Some(about), Some(prefix)) =
            (crates, group, about, name.strip_suffix("Call"))
        else {
            let message = format!(
                "calls.{name}: it needs `crates`, `group` and `about`, and a name that ends in `Call`"
            );
            return Err(Problem::new(message));
        };
        let replies = format!("{prefix}Reply");
        let mut own = Vec::new();
        let mut imports = BTreeSet::from([CALLS.to_owned()]);
        for each in crates {
            let requests = of_crate.shift_remove(each.as_str()).ok_or_else(|| {
                let message =
                    format!("calls.{name}: no subject is in {each}, or another enum has it");
                Problem::new(message)
            })?;
            let path = if each == first {
                "crate".to_owned()
            } else {
                crate_name(each)
            };
            imports.extend(requests.iter().map(|request| format!("{path}::{request}")));
            own.extend(requests);
        }
        let list = call_list(name, &replies, &format!("A decoded {about}."), &own, &[]);
        roots.add(first, "", part(list, imports));

        let module = first.replace('-', "_");
        groups.push(Group {
            lines: [
                format!("/// A {about}, see [`{module}`](crate::{module})."),
                format!("{group}({name} -> {replies}),"),
            ],
            imports: [
                format!("crate::{module}::{name}"),
                format!("crate::{module}::{replies}"),
            ],
        });
    }

    let mut imports = BTreeSet::from([CALLS.to_owned(), "crate::routine::Routine".to_owned()]);
    for (name, requests) in &of_crate {
        let module = name.replace('-', "_");
        let paths = requests
            .iter()
            .map(|request| format!("crate::{module}::{request}"));
        imports.extend(paths);
    }
    let mut blocks = vec!["groups {".to_owned()];
    for group in groups {
        blocks.extend(group.lines.map(|line| format!("    {line}")));
        imports.extend(group.imports);
    }
    blocks.extend(
        [
            "}",
            "otherwise {",
            "    /// A routine the server has, valid in size and shape, that is not decoded yet.",
            "    Unhandled(&'static Routine),",
            "}",
        ]
        .map(str::to_owned),
    );
    let own: Vec<_> = of_crate.into_values().flatten().collect();
    let about = "A request that passed the generic checks.";
    let list = call_list("Call", "CallReply", about, &own, &blocks);
    roots.add("meta", "request", part(list, imports));
    Ok(())
}

fn part(list: String, imports: BTreeSet<String>) -> Part {
    Part {
        text: list.into(),
        imports,
        declares: None,
    }
}

/// The `calls!` of one enum. rustfmt leaves it alone, so it is indented here.
fn call_list(
    name: &str,
    replies: &str,
    summary: &str,
    requests: &[&str],
    more: &[String],
) -> String {
    let mut text = format!("calls! {{\n    /// {summary}\n    {name} -> {replies} {{\n");
    for request in requests {
        text += &format!("        {request},\n");
    }
    text += "    }\n";
    for line in more {
        text += &format!("    {line}\n");
    }
    text + "}"
}
