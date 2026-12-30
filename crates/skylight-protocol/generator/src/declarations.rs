//! The `request!` and `reply!` declarations of the messages, and the texts for those that are written by hand.

use std::collections::{BTreeMap, BTreeSet};

use indexmap::IndexMap;
use skylight_idl::definitions::Way;
use skylight_idl::layout::ItemType;
use skylight_idl::words::{NumberType, Right};

use crate::context::{Context, without_parameters};
use crate::fields::{Declared, Port, RustField, declared};
use crate::links::crate_of_subject;
use crate::messages::{Docs, Reply, call_by_hand, is_shared};
use crate::model::{Field, Message, Wire};
use crate::names::{FieldNames, Names};
use crate::problem::Problem;
use crate::settings::words;
use crate::text::{Paragraph, Text, as_comment, as_file, said, uncapitalized};
use crate::{CRATES, Files, HEADER, TEXTS, add_file};

const BASE: &str = "sugarplum_skylight_protocol_base";
const HANDLE: &str = "sugarplum_models::PortHandle";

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

/// The type of a reply, and who writes it.
enum ReplyType<'c> {
    /// It is generated.
    Generated(String),
    /// The settings name it, or it is one of those that need no setting.
    Named(&'c str),
    /// It is written by hand and named after the routine.
    ByHand(String),
}

impl ReplyType<'_> {
    fn as_str(&self) -> &str {
        match self {
            Self::Named(name) => name,
            Self::Generated(name) | Self::ByHand(name) => name,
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

/// Whether a message is written by hand, which its setting gives the reason for.
fn is_by_hand(context: &Context<'_>, name: &str, way: Way) -> bool {
    let Some(settings) = context.settings.routine(name) else {
        return false;
    };
    let reason = match way {
        Way::Request => &settings.by_hand,
        Way::Reply => &settings.reply_by_hand,
    };
    words(reason.as_ref()).is_some()
}

/// What a request declares as its reply.
fn reply_type<'c>(context: &Context<'c>, name: &'c str) -> Result<ReplyType<'c>, Problem> {
    /// The type of a reply without a setting.
    fn usual_reply<'c>(context: &Context<'c>, name: &'c str) -> Result<ReplyType<'c>, Problem> {
        let is_yes_or_no = |field: &Field<'_>| {
            field.ty == Some(ItemType::Bool(NumberType::U8))
                && field.times.is_none()
                && !matches!(field.meaning, crate::model::Meaning::Unknown(_))
        };
        Ok(match context.routine(name)?.fields(Way::Reply) {
            [] => ReplyType::Named("()"),
            [only] if is_yes_or_no(only) => ReplyType::Named("bool"),
            // One whose items are counted in bytes has a type of its own.
            [memory, count]
                if memory.is_memory()
                    && count.counts == Some(&memory.name)
                    && !(memory.is_list && count.is_size) =>
            {
                ReplyType::Named("ArrayReply<Self>")
            }
            _ => ReplyType::Generated(format!("{}Reply", context.rust_name(name))),
        })
    }

    let problem = |message: &str| Err(Problem::new(format!("routines.{name}.reply: {message}")));
    let settings = context.settings.routine(name);
    let own = settings.and_then(|settings| words(settings.reply.as_ref()));
    let usual = usual_reply(context, name)?;
    let by_hand = is_by_hand(context, name, Way::Reply);
    let usual = if by_hand {
        ReplyType::ByHand(format!("{}Reply", context.rust_name(name)))
    } else {
        usual
    };
    let Some(own) = own else {
        return Ok(usual);
    };
    if own == usual.as_str() {
        return problem("that is what it would be anyway");
    }
    if is_shared(own) && context.routine(name)?.reply.is_none() {
        return problem("nobody sends a reply");
    }
    if is_shared(own) == by_hand {
        return problem(
            "a type that is written by hand needs a `reply_by_hand`, and one that routines share can't have it",
        );
    }
    Ok(ReplyType::Named(own))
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
        if is_by_hand(context, name, Way::Request) {
            call_by_hand(context, &mut names, name, Way::Request)?;
        } else {
            of_routine.request = Some(declared(context, &mut names, name, Way::Request)?);
        }
        if is_by_hand(context, name, Way::Reply) {
            call_by_hand(context, &mut names, name, Way::Reply)?;
        } else if let ReplyType::Generated(_) = reply_type(context, name)? {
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
            if is_by_hand(context, name, Way::Request) {
                let reply = reply_type(context, name)?;
                let reply = self.declared_reply(&reply, home)?;
                let docs = self.docs.request_by_hand(name, home, &reply)?;
                let path = format!("{folder}/{TEXTS}/{}.txt", context.rust_name(name));
                add_file(files, path, as_file(&docs))?;
            }
            if is_by_hand(context, name, Way::Reply) {
                let docs = self.docs.reply_by_hand(name, home)?;
                let reply = reply_type(context, name)?;
                let path = format!("{folder}/{TEXTS}/{}.txt", reply.as_str());
                add_file(files, path, as_file(&docs))?;
            }
        }
        Ok(())
    }

    /// The limits of a message that our code makes, which is a reply or a request that is written by hand.
    fn limits(&self, name: &'c str, way: Way) -> Result<Option<Text>, Problem> {
        let context = self.docs.context;
        if way == Way::Request && !is_by_hand(context, name, way) {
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

    /// The type of a reply with its path, which `use` has if many routines share it.
    fn declared_reply<'r>(
        &self,
        reply: &'r ReplyType<'_>,
        home: &str,
    ) -> Result<Reply<'r>, Problem> {
        let kind = reply.as_str();
        let name = without_parameters(kind);
        let path = if matches!(kind, "()" | "bool") {
            None
        } else if self.docs.context.module(name).is_some() {
            Some(self.docs.context.path(name, home)?)
        } else {
            Some(format!("crate::{name}"))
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
        let reply = reply_type(context, name)?;
        let reply = self.declared_reply(&reply, home)?;
        let names = self.docs.names_of(name)?;
        let fields = Fields {
            context,
            message: routine.fields(Way::Request),
            home,
            names: &names,
        };

        let mut docs = self.docs.request(name, home, &reply)?;
        docs.extend(self.docs.request_ending(name, home)?);
        let mut lines = vec!["request! {".into(), as_comment(&docs, 4)];
        if !body.is_empty() {
            lines.extend(derives(context, body));
        }
        let brace = if ports.is_empty() && !body.is_empty() {
            " {"
        } else {
            ""
        };
        let declaration = format!(
            "    {} = {} -> {}{brace}",
            context.rust_name(name),
            routine.id,
            reply.kind
        );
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
        let is_fixed = |port: &&Port<'_>| port.constant.is_some();
        let fixed = ports.iter().take_while(is_fixed).count();
        let (fixed, others) = ports.split_at(fixed);
        if others.iter().any(|port| port.constant.is_some()) {
            let message = format!("{name}.reply: the ports with a `constant` have to be the first");
            return Err(Problem::new(message));
        }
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
        for port in fixed {
            let (meaning, place) = port
                .docs
                .texts_of_one(context, fields.message, home, &names)?;
            let constant = port.constant.unwrap_or_default();
            let always = format!(
                " Our server always sends [`PortHandle::{constant}`]({HANDLE}::{constant})."
            );
            let start = format!("- `{}`: ", port.name);
            let item = said!(start, uncapitalized(meaning), " ", place, always);
            lines.push("    ///".into());
            lines.push(as_comment(&[Paragraph::one(item)], 4));
        }
        lines.extend(derives(context, body));
        let size = if size.least == size.most {
            size.least.to_string()
        } else {
            format!("{} to {}", size.least, size.most)
        };
        lines.push(format!("    {rust}Reply for {rust}, {size} bytes").into());
        if !fixed.is_empty() {
            let constants = fixed.iter().map(|port| {
                let constant = port.constant.unwrap_or_default();
                format!("{constant}: {}", right_type(port.right))
            });
            let constants = constants.collect::<Vec<_>>().join(", ");
            lines.push(format!("    fixed ports {{ {constants} }}").into());
        }
        if !others.is_empty() {
            lines.extend(fields.ports(others)?);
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

/// The attribute for the traits that only the types of some fields have.
fn derives(context: &Context<'_>, body: &[RustField<'_>]) -> Option<Text> {
    let kinds = || body.iter().map(|field| &*field.kind);
    let traits = ["Copy", "Eq"].into_iter();
    let traits: Vec<_> = traits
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
struct Fields<'g, 'c> {
    context: &'g Context<'c>,
    /// The fields of the definition.
    message: &'g [Field<'c>],
    home: &'g str,
    names: &'g FieldNames,
}

impl<'c> Fields<'_, 'c> {
    fn body(&self, body: &[RustField<'c>]) -> Result<Vec<Text>, Problem> {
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
    fn imports(&self, body: &[RustField<'c>]) -> Result<BTreeSet<String>, Problem> {
        let kinds = body.iter().map(|field| &*field.kind);
        let codecs = body.iter().filter_map(|field| field.codec.as_deref());
        self.context.paths(self.home, kinds.chain(codecs))
    }
}
