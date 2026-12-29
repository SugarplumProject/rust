//! The documentation of the requests and the replies, in the form that `docs/RUST_STYLE.md` describes.

mod examples;

use skylight_idl::definitions::Way;

use crate::context::{Context, fields_setting, without_parameters};
use crate::describe::FieldItem;
use crate::model::{Message, Routine};
use crate::names::{FieldNames, Names, is_nameless};
use crate::problem::Problem;
use crate::settings::words;
use crate::text::{Paragraph, Text, condition, known, listing, said, uncapitalized_summary};
use crate::wire::{by_recording, in_bytes, recorded_sizes};

/// What a request declares as its reply.
#[derive(Clone, Debug)]
pub(crate) struct Reply<'c> {
    /// The type, with its parameters.
    pub(crate) kind: &'c str,
    /// Where it is, unless it is one of Rust.
    pub(crate) path: Option<String>,
}

impl Reply<'_> {
    /// Whether the request itself is described with the fields of the reply, because the type is one that many routines share.
    fn is_shared(&self) -> bool {
        self.kind == "bool" || is_shared(self.kind)
    }
}

/// Whether many routines share a type of a reply, such as `ArrayReply<Self>`.
pub(crate) fn is_shared(kind: &str) -> bool {
    kind.contains("<Self")
}

/// Writes about the messages. It needs what Rust calls the fields of all of them.
#[derive(Clone, Copy)]
pub(crate) struct Docs<'g, 'c> {
    pub(crate) context: &'g Context<'c>,
    pub(crate) names: &'g Names,
}

/// Notes what Rust calls the fields of a message whose type is written by hand. The examples are in the documentation of the request
/// and have the fields of both, so this comes before any documentation.
pub(crate) fn call_by_hand(
    context: &Context<'_>,
    names: &mut Names,
    routine: &str,
    way: Way,
) -> Result<(), Problem> {
    let Some(settings) = context.settings.routine(routine) else {
        return Ok(());
    };
    for (field, settings) in fields_setting(settings, way).iter() {
        if let Some(ours) = words(settings.name.as_ref()) {
            if is_nameless(field) {
                names.call_nameless(routine, field, vec![ours.to_owned()]);
            } else {
                names.call(routine, field, ours, true)?;
            }
        }
    }
    Ok(())
}

impl<'c> Docs<'_, 'c> {
    pub(crate) fn names_of(&self, routine: &str) -> Result<FieldNames, Problem> {
        self.names.of_routine(self.context, routine)
    }

    /// The documentation of a request before its sections.
    pub(crate) fn request(
        &self,
        name: &str,
        home: &str,
        reply: &Reply<'_>,
    ) -> Result<Vec<Paragraph>, Problem> {
        let context = self.context;
        let routine = context.routine(name)?;
        let names = self.names_of(name)?;
        let mut summary = context.text(&routine.summary, home, &names)?;
        if let Some(evidence) = &routine.summary_evidence {
            summary = known(summary, evidence);
        }
        let summary = said!(
            format!("`{name}` ({}): ", routine.id),
            uncapitalized_summary(summary)
        );

        let mut bullets: Vec<Text> = Vec::new();
        let settings = context.settings.routine(name);
        if let Some(client) = settings.and_then(|settings| words(settings.client.as_ref())) {
            bullets.push(format!("- **Client:** {client}.").into());
        }
        let Some(Message {
            size,
            recorded_sizes: sizes,
            ..
        }) = &routine.request
        else {
            return Err(Problem::new(format!("{name}: it has no request")));
        };
        let ports: Vec<_> = routine.ports.iter().map(ToString::to_string).collect();
        let request = format!(
            "- **Request:** {}{}, to the {} port.",
            in_bytes(*size),
            recorded_sizes(sizes),
            listing(&ports, "or")
        );
        bullets.push(request.into());
        bullets.extend(self.reply_bullets(routine, home, &names, reply)?);
        let samples = match &routine.samples {
            None => "none, because nobody has counted them".to_owned(),
            Some(samples) if samples.is_empty() => "none".to_owned(),
            Some(samples) => by_recording(samples),
        };
        bullets.push(format!("- **Samples:** {samples}.").into());
        Ok(vec![Paragraph::one(summary), Paragraph::Lines(bullets)])
    }

    /// What the client gets: a value, or one of the errors.
    fn reply_bullets(
        &self,
        routine: &Routine<'c>,
        home: &str,
        names: &FieldNames,
        reply: &Reply<'_>,
    ) -> Result<Vec<Text>, Problem> {
        let size = routine.reply.as_ref();
        let size = size.map(|reply| format!(" ({})", in_bytes(reply.size)));
        let has_reply = size.is_some();
        let size = size.unwrap_or_default();
        let kind = without_parameters(reply.kind);
        let mut said: Text = match (reply.kind, &reply.path) {
            ("()", _) if has_reply => format!("a status{size}"),
            ("()", _) => "none".to_owned(),
            ("bool", _) => format!("a boolean{size}"),
            (_, path) => {
                let path = path.as_deref().unwrap_or(kind);
                let size = if reply.is_shared() { &*size } else { "" };
                format!("[`{kind}`]({path}){size}")
            }
        }
        .into();
        if let Some(evidence) = &routine.one_way_evidence {
            said = known(said, evidence);
        }
        let mut errors = Vec::new();
        for error in &routine.errors {
            let when = condition(self.context.text(&error.when, home, names)?);
            let mut text = known(said!(error.code.to_string(), " ", when), &error.evidence);
            if !error.refused.is_empty() {
                text += format!(" Seen: {}.", by_recording(&error.refused));
            }
            errors.push(text);
        }

        let mut bullets = Vec::new();
        let indent = if reply.is_shared() {
            let fields = match &routine.reply {
                Some(message) => self.context.described(&message.fields, home, names)?,
                None => Vec::new(),
            };
            match &fields[..] {
                [only] => bullets.push(said!("- **Reply:** ", said, ", ", &only.text)),
                several => {
                    bullets.push(said!("- **Reply:** ", said, ":"));
                    bullets.extend(several.iter().map(|field| said!("  ", field.as_item())));
                }
            }
            match &errors[..] {
                [] => {}
                [only] => bullets.push(said!("  - Or a status: ", only)),
                _ => bullets.push("  - Or a status:".into()),
            }
            "    "
        } else {
            let or = match reply.kind {
                "()" if has_reply => "",
                "()" => ". A client that asks for one gets a status",
                _ => ", or a status",
            };
            bullets.push(match &errors[..] {
                [] => said!("- **Reply:** ", said, "."),
                [only] => said!("- **Reply:** ", said, or, ": ", only),
                _ => said!("- **Reply:** ", said, or, ":"),
            });
            "  "
        };
        if errors.len() > 1 {
            let items = errors.iter().map(|error| said!(indent, "- ", error));
            bullets.extend(items);
        }
        Ok(bullets)
    }

    /// What follows the list, and the fields if there is no declaration that has them.
    pub(crate) fn request_ending(&self, name: &str, home: &str) -> Result<Vec<Paragraph>, Problem> {
        let context = self.context;
        let routine = context.routine(name)?;
        let names = self.names_of(name)?;
        let mut ending = context.ending(&routine.notes, home, &names)?;
        ending.extend(self.examples(name, home, &names)?);
        let page = context.page_of(name)?;
        ending.push(Paragraph::one(format!("In the book: [{name}]({page}).")));
        let settings = context.settings.routine(name);
        if let Some(doc) = settings.and_then(|settings| words(settings.doc.as_ref())) {
            ending.push(Paragraph::one(doc));
        }
        Ok(ending)
    }

    /// The documentation of a request whose type is written by hand, which has its fields too.
    pub(crate) fn request_by_hand(
        &self,
        name: &str,
        home: &str,
        reply: &Reply<'_>,
    ) -> Result<Vec<Paragraph>, Problem> {
        let mut docs = self.request(name, home, reply)?;
        docs.extend(on_the_wire(&self.fields_by_hand(
            name,
            home,
            Way::Request,
        )?));
        docs.extend(self.request_ending(name, home)?);
        Ok(docs)
    }

    /// The same for a reply.
    pub(crate) fn reply_by_hand(
        &self,
        name: &'c str,
        home: &str,
    ) -> Result<Vec<Paragraph>, Problem> {
        let items = self.fields_by_hand(name, home, Way::Reply)?;
        let held: Vec<_> = items.iter().map(|item| item.name.as_str()).collect();
        let mut docs = self.reply(name, &held)?;
        docs.extend(on_the_wire(&items));
        Ok(docs)
    }

    fn fields_by_hand(&self, name: &str, home: &str, way: Way) -> Result<Vec<FieldItem>, Problem> {
        let fields = self.context.routine(name)?.fields(way);
        self.context.described(fields, home, &self.names_of(name)?)
    }

    /// The documentation of a reply. `held` is the names of its fields.
    pub(crate) fn reply(&self, name: &'c str, held: &[&str]) -> Result<Vec<Paragraph>, Problem> {
        let rust = self.context.rust_name(name);
        let Some(message) = &self.context.routine(name)?.reply else {
            return Err(Problem::new(format!("{name}: it has no reply to describe")));
        };
        let fields = &message.fields;
        let ports = fields.iter().filter(|field| field.is_port()).count();
        let memory = fields.iter().filter(|field| field.is_memory()).count();
        let size = in_bytes(message.size) + &recorded_sizes(&message.recorded_sizes);
        let mut parts = Vec::new();
        match ports {
            0 => {}
            1 => parts.push("the port"),
            _ => parts.push("the ports"),
        }
        match memory {
            0 => {}
            1 => parts.push("the descriptor of its memory"),
            _ => parts.push("the descriptors of its memory"),
        }
        let layout = if parts.is_empty() {
            format!("{size}: a status of 0, then the fields.")
        } else {
            let rest = if ports + memory < fields.len() {
                ", then the other fields without a status"
            } else {
                ""
            };
            format!("{size}, complex: {}{rest}.", listing(&parts, "and"))
        };
        if held.is_empty() {
            let message =
                format!("{name}: its reply has no fields, so it needs no type of its own");
            return Err(Problem::new(message));
        }
        let held: Vec<_> = held.iter().map(|field| format!("`{field}`")).collect();
        let summary = format!(
            "The reply to [`{rust}`](crate::{rust}): {}.",
            listing(&held, "and")
        );
        Ok(vec![
            Paragraph::one(summary),
            Paragraph::one(format!("- **Layout:** {layout}")),
        ])
    }
}

/// The section with the fields of a message whose type is written by hand.
fn on_the_wire(items: &[FieldItem]) -> Vec<Paragraph> {
    if items.is_empty() {
        return Vec::new();
    }
    let items = items.iter().map(FieldItem::as_item).collect();
    vec![Paragraph::title("On the wire"), Paragraph::Lines(items)]
}
