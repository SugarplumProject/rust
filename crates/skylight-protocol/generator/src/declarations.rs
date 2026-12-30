//! The `request!` and `reply!` declarations of the messages, and the texts for those that are written by hand.

use std::collections::{BTreeMap, BTreeSet};

use indexmap::IndexMap;
use skylight_idl::definitions::Way;
use skylight_idl::layout::ItemType;
use skylight_idl::words::{NumberType, Right};

use crate::context::Context;
use crate::fields::{Declared, Port, RustField, declared};
use crate::links::crate_of_subject;
use crate::messages::{Docs, Reply};
use crate::model::{Field, Meaning, Message, Wire};
use crate::names::{FieldNames, Names};
use crate::problem::Problem;
use crate::settings::words;
use crate::text::{Paragraph, Text, as_comment, as_file, said};
use crate::{CRATES, Files, HEADER, TEXTS, add_file};

pub(crate) const BASE: &str = "sugarplum_skylight_protocol_base";

/// The messages that are declared, by their routine.
type Messages<'c> = BTreeMap<&'c str, MessagesOf<'c>>;

/// The declared messages of one routine.
#[derive(Default)]
struct MessagesOf<'c> {
    request: Option<Declared<'c>>,
    reply: Option<Declared<'c>>,
}

/// A declaration, and the paths that it needs.
struct Declaration {
    text: Text,
    imports: BTreeSet<String>,
}

/// The type of a reply.
enum ReplyType<'c> {
    /// One of the routine's own, which is generated.
    Generated(String),
    /// One that needs no declaration, because Rust has it or the settings name it.
    Named(&'c str),
}

impl ReplyType<'_> {
    fn as_str(&self) -> &str {
        match self {
            Self::Named(name) => name,
            Self::Generated(name) => name,
        }
    }
}

/// The `use` lines for these paths, one for each module.
pub(crate) fn grouped(paths: &BTreeSet<String>) -> String {
    let mut modules: IndexMap<&str, Vec<&str>> = IndexMap::new();
    for path in paths {
        let (module, name) = path.rsplit_once("::").unwrap_or(("", path));
        modules.entry(module).or_default().push(name);
    }
    let lines = modules
        .iter()
        .map(|(module, names)| format!("use {module}::{{{}}};", names.join(", ")));
    lines.collect::<Vec<_>>().join("\n")
}

/// Whether a request is converted to a type of our own, which its setting gives the reason for.
fn is_converted(context: &Context<'_>, name: &str) -> bool {
    let settings = context.settings.routine(name);
    let reason = settings.and_then(|settings| words(settings.converted.as_ref()));
    reason.is_some()
}

/// What a request declares as its reply.
fn reply_type<'c>(context: &Context<'c>, name: &'c str) -> Result<ReplyType<'c>, Problem> {
    let is_yes_or_no = |field: &Field<'_>| {
        field.ty == Some(ItemType::Bool(NumberType::U8))
            && field.times.is_none()
            && !matches!(field.meaning, Meaning::Unknown(_))
    };
    let settings = context.settings.routine(name);
    let own = settings.and_then(|settings| words(settings.reply.as_ref()));
    let routine = context.routine(name)?;
    let problem = |message: &str| Err(Problem::new(format!("routines.{name}.reply: {message}")));
    match (own, routine.fields(Way::Reply)) {
        (Some(_), _) if routine.reply.is_some() => {
            problem("only a routine without a reply can have it")
        }
        (Some("()"), _) => problem("that is what it would be anyway"),
        (Some(own), _) => Ok(ReplyType::Named(own)),
        (None, []) => Ok(ReplyType::Named("()")),
        (None, [only]) if is_yes_or_no(only) => Ok(ReplyType::Named("bool")),
        (None, _) => {
            let name = format!("{}Reply", context.rust_name(name));
            Ok(ReplyType::Generated(name))
        }
    }
}

/// Generates the files of all routines, and says what Rust calls their fields.
pub(crate) fn files(context: &Context<'_>, files: &mut Files) -> Result<Names, Problem> {
    let mut names = Names::default();
    let mut messages = Messages::new();
    for (&name, &subject) in &context.subjects {
        if let Some(subject) = context.settings.subjects.get(subject) {
            subject.use_name(name);
        }
        let of_routine = messages.entry(name).or_default();
        of_routine.request = Some(declared(context, &mut names, name, Way::Request)?);
        if let ReplyType::Generated(_) = reply_type(context, name)? {
            of_routine.reply = Some(declared(context, &mut names, name, Way::Reply)?);
        }
    }
    let writer = Writer {
        docs: Docs {
            context,
            names: &names,
        },
        messages: &messages,
    };
    for (subject, routines) in context.settings.subjects.iter() {
        writer.subject(subject, &routines.iter().collect::<Vec<_>>(), files)?;
    }
    Ok(names)
}

struct Writer<'g, 'c> {
    docs: Docs<'g, 'c>,
    messages: &'g Messages<'c>,
}

impl<'c> Writer<'_, 'c> {
    /// The files of one subject.
    fn subject(&self, subject: &str, names: &[&'c str], files: &mut Files) -> Result<(), Problem> {
        let context = self.docs.context;
        let home = crate_of_subject(subject);
        let folder = match subject.split_once('/') {
            Some((_, module)) => format!("{CRATES}/{home}/src/{module}"),
            None => format!("{CRATES}/{home}/src"),
        };
        for (way, module) in [(Way::Request, "requests"), (Way::Reply, "replies")] {
            let mut blocks = Vec::new();
            let mut limits = Vec::new();
            let mut imports = BTreeSet::new();
            for name in names {
                limits.extend(self.limits(name, way)?);
                let Some(messages) = self.messages.get(name) else {
                    continue;
                };
                let declaration = match way {
                    Way::Request => messages
                        .request
                        .as_ref()
                        .map(|request| self.request(name, home, request)),
                    Way::Reply => messages
                        .reply
                        .as_ref()
                        .map(|reply| self.reply(name, home, reply)),
                };
                if let Some(Declaration {
                    text,
                    imports: needed,
                }) = declaration.transpose()?
                {
                    blocks.push(text);
                    imports.insert(format!("{BASE}::{way}"));
                    imports.extend(needed);
                }
            }
            blocks.extend(limits);
            if !blocks.is_empty() {
                let uses = grouped(&imports);
                let uses = if uses.is_empty() {
                    uses
                } else {
                    format!("{uses}\n\n")
                };
                let start = format!("{HEADER}\n\n{uses}");
                let text = said!(start, Text::joined(blocks, "\n\n"), "\n");
                add_file(files, format!("{folder}/{module}/generated.rs"), text)?;
            }
        }
        for name in names {
            if is_converted(context, name) {
                let reply = reply_type(context, name)?;
                let reply = self.declared_reply(&reply, home)?;
                let docs = self.docs.converted_request(name, home, &reply)?;
                let path = format!("{folder}/{TEXTS}/{}.txt", context.rust_name(name));
                add_file(files, path, as_file(&docs))?;
            }
        }
        Ok(())
    }

    /// The limits of a message that our code makes, which is a reply or a request of a type of our own.
    fn limits(&self, name: &'c str, way: Way) -> Result<Option<Text>, Problem> {
        let context = self.docs.context;
        if way == Way::Request && !is_converted(context, name) {
            return Ok(None);
        }
        let message = context.routine(name)?.fields(way);
        let names = self.docs.names_of(name)?;
        let limits = message.iter().filter_map(|field| {
            let most = field.most(message)?;
            let ours = names.of(&field.name);
            let of = match field.wire {
                Wire::Text => format!("bytes that `{ours}` has, with its NUL"),
                Wire::Bytes => format!("bytes that `{ours}` has"),
                _ if field.is_list => format!("items that `{ours}` has on the wire"),
                _ => return None,
            };
            let constant = format!("MAX_{}", ours.to_uppercase());
            Some(format!(
                "    /// The most {of}.\n    pub const {constant}: usize = {most};"
            ))
        });
        let limits: Vec<_> = limits.collect();
        if limits.is_empty() {
            return Ok(None);
        }
        let reply;
        let kind = match way {
            Way::Request => context.rust_name(name),
            Way::Reply => {
                reply = reply_type(context, name)?;
                reply.as_str()
            }
        };
        let limits = limits.join("\n");
        Ok(Some(format!("impl crate::{kind} {{\n{limits}\n}}").into()))
    }

    /// The type of a reply with its path, which `use` has for one that the settings name.
    fn declared_reply<'r>(
        &self,
        reply: &'r ReplyType<'_>,
        home: &str,
    ) -> Result<Reply<'r>, Problem> {
        let kind = reply.as_str();
        let path = match reply {
            ReplyType::Named("()" | "bool") => None,
            ReplyType::Named(kind) => Some(self.docs.context.path(kind, home)?),
            ReplyType::Generated(kind) => Some(format!("crate::{kind}")),
        };
        Ok(Reply { kind, path })
    }

    fn request(
        &self,
        name: &'c str,
        home: &str,
        declared: &Declared<'c>,
    ) -> Result<Declaration, Problem> {
        let context = self.docs.context;
        let routine = context.routine(name)?;
        let Declared { ports, body } = declared;
        if !ports.is_empty() && body.is_empty() {
            let message = format!("{name}: `request!` can't declare ports without a body");
            return Err(Problem::new(message));
        }
        if is_converted(context, name) && (!ports.is_empty() || body.is_empty()) {
            let message =
                format!("{name}: `request!` converts only a message with a body and no ports");
            return Err(Problem::new(message));
        }
        let reply = reply_type(context, name)?;
        let reply = self.declared_reply(&reply, home)?;
        let names = self.docs.names_of(name)?;
        let fields = Fields {
            context,
            message: routine.fields(Way::Request),
            home,
            names: &names,
        };

        let rust = context.rust_name(name);
        let is_converted = is_converted(context, name);
        let docs = if is_converted {
            // The type that it is converted to has the rest.
            let summary =
                format!("What [`{rust}`](crate::{rust}) is made from: the fields of its message.");
            vec![Paragraph::one(summary)]
        } else {
            let mut docs = self.docs.request(name, home, &reply)?;
            docs.extend(self.docs.request_ending(name, home)?);
            docs
        };
        let mut lines = vec!["request! {".into(), as_comment(&docs, 4)];
        if !body.is_empty() {
            lines.extend(derives(context, &["Copy", "Eq"], body));
        }
        let brace = if ports.is_empty() && !body.is_empty() {
            " {"
        } else {
            ""
        };
        let wire = if is_converted {
            format!(" through {rust}Wire")
        } else {
            String::new()
        };
        let declaration = format!("    {rust}{wire} = {} -> {}{brace}", routine.id, reply.kind);
        lines.push(declaration.into());
        if !ports.is_empty() {
            lines.extend(fields.ports(ports)?);
            lines.push("    body {".into());
        }
        if !body.is_empty() {
            lines.extend(fields.body(body)?);
            lines.push("    }".into());
        }
        lines.push("}".into());
        let mut imports = fields.imports(body)?;
        imports.extend(reply.path);
        if is_converted {
            imports.insert(format!("crate::{rust}"));
        }
        Ok(Declaration {
            text: Text::joined(lines, "\n"),
            imports,
        })
    }

    fn reply(
        &self,
        name: &'c str,
        home: &str,
        declared: &Declared<'c>,
    ) -> Result<Declaration, Problem> {
        let context = self.docs.context;
        let rust = context.rust_name(name);
        let reply = context.routine(name)?.reply.as_ref();
        let Message { size, fields, .. } =
            reply.ok_or_else(|| Problem::new(format!("{name}: nobody sends a reply")))?;
        let has_descriptors = fields
            .iter()
            .any(|field| field.is_port() || field.is_memory());
        let Declared { ports, body } = declared;
        let names = self.docs.names_of(name)?;
        let fields = Fields {
            context,
            message: fields,
            home,
            names: &names,
        };

        let held = ports.iter().map(|port| port.name);
        let held = held.chain(body.iter().map(|field| field.name.as_str()));
        let docs = self.docs.reply(name, &held.collect::<Vec<_>>())?;
        let mut lines = vec!["reply! {".into(), as_comment(&docs, 4)];
        lines.extend(derives(context, &["Copy", "Eq"], body));
        let size = if size.least == size.most {
            size.least.to_string()
        } else {
            format!("{} to {}", size.least, size.most)
        };
        lines.push(format!("    {rust}Reply for {rust}, {size} bytes").into());
        if !ports.is_empty() {
            lines.extend(fields.ports(ports)?);
        }
        if !body.is_empty() {
            let start = if has_descriptors {
                "    body {"
            } else {
                "    status body {"
            };
            lines.push(start.into());
            lines.extend(fields.body(body)?);
            lines.push("    }".into());
        }
        lines.push("}".into());
        let mut imports = fields.imports(body)?;
        imports.insert(format!("crate::{rust}"));
        Ok(Declaration {
            text: Text::joined(lines, "\n"),
            imports,
        })
    }
}

/// The attribute for those of the traits that only the types of some fields have.
pub(crate) fn derives(
    context: &Context<'_>,
    traits: &[&str],
    body: &[RustField<'_>],
) -> Option<Text> {
    let kinds = || body.iter().map(|field| &*field.kind);
    let traits: Vec<_> = traits
        .iter()
        .copied()
        .filter(|name| context.can_derive(name, kinds()))
        .collect();
    (!traits.is_empty()).then(|| format!("    #[derive({})]", traits.join(", ")).into())
}

/// The type in Rust for the right that comes with a port.
const fn right_type(right: Right) -> &'static str {
    match right {
        Right::MoveSend => "MoveSend",
        Right::CopySend => "CopySend",
        Right::MakeSend => "MakeSend",
    }
}

/// What is needed to write the fields between two braces.
pub(crate) struct Fields<'g, 'c> {
    pub(crate) context: &'g Context<'c>,
    /// The fields of the definition.
    pub(crate) message: &'g [Field<'c>],
    pub(crate) home: &'g str,
    pub(crate) names: &'g FieldNames,
}

impl<'c> Fields<'_, 'c> {
    pub(crate) fn body(&self, body: &[RustField<'c>]) -> Result<Vec<Text>, Problem> {
        let mut lines = Vec::new();
        for RustField {
            name,
            kind,
            codec,
            docs,
        } in body
        {
            let docs = docs.paragraphs(self.context, self.message, self.home, self.names)?;
            lines.push(as_comment(&docs, 8));
            let codec = codec
                .as_ref()
                .map_or_else(String::new, |codec| format!(" as {codec}"));
            lines.push(format!("        {name}: {kind}{codec},").into());
        }
        Ok(lines)
    }

    /// The section with the ports, and its braces.
    fn ports(&self, ports: &[Port<'c>]) -> Result<Vec<Text>, Problem> {
        let mut lines = vec!["    ports {".into()];
        for port in ports {
            let docs = &port.docs;
            let docs = docs.paragraphs(self.context, self.message, self.home, self.names)?;
            lines.push(as_comment(&docs, 8));
            let right = right_type(port.right);
            lines.push(format!("        {}: {right},", port.name).into());
        }
        lines.push("    }".into());
        Ok(lines)
    }

    /// The paths of the types and the codecs.
    pub(crate) fn imports(&self, body: &[RustField<'c>]) -> Result<BTreeSet<String>, Problem> {
        let kinds = body.iter().map(|field| &*field.kind);
        let codecs = body.iter().filter_map(|field| field.codec.as_deref());
        self.context.paths(self.home, kinds.chain(codecs))
    }
}
