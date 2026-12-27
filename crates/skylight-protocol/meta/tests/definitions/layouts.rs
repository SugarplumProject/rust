//! The fields of every request and reply are where the definition has them, take what it says, and have the name that `names`
//! gives.

use std::collections::BTreeMap;

use sugarplum_models::MessageId;
use sugarplum_skylight_protocol::layout::{FieldLayout, ReplyLayout, RoutineLayout};
use sugarplum_skylight_protocol::request::Call;
use sugarplum_skylight_protocol::routine::{RequestSize, routine_by_id};

use crate::exceptions::What;
use crate::export::{Export, Message, Routine, Size};
use crate::names::Names;
use crate::pieces::{Kind, Piece, of_definition, of_layout};
use crate::report::Report;

#[test]
fn every_field_is_where_its_definition_has_it() {
    let export = Export::load();
    let mut types: BTreeMap<MessageId, &RoutineLayout> = Call::LAYOUTS
        .iter()
        .copied()
        .flatten()
        .map(|routine| (routine.id, routine))
        .collect();
    let mut report = Report::default();
    let mut names = Names::default();
    for (name, routine) in &export.routines {
        compare_with_table(&mut report, name, routine);
        let Some(ours) = types.remove(&routine.id) else {
            report.problem(name, format!("no type has its id, {}", routine.id));
            continue;
        };
        if !names.routine(ours.name, name) {
            report.problem(name, format!("the type is called {}", ours.name));
        }
        compare(&mut report, &mut names, &export, name, routine, ours);
    }
    for ours in types.values() {
        let text = format!("no definition has its id, {}", ours.id);
        report.problem(ours.name, text);
    }
    names.finish(&mut report);
    report.finish(|what| {
        matches!(
            what,
            What::RequestByHand | What::ReplyByHand | What::NoStatus | What::Number { .. }
        )
    });
}

/// The size that the server's stub takes, and the name it has there.
fn compare_with_table(report: &mut Report, name: &str, routine: &Routine) {
    let Some(entry) = routine_by_id(routine.id) else {
        return report.problem(name, format!("the server has no routine {}", routine.id));
    };
    if entry.name != name {
        report.problem(name, format!("the server calls it {}", entry.name));
    }
    let size = match entry.size {
        RequestSize::Fixed(size) => Some(Size::Fixed(size as usize)),
        RequestSize::Between(least, most) => Some(Size::Between(least as usize, most as usize)),
        RequestSize::AtLeast(_) | RequestSize::Unknown => None,
    };
    if size != Some(routine.request.size) {
        let theirs = routine.request.size;
        report.problem(
            name,
            format!("the stub takes {:?}, the definition {theirs:?}", entry.size),
        );
    }
}

fn compare(
    report: &mut Report,
    names: &mut Names,
    export: &Export,
    name: &str,
    routine: &Routine,
    ours: &RoutineLayout,
) {
    let request = format!("{name}.request");
    match ours.request {
        None => report.unless_excepted(&What::RequestByHand, name, "its request has no layout"),
        Some(layout) => {
            let mut message = Comparison {
                report,
                names,
                routine: name,
                message: &request,
            };
            message.compare(layout, &routine.request, export, false);
        }
    }
    let layout = match ours.reply {
        ReplyLayout::ByHand => {
            report.unless_excepted(&What::ReplyByHand, name, "its reply has no layout");
            &[]
        }
        ReplyLayout::None => &[],
        ReplyLayout::Fields(layout) => layout,
    };
    match (&routine.reply, ours.reply) {
        (None, _) if !routine.one_way => {
            report.problem(name, "its definition has no reply and is not one-way");
        }
        // The status goes only to a client that asks for one, and Apple's does not.
        (None, ReplyLayout::Fields([FieldLayout::STATUS])) => {}
        (None, ReplyLayout::None) => {
            report.unless_excepted(
                &What::NoStatus,
                name,
                "it is one-way, and its type has no status",
            );
        }
        (None, _) => report.problem(name, "it is one-way, and its type has a reply"),
        (Some(_), ReplyLayout::None) => {
            report.problem(name, "it has a reply, and its type has none");
        }
        (Some(_), ReplyLayout::ByHand) => {}
        (Some(theirs), ReplyLayout::Fields(_)) => {
            let reply = format!("{name}.reply");
            let mut message = Comparison {
                report,
                names,
                routine: name,
                message: &reply,
            };
            message.compare(layout, theirs, export, true);
        }
    }
}

/// The comparison of one message.
struct Comparison<'a> {
    report: &'a mut Report,
    names: &'a mut Names,
    routine: &'a str,
    /// What the report calls it.
    message: &'a str,
}

impl Comparison<'_> {
    fn compare(&mut self, layout: &[FieldLayout], theirs: &Message, export: &Export, reply: bool) {
        let (ours, size) = of_layout(layout);
        if size != theirs.size {
            let text = format!(
                "the type takes {size:?} bytes, the definition {:?}",
                theirs.size
            );
            self.report.problem(self.message, text);
        }
        let theirs = of_definition(theirs, export, reply);
        for piece in &ours {
            let held = theirs
                .iter()
                .find(|other| other.holds(piece.at, piece.after.len()));
            match held {
                Some(other) => self.compare_piece(piece, other),
                None => self.problem(piece, "the definition has nothing there"),
            }
        }
        for piece in &theirs {
            if !ours
                .iter()
                .any(|other| other.holds(piece.at, piece.after.len()))
            {
                self.problem(piece, "only the definition has it");
            }
        }
    }

    fn problem(&mut self, piece: &Piece, text: &str) {
        let Piece {
            at, after, kind, ..
        } = piece;
        let after = match after.len() {
            0 => String::new(),
            count => format!(" and {count} fields of variable length"),
        };
        let field = piece.field.as_deref().unwrap_or("(no name)");
        self.report.problem(
            &format!("{}.{field}", self.message),
            format!("{kind:?} at {at}{after}: {text}"),
        );
    }

    fn compare_piece(&mut self, ours: &Piece, theirs: &Piece) {
        let field = ours.field.as_ref().or(theirs.field.as_ref());
        let label = format!("{}.{}", self.message, field.map_or("", String::as_str));
        if ours.after != theirs.after {
            let text = format!(
                "the fields before it move it by {:?}, and by {:?} in the definition",
                ours.after, theirs.after
            );
            self.report.problem(&label, text);
        }
        if let (Some(name), Some(known)) = (&ours.field, &theirs.field)
            && !self.names.field(self.routine, name, known)
        {
            let text = format!("at {} the definition has `{known}`", ours.at);
            self.report.problem(&label, text);
        }
        if ours.at == theirs.at && ours.kind == theirs.kind {
            return;
        }
        let text = format!(
            "{:?} at {}, and {:?} at {} in the definition",
            ours.kind, ours.at, theirs.kind, theirs.at
        );
        match (&ours.kind, &theirs.kind) {
            (Kind::Number(ours), Kind::Number(theirs)) => {
                self.report.number(&label, ours, theirs, text);
            }
            _ => self.report.problem(&label, text),
        }
    }
}
