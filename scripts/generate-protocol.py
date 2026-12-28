#!/usr/bin/env python3
"""Write the `request!` and `reply!` declarations of the sugarplum-skylight-protocol crates from the definitions of the
messages in the skylight-protocol repository.

Run in the development shell: python3 scripts/generate-protocol.py --crate CRATE OUT | --all OUT [--format] | --check | --self-test
  --crate  is what the build script of a crate runs, with its folder, such as `crates/skylight-protocol/window`. The crate
           includes what this writes to OUT.
  --all    writes the files of every crate to OUT, each where it would be in the repository; --format formats them for a reader.
  --check  writes nothing. It fails if nothing needs a setting, if a text of the definitions is in no documentation, if no source
           file includes a generated file, or if Git has one.
The definitions are the JSON file that SUGARPLUM_HARNESS_MIG_DEFINITIONS names. What they don't say, because it is only
about Rust, is in crates/skylight-protocol/generate.toml. It covers the groups that are listed there. This writes a
`generated.rs` for the requests and one for the replies of each subject, one with the names that Rust gives to fields, for the
tests in meta/tests/definitions/, one with the table of all routines, those with the constants of `FieldId` and `EventType`,
and those with the `calls!` of each crate, which decode the requests.
For a message whose type is written by hand it writes the documentation alone, as `generated/NAME.txt`, and also for the types and
the formats of the definitions. One that has no type in Rust is only in the book.
A message, field, type or format that no setting covers is an error.
"""

import json
import os
import re
import sys
import tomllib
from pathlib import Path

import protocol_files
import protocol_samples as samples
import protocol_table
from protocol_docs import NUMBER_WORDS, NUMBERS, capitalized, crate_name
from protocol_export import Export, mark, marks_in, without_marks
from protocol_shared import ONLY_IN_BOOK, SharedDocs
from protocol_text import WIDTH, flowed, known, paragraphs, sentence, uncapitalized

VARIABLE = "SUGARPLUM_HARNESS_MIG_DEFINITIONS"
FORMAT = 6  # The version of the export that this reads.
CRATES = "crates/skylight-protocol"
SETTINGS = f"{CRATES}/generate.toml"
CALL = f"{CRATES}/meta/src/request/generated.rs"
INDENT = "    "
NAMES = f"{CRATES}/meta/tests/definitions/names/generated.rs"
TABLE = f"{CRATES}/base/src/table/generated.rs"
TEXTS = "generated"  # The folder of the texts for what is written by hand.
EVENT_FIELDS = f"{CRATES}/connection/src/event_stream/generated.rs"
EVENT_SHAPES = f"{CRATES}/connection/src/event_stream/shapes/generated.rs"
EVENT_TYPES = "crates/models/src/input/generated.rs"
BASE = "sugarplum_skylight_protocol_base"
HEADER = "// scripts/generate-protocol.py writes this from the definitions of the messages, when the crate is built."
BUILT_IN = {*NUMBERS, "bool", "Self", "String", "Vec"}
HANDLE = "sugarplum_models::PortHandle"
NAME_MAX = 128  # The most bytes of a text that the codec `Name` takes.
SETTING_KEYS = {"subjects", "calls", "book", "use", "types", "codecs", "names", "joined", "not", "events", "routines", "topics", "formats", "only_in_book", "shared", "unsaid"}
ROUTINE_KEYS = {"client", "name", "by_hand", "reply", "reply_by_hand", "doc", "request", "joined", "reply_fields"}
FIELD_KEYS = {"name", "names", "type", "codec", "doc"}
OTHER_FIELD_KEYS = {"split", "constant"}  # Of a structure, and of a port.
JOIN_KEYS = {"fields", "each", "type"}  # And `doc`, which is not required.


class Problem(Exception):
    """Something that the settings or the definitions have to say first."""


class Settings:
    """The settings, which remembers what was used."""

    def __init__(self, data):
        self.data, self.used = data, set()
        joins = [("joined", name) for name in self.peek("joined")]
        for name in data.get("routines", {}):
            self.known(ROUTINE_KEYS, "routines", name)
            for key in ("by_hand", "reply_by_hand"):
                reason = self.peek("routines", name).get(key, "-")
                if not isinstance(reason, str) or not reason:
                    raise Problem(f"routines.{name}.{key}: it has to say why")
            joins += [("routines", name, "joined", join) for join in self.peek("routines", name, "joined")]
            for fields in ("request", "reply_fields"):
                for field in self.peek("routines", name, fields):
                    self.known(FIELD_KEYS | OTHER_FIELD_KEYS, "routines", name, fields, field)
                    if {"name", "names"} <= set(self.peek("routines", name, fields, field)):
                        raise Problem(f"routines.{name}.{fields}.{field}: it can't have both `name` and `names`")
        for join in joins:
            self.known(JOIN_KEYS | {"doc"}, *join)
            if missing := [key for key in sorted(JOIN_KEYS) if not self.peek(*join, key)]:
                raise Problem(f"{'.'.join(join)}: it needs `{missing[0]}`")
        self.known(SETTING_KEYS)
        self.known({"names", "groups", "docs"}, "events")

    def known(self, keys, *path):
        if unknown := set(self.peek(*path)) - keys:
            raise Problem(f"{'.'.join([*path, min(unknown)])}: there is no such setting")

    def peek(self, *path):
        found = self.data
        for key in path:
            found = found.get(key, {})
        return found

    def get(self, *path):
        """The setting, or `None`. It counts as used."""
        found = self.data
        for key in path:
            if key not in found:
                return None
            found = found[key]
        self.used.add(path)
        return found

    def item(self, value, *path):
        """Whether the list at `path` has `value`, which then counts as used."""
        if value in (self.peek(*path) or []):
            self.used.add((*path, value))
            return True
        return False

    def unused(self):
        def leaves(value, path):
            if path in self.used:
                return
            if isinstance(value, dict) and value:
                for key, inner in value.items():
                    yield from leaves(inner, (*path, key))
            elif isinstance(value, list) and value:
                for inner in value:
                    if (*path, inner) not in self.used:
                        yield ".".join([*path, str(inner)])
            else:
                yield ".".join(path)

        return list(leaves(self.data, ()))


class Generator(SharedDocs):
    problem = Problem

    def __init__(self, export, settings, reach):
        """`reach` has the crates that each crate depends on, so the items that its documentation can link to."""
        if export.get("format") != FORMAT:
            raise Problem(f"{VARIABLE} names an export of format {export.get('format')}, and this reads format {FORMAT}")
        marked = Export(export, Problem)
        self.places = marked.places  # The mark of each part that the documentation has to show -> its path.
        self.routines, self.types, self.formats = (marked.data[kind] for kind in ("routines", "types", "formats"))
        self.settings, self.reach = settings, reach
        self.table = export["table"]
        self.modules, self.subjects = {}, {}
        for module, names in settings.peek("use").items():
            for name in names:
                self.put(self.modules, name, module, "use")
        for subject, names in settings.peek("subjects").items():
            for name in names:
                self.put(self.subjects, name, subject, "subjects")
                if name not in self.routines:
                    raise Problem(f"subjects.{subject}: the definitions have no routine {name}")
        self.called = {}  # (routine, the definition's name of a field) -> Rust's.
        self.renamed = {}  # The same, for those that have a name of their own in the routine.
        self.nameless = {}  # The same, for those that have no name in the definitions: only the documentation needs it. One that
        # is several in Rust has a list.
        self.arrays = set()  # (routine, Rust's name) of the fields that are arrays.
        self.joined_anywhere = set()
        self.messages = {}  # (routine, "request" or "reply") -> what `fields` returns, for those to write.

    @staticmethod
    def put(table, name, value, setting):
        if name in table:
            raise Problem(f"{setting}: {name} is in both {table[name]} and {value}")
        table[name] = value

    def call(self, routine, theirs, ours, is_own=True):
        """Note what Rust calls a field. It is one name for a routine, because the texts and the tests don't tell its request
        from its reply."""
        if (other := self.called.setdefault((routine, theirs), ours)) != ours:
            raise Problem(f"routines.{routine}: `{theirs}` is both `{other}` and `{ours}` in Rust, and has to have one name")
        if is_own:
            self.renamed[routine, theirs] = ours

    def rust_name(self, routine):
        return self.settings.get("routines", routine, "name") or routine

    # --- Types ---

    @staticmethod
    def names_in(*kinds):
        return {name for kind in kinds for name in re.findall(r"[A-Za-z_]\w*", kind)}

    def paths(self, crate, *kinds):
        """The paths of every type, codec and constant in these."""
        return {self.path(name, crate) for name in self.names_in(*kinds) - BUILT_IN}

    def path(self, name, crate):
        """The path of a Rust type that `use` has, as the crate names it."""
        module = self.modules.get(name)
        if module is None:
            raise Problem(f"use: no module has {name}")
        self.settings.item(name, "use", module)
        return re.sub(rf"^{crate_name(crate)}\b", "crate", module) + f"::{name}"

    def usual(self, field):
        """The usual type and codec of a field, each with the setting that says so, or `None` for one that has no rule. The
        most that a list or bytes in the body can hold is part of the codec, so there is no usual one."""
        kind, codec = field["type"], None
        rule = ("types", kind) if kind in self.settings.peek("types") else None
        kind = self.settings.peek("types").get(kind) or (kind if kind in NUMBERS or kind in self.modules else None)
        if field.get("wire") == "text":
            kind, rule, codec = "String", None, "text" if field.get("max") == NAME_MAX else None
        elif field.get("in") == "memory":
            codec = "memory_list" if field.get("list") else "memory"
        elif not field.get("list") and field.get("wire") != "bytes":
            return kind, rule, "", None
        kind = f"Vec<{kind}>" if kind and field.get("list") else kind
        return kind, rule, self.settings.peek("codecs").get(codec), ("codecs", codec)

    def can(self, trait, kinds):
        return not [name for name in sorted(self.names_in(*kinds)) if self.settings.item(name, "not", trait)]

    # --- Fields ---

    def fields(self, routine, way):
        """The ports of a message: name, right, constant and documentation. And the fields of its body in the order of the wire:
        name, type, codec and documentation. A list, a text or memory is where its count is. The documentation is a function,
        because it needs the names of all fields: it takes the crate and the names, and returns paragraphs."""
        where = ("routines", routine, "request" if way == "request" else "reply_fields")
        message = self.routines[routine][way]["fields"]
        by_name = {field["name"]: field for field in message}
        texts = {f"{field['name']}_offset" for field in message if field.get("wire") == "text"}
        ports, body, counted = [], [], []
        for field in message:
            held = next((field[key] for key in ("size_of", "length_of", "count_of") if key in field), None)
            if field.get("in") == "port":
                ports.append(self.port(routine, (*where, field["name"]), field, message))
            elif held:
                counted.append(held)
                body.append(by_name[held])
            elif "in" in field or field["name"] in texts or field["name"] in counted:
                continue
            elif "ignored" in field:
                raise Problem(f"{routine}.{way}.{field['name']}: there is no rule for a field that is ignored")
            else:
                body.append(field)
        memory = [name for name, field in by_name.items() if field.get("in") == "memory"]
        if missing := [name for name in memory if name not in counted]:
            raise Problem(f"{routine}.{way}.{missing[0]}: no field has its count")
        if memory != [name for name in counted if name in memory]:
            raise Problem(f"{routine}.{way}: the descriptors are in another order than their counts, and Rust would read them in that")
        return ports, self.in_rust(routine, where, body, message)

    def in_rust(self, routine, where, body, message):
        """The fields as Rust has them, those that are one in Rust put together."""
        result = []
        joins = [("routines", routine, "joined", name) for name in self.settings.peek("routines", routine, "joined")]
        joins += [("joined", name) for name in self.settings.peek("joined")]
        body = [part for field in body for part in self.split(where, field)]
        while body:
            for path in joins:
                name, parts = path[-1], self.settings.peek(*path)["fields"]
                joined = body[: len(parts)]
                if [field["name"] for field in joined] == parts:
                    rule, setting = self.settings.get(*path), ".".join(path)
                    types = rule["each"] if isinstance(rule["each"], list) else [rule["each"]] * len(parts)
                    if types != [field["type"] for field in joined] or any("times" in field for field in joined):
                        raise Problem(f"{setting}: {', '.join(parts)} of {routine} are not of the types in `each`")
                    if len({field.get("meaning", field.get("unknown", sentence(field["name"], field["type"]))) for field in joined}) > 1 and "doc" not in rule:
                        raise Problem(f"{setting}: the fields of {routine} have different texts, so it needs a `doc`")
                    result.append((name, rule["type"], "", self.docs_of_join(rule.get("doc"), joined, message)))
                    if path[0] == "joined":
                        self.joined_anywhere.add(name)
                    for at, part in enumerate(parts):
                        if part.startswith("unknown_"):
                            self.nameless[routine, part] = f"{name}.{at}"
                        else:
                            self.call(routine, part, f"{name}.{at}", is_own=path[0] == "routines")
                    if rule["type"].startswith("["):
                        self.arrays.add((routine, name))
                    body = body[len(parts) :]
                    break
            else:
                result += self.one(routine, (*where, body[0]["name"]), body[0], message)
                body = body[1:]
        return result

    def split(self, where, field):
        """The fields of a structure that Rust has no type for, or the field itself."""
        path = (*where, field["name"], "split")
        if self.settings.peek(*path) is not True:
            return [field]
        self.settings.get(*path)
        if not self.types.get(field["type"], {}).get("fields"):
            raise Problem(f"{'.'.join(path)}: `{field['type']}` is no structure")
        members = self.members(where[1], where[2], field)
        return [members[0] | {"part_of": field}, *members[1:]]

    def members(self, routine, way, field):
        """The fields of a structure that Rust has no type for, each as a field of the message, or nothing."""
        where = ("routines", routine, "reply_fields" if way == "reply" else way, field["name"], "split")
        if self.settings.peek(*where) is not True:
            return []
        types = self.types
        return [
            {**member, "name": f"{field['name']}.{member['name']}", "at": field["at"] + member["at"], "wire": types.get(member["type"], {}).get("wire", member["type"])}
            for member in types[field["type"]]["fields"]
        ]

    def port(self, routine, where, field, message):
        """The name, right, constant and documentation of a port. Only one in a reply can be a constant."""
        theirs = field["name"]
        name = self.settings.get(*where, "name")
        self.call(routine, theirs, name or theirs, is_own=name is not None)
        doc = self.settings.get(*where, "doc")
        right = "".join(word.capitalize() for word in field["right"].split("_"))
        constant = self.settings.get(*where, "constant") if where[2] == "reply_fields" else None
        return name or theirs, right, constant, self.docs_of_field(field, message, doc=doc)

    def one(self, routine, where, field, message):
        """One field of a definition, which is several in Rust if it has `names`."""
        own = {key: self.settings.get(*where, key) for key in self.settings.peek(*where) if key in FIELD_KEYS}
        theirs, setting = field["name"], ".".join(where)
        kind, kind_rule, codec, codec_rule = self.usual(field)
        name = self.settings.peek("names").get(theirs, None if theirs.startswith("unknown_") else theirs)
        values = []
        for key, usual, rule in (("name", name, ("names", theirs)), ("type", kind, kind_rule), ("codec", codec, codec_rule)):
            if key in own and own[key] == usual:
                raise Problem(f"{setting}.{key}: that is what it would be anyway")
            if key not in own and usual is None and not (key == "name" and "names" in own):
                raise Problem(f"{setting}: no rule says its `{key}`, which is `{field['type']}` in the definitions" if key == "type" else f"{setting}: it needs a `{key}`")
            if key not in own and rule:
                self.settings.get(*rule)
            values.append(own.get(key, usual))
        name, kind, codec = values
        names = own.get("names", [name])
        if len(names) != field.get("times", 1):
            raise Problem(f"{setting}: it is {field.get('times', 1)} numbers, and needs as many `names`")
        if theirs.startswith("unknown_"):
            self.nameless[routine, theirs] = names[0] if len(names) == 1 else names
        else:
            self.call(routine, theirs, name, is_own="name" in own)
            for at, member in enumerate(self.types.get(field["type"], {}).get("fields", [])):
                self.call(routine, f"{theirs}.{member['name']}", f"{name}.{at}")
        docs = self.docs_of_field(field, message, kind, own.get("doc"))
        return [(each, kind, codec, docs) for each in names]

    def docs_of_field(self, field, message, kind=None, doc=None):
        """The documentation of a field of the type `kind` in Rust: what it means, and where it is."""

        def write(crate, names):
            text = self.meaning(field, crate, names)
            text += self.values(field["type"], text) if kind in NUMBERS else ""
            place = self.layout_of(field, message, crate, names, kind)
            return [[f"{text} {doc}" if doc else text], [capitalized(place)]]

        return write

    def docs_of_join(self, doc, parts, message):
        """The same for a field that is several ones in the definitions. `doc` sums them up, or they have the same text."""

        def write(crate, names):
            first, *others = parts
            if doc is None and not any("note" in part for part in parts):
                text = self.meaning_alone(first, crate, names)
                # The others have the same text, or the same name without a text.
                text += "".join(mark(part, key) for part in others for key in ("meaning", "unknown", "ignored"))
                if len({part["evidence"] for part in parts}) > 1:
                    return [[text], [self.item(part["name"], part, message, crate, names) for part in parts]]
                text = known(text, first["evidence"]) + "".join(mark(part, "evidence") for part in others)
                return [[text], [f"- `{part['name']}` {self.layout_of(part, message, crate, names)}" for part in parts]]
            head = doc or self.meaning_alone(first, crate, names)
            return [[head], [self.item(part["name"], part, message, crate, names) for part in parts]]

        return write

    def values(self, kind, text):
        """What the values of an enum are, for a field that is a number in Rust: those that the text names, or all."""
        enum = self.types.get(kind, {})
        values = {value["value"]: value["name"] for value in enum["values"]} if enum.get("kind") == "enum" else {}
        named = [(value, name) for value, name in values.items() if name]
        told = [(value, name) for value, name in named if f"`{name}`" in text]
        said = ", ".join(f"{value} is `{name}`" for value, name in told or named)
        return (f" {said}." if said else "") + (" Others have no name." if said and not told and len(named) < len(values) else "")

    # --- Messages ---

    def reply_type(self, name):
        """What a request declares as its reply, and whether that is a type that is generated."""
        own, (usual, is_generated) = self.settings.get("routines", name, "reply"), self.usual_reply(name)
        by_hand, usual_by_hand = self.settings.get("routines", name, "reply_by_hand"), f"{self.rust_name(name)}Reply"
        if own is not None and own == (usual_by_hand if by_hand else usual):
            raise Problem(f"routines.{name}.reply: that is what it would be anyway")
        if own is not None and ("<Self" in own) == bool(by_hand):
            raise Problem(f"routines.{name}.reply: a type that is written by hand needs a `reply_by_hand`, and one that routines share can't have it")
        if by_hand:
            return own or usual_by_hand, False
        return (own, False) if own is not None else (usual, is_generated)

    def usual_reply(self, name):
        """The same without a setting."""
        reply = self.routines[name]["reply"]
        fields = reply["fields"] if reply else []
        if not fields:
            return "()", False
        if len(fields) == 1 and fields[0]["type"] == "u8" and not {"times", "unknown"} & set(fields[0]):
            return "bool", False
        if len(fields) == 2 and fields[0].get("in") == "memory" and fields[0]["name"] in (fields[1].get("size_of"), fields[1].get("count_of")):
            return "ArrayReply<Self>", False
        return f"{self.rust_name(name)}Reply", True

    def rust_names(self, name):
        """What Rust calls the fields that a text about a routine can name."""
        found = {}
        for way in ("request", "reply"):
            fields = (self.routines[name][way] or {"fields": []})["fields"]
            for field in [part for field in fields for part in (field, *self.members(name, way, field))]:
                theirs = field["name"]
                found[theirs] = self.settings.peek("names").get(theirs) or theirs
                found[theirs] = self.renamed.get((name, theirs)) or self.nameless.get((name, theirs), found[theirs])
                whole, _, at = found[theirs].rpartition(".") if isinstance(found[theirs], str) else ("", "", "")
                if (name, whole) in self.arrays:
                    found[theirs] = f"{whole}[{at}]"
        return found

    def declared(self, fields, crate, names, indent):
        """The lines of the fields between two braces."""
        lines = []
        for name, kind, codec, text in fields:
            lines += paragraphs(text(crate, names), indent)
            lines.append(f"{' ' * indent}{name}: {kind}{f' as {codec}' if codec else ''},")
        return lines

    def declared_ports(self, ports, crate, names):
        lines = ["    ports {"]
        for name, right, _, text in ports:
            lines += [*paragraphs(text(crate, names), 8), f"        {name}: {right},"]
        return [*lines, "    }"]

    def path_of_reply(self, reply, crate):
        """The path of the type of a reply, which `use` has if many routines share it."""
        reply = reply.partition("<")[0]
        return self.path(reply, crate) if reply in self.modules else f"crate::{reply}"

    def request(self, name, crate):
        """The declaration of a request, and the paths that it needs."""
        routine = self.routines[name]
        ports, body = self.messages[name, "request"]
        if ports and not body:
            raise Problem(f"{name}: `request!` can't declare ports without a body")
        reply, _ = self.reply_type(name)
        names, imports, path = self.rust_names(name), set(), None
        if reply not in ("()", "bool"):
            path = self.path_of_reply(reply, crate)
            imports.add(path)
        lines = paragraphs([*self.request_docs(name, crate, (reply, path)), *self.request_ending(name, crate)], 4)
        kinds = [kind for _, kind, _, _ in body]
        if body:
            traits = [trait for trait in ("Copy", "Eq") if self.can(trait, kinds)]
            if traits:
                lines.append(f"    #[derive({', '.join(traits)})]")
        lines.append(f"    {self.rust_name(name)} = {routine['id']} -> {reply}" + (" {" if body and not ports else ""))
        if ports:
            lines += [*self.declared_ports(ports, crate, names), "    body {"]
        if body:
            lines += [*self.declared(body, crate, names, 8), "    }"]
        return ["request! {", *lines, "}"], imports | self.paths(crate, *kinds, *(codec for _, _, codec, _ in body))

    def reply(self, name, crate):
        """The declaration of a reply of a fixed size, and the paths that it needs."""
        message = self.routines[name]["reply"]
        ports, body = self.messages[name, "reply"]
        if not isinstance(message["size"], int) or any(field.get("in") == "memory" for field in message["fields"]):
            raise Problem(f"routines.{name}: `reply!` can't declare its reply, so write it by hand and say why in `reply_by_hand`")
        names, rust = self.rust_names(name), self.rust_name(name)
        fixed = [port for port in ports if port[2]]
        if ports[: len(fixed)] != fixed:
            raise Problem(f"{name}.reply: the ports with a `constant` have to be the first")
        lines = paragraphs(self.reply_docs(name, crate, [field[0] for field in [*ports, *body]]), 4)
        for port, _, constant, text in fixed:
            always = f"Our server always sends [`PortHandle::{constant}`]({HANDLE}::{constant})."
            meaning, where = text(crate, names)
            lines += ["    ///", *paragraphs([[f"- `{port}`: {uncapitalized(meaning[0])} {where[0]} {always}"]], 4)]
        lines.append(f"    {rust}Reply for {rust}, {message['size']} bytes")
        if fixed:
            lines.append(f"    fixed ports {{ {', '.join(f'{constant}: {right}' for _, right, constant, _ in fixed)} }}")
        if len(ports) > len(fixed):
            lines += self.declared_ports(ports[len(fixed) :], crate, names)
        if body:
            lines += ["    body {" if ports else "    status body {", *self.declared(body, crate, names, 8), "    }"]
        return ["reply! {", *lines, "}"], {f"crate::{rust}"} | self.paths(crate, *(kind for _, kind, _, _ in body))

    # --- Events ---

    def event_fields(self):
        """The fields of an event in the order of their numbers, each with its name in Rust and the title of its group."""
        fields = [(field, panel["title"]) for panel in self.formats["Event"]["panels"] for field in panel["fields"] if "key" in field]
        for field, group in sorted(fields, key=lambda each: each[0]["key"]):
            if not (name := self.settings.get("events", "names", str(field["key"]))):
                raise Problem(f"events.names: field {field['key']} has no name")
            yield field, name, group

    def events_with(self, field, group):
        """The events that have a field, as it goes on after `in`."""
        return self.events_in_words(field, group) + mark(field, "events")

    def events_in_words(self, field, group):
        events = field.get("events")
        if events is None:
            if not (events := self.settings.get("events", "groups", group)):
                raise Problem(f"events.groups: field {field['key']} doesn't say which events have it, and neither does {group!r}")
            return events
        if events == "all":
            return "every event"
        if "events" in events:
            return events
        return f"events of {events}" if events.startswith("types ") else f"{' and '.join(events.split(', '))} events"

    def event_field(self, field, group, crate):
        """The paragraphs about a field of an event."""
        values = field.get("values", [])
        text = known(self.meaning_alone(field, crate, {}), field["evidence"])
        if doc := self.settings.get("events", "docs", str(field["key"])):
            text += f" {doc}"
        times, kind = field.get("times", 1), field["type"]
        if kind == "bytes":
            what = "bytes"
        else:
            kind = self.text(f"[{kind}]", crate, {}) if kind in self.types else f"`{kind}`"
            what = f"a list of {kind}" if field.get("list") else f"{NUMBER_WORDS.get(times, times)} {kind}"
            what += f" (`{field['wire']}`)" if field["type"] in self.types else ""
        place = f"Field {field['key']}, {what}, in {self.events_with(field, group)}."
        yield [f"{text}{f' {place}' if values else ''}"]
        if values:
            yield [f"- {value['value']}: {known(self.text(value['meaning'], crate, {}), value['evidence'])}" for value in values]
        rest = [] if values else [place]
        rest += [f"Seen: {self.text(field['seen'], crate, {})}."] if "seen" in field else []
        rest += [self.text(field["note"], crate, {})] if "note" in field else []
        if rest:
            yield [" ".join(rest)]

    def event_constants(self):
        """The constants of `FieldId`."""
        lines = ["impl FieldId {"]
        for field, name, group in self.event_fields():
            lines += [*paragraphs(self.event_field(field, group, "connection"), 4), f"    pub const {name}: Self = Self({field['key']});"]
        # `pub`, because rustdoc shows the source of a file only if it has an item of its own, which an `impl` is not.
        return "\n".join([HEADER, "", "pub use super::FieldId;", "", *lines, "}", ""])

    def event_shapes(self):
        """What each field is on the wire, for the tests."""
        wires = {"u32": "Int", "i32": "Int", "u64": "Wide", "f32": "Float", "bytes": "Bytes"}
        rows = []
        for field, name, _ in self.event_fields():
            is_open = field.get("list") or field["type"] == "bytes"
            wire = wires.get(field.get("wire", field["type"]))
            if wire is None or (wire == "Float") != field.get("big_endian", False):
                raise Problem(f"field {field['key']} of an event is of a type that no recorded one has")
            rows.append(f"    (FieldId::{name}, Wire::{wire}, {'None' if is_open else f'Some({field.get("times", 1)})'}),")
        about = "/// Each field, the type of its values, and how many there are, unless that varies."
        lines = [HEADER, "", "use super::{FieldId, Wire};", "", about, "pub(super) const SHAPES: &[(FieldId, Wire, Option<usize>)] = &["]
        return "\n".join([*lines, *rows, "];", ""])

    def event_types(self):
        """The constants of `EventType`."""
        lines = ["impl EventType {"]
        for value in self.types["EventType"]["values"]:
            if not value["name"]:
                raise Problem(f"types.EventType: {value['value']} has no name")
            text = self.text(value["meaning"], "models", {})
            if "apple" in value:
                # After the first sentence, which says what the type is.
                text, found = re.subn(r"\.(?=\W|$)", lambda _: f" (`{value['apple']}`).", text, count=1)
                if not found:
                    raise Problem(f"types.EventType: the meaning of {value['value']} is no sentence")
                text += mark(value, "apple")
            lines += [*paragraphs([[known(text, value["evidence"])]], 4), f"    pub const {value['name']}: Self = Self({value['value']});"]
        # `pub` as in `event_constants`.
        return "\n".join([HEADER, "", "pub use super::EventType;", "", *lines, "}", ""])

    # --- Files ---

    def files(self, is_complete=True):
        """The generated files: path -> text. Without `is_complete` a setting may be left over, and a part of the definitions unsaid."""
        for subject, names in self.settings.peek("subjects").items():
            for name in names:
                self.settings.item(name, "subjects", subject)
                if self.settings.get("routines", name, "by_hand"):
                    self.call_by_hand(name, "request")
                else:
                    self.messages[name, "request"] = self.fields(name, "request")
                if self.settings.get("routines", name, "reply_by_hand"):
                    self.call_by_hand(name, "reply")
                elif self.reply_type(name)[1]:
                    self.messages[name, "reply"] = self.fields(name, "reply")
        result = {}
        for subject, names in self.settings.peek("subjects").items():
            crate, _, module = subject.partition("/")
            folder = f"{CRATES}/{crate}/src/" + (f"{module}/" if module else "")
            for way, write in (("request", self.request), ("reply", self.reply)):
                blocks, imports = [], {f"{BASE}::{way}"}
                for name in names:
                    if (name, way) in self.messages:
                        block, needed = write(name, crate)
                        blocks.append("\n".join(block))
                        imports |= needed
                if blocks:
                    file = f"{folder}{'requests' if way == 'request' else 'replies'}/generated.rs"
                    result[file] = "\n\n".join([HEADER, grouped(imports), *blocks]) + "\n"
            texts = {}
            for name in names:
                if self.settings.get("routines", name, "by_hand"):
                    reply, _ = self.reply_type(name)
                    path = None if reply in ("()", "bool") else self.path_of_reply(reply, crate)
                    texts[self.rust_name(name)] = list(self.by_hand(name, crate, "request", (reply, path)))
                if self.settings.get("routines", name, "reply_by_hand"):
                    texts[self.reply_type(name)[0]] = list(self.by_hand(name, crate, "reply"))
            for item, docs in texts.items():
                result[f"{folder}{TEXTS}/{item}.txt"] = in_file(docs)
        for (crate, ours), parts in self.shared().items():
            folder = "crates/models" if crate == "models" else f"{CRATES}/{crate}"
            result[f"{folder}/src/{TEXTS}/{ours}.txt"] = in_file(self.shared_docs(parts, crate))
        result |= self.calls()
        result[NAMES] = self.names_for_the_tests()
        result[TABLE] = protocol_table.routine_table(self.table, HEADER, Problem)
        result |= {EVENT_FIELDS: self.event_constants(), EVENT_SHAPES: self.event_shapes(), EVENT_TYPES: self.event_types()}
        shown = marks_in("".join(result.values()))
        unsaid = [path for its_mark, path in self.places.items() if its_mark not in shown and not self.excepted(path)]
        if is_complete and unsaid:
            raise Problem(f"no documentation shows these parts of the definitions: {', '.join(unsaid)}")
        if is_complete and (unused := self.settings.unused()):
            raise Problem("nothing needs these settings, so remove them: " + ", ".join(unused))
        return {path: without_marks(text) for path, text in result.items()}

    def calls(self):
        """The enums that decode the requests: one for the crates of each setting, and `Call` for the others and for these."""
        files, groups, of_crate = {}, [], {}
        for subject, names in self.settings.peek("subjects").items():
            of_crate.setdefault(subject.partition("/")[0], []).extend(self.rust_name(name) for name in names)
        for name in self.settings.peek("calls"):
            crates, group, about = (self.settings.get("calls", name, key) for key in ("crates", "group", "about"))
            if not name.endswith("Call") or not (crates and group and about):
                raise Problem(f"calls.{name}: it needs `crates`, `group` and `about`, and a name that ends in `Call`")
            replies, module = f"{name.removesuffix('Call')}Reply", f"crate::{crates[0].replace('-', '_')}"
            own, imports = [], {f"{BASE}::calls"}
            for crate in crates:
                if crate not in of_crate:
                    raise Problem(f"calls.{name}: no subject is in {crate}, or another enum has it")
                own += (requests := of_crate.pop(crate))
                imports |= {f"{'crate' if crate == crates[0] else crate_name(crate)}::{request}" for request in requests}
            files[f"{CRATES}/{crates[0]}/src/generated.rs"] = "\n\n".join([HEADER, grouped(imports), self.call_list(name, replies, f"A decoded {about}.", own)])
            groups.append(((f"/// A {about}, see [`{module.removeprefix('crate::')}`]({module}).", f"{group}({name} -> {replies}),"), {f"{module}::{name}", f"{module}::{replies}"}))
        imports = {f"{BASE}::calls", "crate::routine::Routine"}.union(*(needed for _, needed in groups))
        imports |= {f"crate::{crate.replace('-', '_')}::{request}" for crate, requests in of_crate.items() for request in requests}
        unhandled = ["/// A routine the server has, valid in size and shape, that is not decoded yet.", "Unhandled(&'static Routine),"]
        blocks = ["groups {", *(f"{INDENT}{line}" for lines, _ in groups for line in lines), "}", "otherwise {", *(f"{INDENT}{line}" for line in unhandled), "}"]
        own = [request for requests in of_crate.values() for request in requests]
        files[CALL] = "\n\n".join([HEADER, grouped(imports), self.call_list("Call", "CallReply", "A request that passed the generic checks.", own, blocks)])
        return files

    @staticmethod
    def call_list(name, replies, summary, requests, more=()):
        """The `calls!` of one enum, indented here because rustfmt leaves it alone."""
        lines = [f"/// {summary}", f"{name} -> {replies} {{", *(f"{INDENT}{request}," for request in requests), "}", *more]
        return "\n".join(["calls! {", *(f"{INDENT}{line}" for line in lines), "}"]) + "\n"

    def excepted(self, path):
        """Whether a part of the definitions is meant to be in no documentation: of what only the book has, or with a reason."""
        kind, name, *_ = path.split(".")
        if kind in ("types", "formats") and name in self.settings.peek(ONLY_IN_BOOK):
            return True
        reason = self.settings.get("unsaid", path)
        if reason is not None and (not isinstance(reason, str) or not reason):
            raise Problem(f"unsaid.{path}: it has to say why")
        return reason is not None

    def names_for_the_tests(self):
        everywhere = list(self.settings.peek("names").items())
        for name in sorted(self.joined_anywhere):
            everywhere += [(part, f"{name}.{at}") for at, part in enumerate(self.settings.peek("joined", name)["fields"])]

        def rows(table):
            return "".join(f"({', '.join(map(json.dumps, row))}),\n" for row in table)

        routines = [(name, self.rust_name(name)) for name in self.subjects if self.rust_name(name) != name]
        return f"""{HEADER}

/// The definition's name of a routine, and the type's.
pub const ROUTINES: &[(&str, &str)] = &[
{rows(routines)}];

/// The definition's name of a field, and the type's, in every routine that has none of its own for it below.
pub const EVERYWHERE: &[(&str, &str)] = &[
{rows(everywhere)}];

/// The same in one routine.
pub const IN_ROUTINE: &[(&str, &str, &str)] = &[
{rows((*key, name) for key, name in sorted(self.renamed.items()))}];
"""


def in_file(docs):
    """The text of a file for `include_str!`."""
    return "\n".join(flowed(docs, WIDTH)) + "\n"


def grouped(paths):
    """The `use` lines for these paths, one for each module."""
    modules = {}
    for path in sorted(paths):
        module, _, name = path.rpartition("::")
        modules.setdefault(module, []).append(name)
    return "\n".join(f"use {module}::{{{', '.join(names)}}};" for module, names in modules.items())


def dependencies(root):
    """The crates that each crate of the workspace depends on, as Rust names them."""
    found = {}
    for path in [*root.glob("crates/*/Cargo.toml"), *root.glob(f"{CRATES}/*/Cargo.toml")]:
        manifest = tomllib.loads(path.read_text())
        found[manifest["package"]["name"].replace("-", "_")] = {name.replace("-", "_") for name in manifest.get("dependencies", {})}
    return found


def generate(root, export, settings, is_complete=True):
    return Generator(export, Settings(settings), dependencies(root)).files(is_complete)


def load():
    name = os.environ.get(VARIABLE)
    if not name:
        raise Problem(f"{VARIABLE} is not set. Run this in the development shell (`nix develop`), which sets it.")
    try:
        return json.loads(Path(name).read_text())
    except (OSError, ValueError) as error:
        raise Problem(f"{VARIABLE}: can't read {name}: {error}") from error


def self_test():
    def filled(text):
        """The sample with what every export has."""
        # The sizes of the memory are in the descriptors, at 32 and 56, and the second has only the start of its memory.
        sizes = bytearray(108)
        sizes[44], sizes[68] = 8, 100
        export = json.loads(text.replace("LONG", "00" * 385).replace("SIZES", sizes.hex()))
        for routine in export["routines"].values():
            for key, usual in {"ports": ["connection"], "samples": {}, "facts": [], "rules": [], "unknowns": [], "vectors": []}.items():
                routine.setdefault(key, usual)
            for error in routine.get("errors", []):
                error.setdefault("evidence", "mac")
            for vector in routine["vectors"]:
                vector.setdefault("request", "01" * 36)
                if vector["reply_values"]:
                    vector.setdefault("reply", "02" * 40)
            for message in filter(None, (routine.get("request"), routine.get("reply"))):
                message.setdefault("size", 40)
                for number, field in enumerate(message["fields"]):
                    of_type = field["type"] if field["type"] in NUMBERS else "u32"
                    message["fields"][number] = {"at": 32 + 4 * number, "evidence": "mac", "wire": of_type} | field
        for definition in [*export["types"].values(), *export["formats"].values()]:
            for key, usual in {"facts": [], "rules": [], "unknowns": []}.items():
                definition.setdefault(key, usual)
        for definition in export["formats"].values():
            for key, usual in {"panels": [], "parts": [], "examples": [], "kind": "data", "sent_by": "server"}.items():
                definition.setdefault(key, usual)
        for definition in export["types"].values():
            for key, usual in {"summary": "A type.", "evidence": "mac", "kind": "id", "wire": "u32"}.items():
                definition.setdefault(key, usual)
            for number, field in enumerate(definition.get("fields", [])):
                definition["fields"][number] = {"at": 4 * number, "evidence": "mac"} | field
        return export

    def run(old="", new="", export=samples.EXPORT, kind=Generator):
        assert old in samples.SETTINGS, old
        settings = Settings(tomllib.loads(samples.SETTINGS.replace(old, new, 1)))
        return kind(filled(export), settings, {"sugarplum_skylight_protocol_group": {"sugarplum_models"}, "sugarplum_skylight_protocol_connection": {"sugarplum_models"}}).files()

    files, folder = run(), f"{CRATES}/group/src/part"
    assert set(files) == {f"{folder}/requests/generated.rs", f"{folder}/replies/generated.rs", NAMES, TABLE, EVENT_FIELDS, EVENT_SHAPES, EVENT_TYPES, CALL, *samples.TEXTS}, set(files)
    for name, expected in samples.TEXTS.items():
        assert files[name] == expected, files[name]
    for name, expected in ((EVENT_FIELDS, samples.EVENT_FIELDS), (EVENT_SHAPES, samples.EVENT_SHAPES), (EVENT_TYPES, samples.EVENT_TYPES)):
        assert files[name].endswith(expected), files[name]
    for name, expected in (("requests", samples.REQUESTS), ("replies", samples.REPLIES)):
        assert files[f"{folder}/{name}/generated.rs"].endswith(expected), files[f"{folder}/{name}/generated.rs"]
    assert "use crate::{GetThing, PlaceThing, WireMode};\nuse sugarplum_models::{Point, ThingId};" in files[f"{folder}/replies/generated.rs"]
    rows = ['("PlaceTHING", "PlaceThing")', '("thing", "id")', '("x", "point.0")', '("SetThings", "list", "things")', '("SetThings", "pair.low", "pair.1")']
    rows += ['("PlaceTHING", "tap", "port")', '("PlaceTHING", "frame.mode", "place.1")', '("PlaceTHING", "frame.size", "size")']
    for row in rows:
        assert row in files[NAMES], (row, files[NAMES])
    assert "unknown" not in files[NAMES], files[NAMES]

    cases = [
        ("Pair = ", "Pear = ", "routines.SetThings.request.pair: no rule says its `type`, which is `Pair`"),
        ('text = "Name"', 'texts = "Name"', "request.key: it needs a `codec`"),
        ('name = "mode", ', "", "reply_fields.unknown_44: it needs a `name`"),
        ('["a", "b"]', '["a"]', "it is 2 numbers"),
        ('name = "things"', 'name = "list"', "list.name: that is what it would be anyway"),
        ('name = "things"', 'nmae = "things"', "list.nmae: there is no such setting"),
        ("names = {", 'names = { flavor = "taste", ', "nothing needs these settings, so remove them: names.flavor"),
        ('["String", "Vec"]', '["String", "Vec", "Map"]', "nothing needs these settings, so remove them: not.Copy.Map"),
        ('"Point", "ThingId"', '"Point", "Line", "ThingId"', "nothing needs these settings, so remove them: use.sugarplum_models.Line"),
        ('"Point", "ThingId"', '"ThingId"', "use: no module has Point"),
        ('"ListThings"]', '"ListThings", "Gone"]', "the definitions have no routine Gone"),
        ('"ListThings"]', '"ListThings", "GetThing"]', "GetThing is in both"),
        ('"group/part" = "page", ', "", "book.GetThing: group/part has no page"),
        ('SetThings = "other"', 'SetThings = "page"', "book.SetThings: group/part has that page"),
        ("[routines.GetThing.reply_fields]", "[routines.Gone]\nby_hand = 'so'\n[routines.GetThing.reply_fields]", "remove them: routines.Gone.by_hand"),
        ("[routines.CountThings]", "[routines.CountThings]\nby_hand = true", "CountThings.by_hand: it has to say why"),
        ('"it has a list"', '""', "ListThings.reply_by_hand: it has to say why"),
        ('"it has a list"', '"it has a list"\nreply = "ListThingsReply"', "ListThings.reply: that is what it would be anyway"),
        ('"WordsReply<Self, 1>"', '"Counted"', "CountThings.reply: a type that is written by hand needs a `reply_by_hand`"),
        ('"WordsReply<Self, 1>"', '"WordsReply<Self, 1>"\nreply_by_hand = "so"', "and one that routines share can't have it"),
        ('tap = { name = "port"', 'tap = { constant = "NULL", name = "port"', "remove them: routines.PlaceTHING.request.tap.constant"),
        ('size" = { ', 'size" = { constant = "NULL", ', "remove them: routines.PlaceTHING.request.frame.size.constant"),
        ('list = { name', 'list = { split = true, name', "SetThings.request.list.split: `ThingId` is no structure"),
        ('old = { constant', 'new = { constant', "PlaceTHING.reply: the ports with a `constant` have to be the first"),
        ('each = ["i32", "Mode"]', 'each = ["i32"]', "joined.place: frame.left, frame.mode of PlaceTHING are not of the types in `each`"),
        ("[routines.CountThings]", '[routines.HasThing]\nreply = "bool"\n[routines.CountThings]', "HasThing.reply: that is what it would be anyway"),
        ('names = ["a", "b"]', 'name = "a", names = ["a", "b"]', "unknown_80: it can't have both"),
        ('fields = ["x", "y"], ', "fields = [], ", "joined.point: it needs `fields`"),
        ('type = "Point", ', "", "joined.point: it needs `type`"),
        ('type = "Point", ', 'type = "Point", codec = "Name", ', "joined.point.codec: there is no such setting"),
        ('each = "i32"', 'each = "f32"', "joined.point: x, y of GetThing are not of the types in `each`"),
        ('3 = "THREE", ', "", "events.names: field 3 has no name"),
        ('9 = "TYPE" }', '9 = "TYPE", 10 = "TEN" }', "nothing needs these settings, so remove them: events.names.10"),
        ('Mouse = "mouse events"', "", "field 3 doesn't say which events have it, and neither does 'Mouse'"),
        ('"note:mode" = "modes.html"', '"note:mood" = "modes.html"', "topics: no page of the book is about note:mode"),
        ('"State", "Frame"]', '"State"]', "types.Frame: no type of ours is that"),
        ('"State", "Frame"]', '"State", "Frame", "Gone"]', "nothing needs these settings, so remove them: only_in_book.Gone"),
        ('"State", "Frame"]', '"State", "Frame", "ThingId", "Mode"]', "nothing needs these settings, so remove them: book.Mode, formats.Mode"),
        ('formats = { Mode = "WireMode", ', "formats = { ", "formats.Mode: no type of ours is that"),
        (', Mode = "formats/modes"', "", "book.Mode: the format has no page"),
        ("[events]", '[unsaid]\n"types.Mode.summary" = "It is short."\n[events]', "remove them: unsaid.types.Mode.summary"),
        ("[events]", '[calls]\nGoneCall = { crates = ["gone"], group = "Gone", about = "routine" }\n[events]', "calls.GoneCall: no subject is in gone"),
        ("[events]", '[calls]\nGroupCall = { crates = ["group"], about = "routine" }\n[events]', "calls.GroupCall: it needs `crates`, `group` and `about`"),
        ("groups = {", "group = {", "events.group: there is no such setting"),
        ("[events]", "[shared.Pair]\ngone = 'top'\n[events]", "nothing needs these settings, so remove them: shared.Pair.gone"),
        (', doc = "A place."', "", "joined.point: the fields of GetThing have different texts"),
    ]
    counts = samples.EXPORT[samples.EXPORT.index('"count_of": "list"') : samples.EXPORT.index('"count_of": "more"}') + 19]
    changed_exports = [
        ('"format": 6', '"format": 3', "an export of format 3"),
        ('"times": 2, "big_endian": true, ', '"times": 2, ', "field 7 of an event is of a type that no recorded one has"),
        ('"apple": "kOn", ', '"apple": "kOn", "note": "Lost.", ', "the definitions have types.Mode.values.0.note, and nothing here knows what to do with a `note` there"),
        ('"facts": [{"text": "It is short."', '"facts": [{"when": "Now.", "text": "It is short."', "the definitions have formats.Mode.facts.0.when, and nothing"),
        ('"id": 7, ', '"id": 7, "color": 1, ', "the definitions have routines.ListThings.color, and nothing"),
        ('"y": 2, ', "", "GetThing.reply.y: the example one [Mode] has no value for it"),
        ('"meaning": "None. It is `0`."', '"meaning": "None"', "types.EventType: the meaning of 0 is no sentence"),
        ('"name": "GONE"', '"name": null', "types.EventType: 20 has no name"),
        (', {"name": "frame", "type": "Frame", "evidence": "run", "seen": {"values": [[[1, 2, 3], 4]]}}, {"name": "state", "type": "State"},\n   {"name": "one", "type": "u32"}, {"name": "two", "type": "u32"}', "", "PlaceTHING: `request!` can't declare ports without a body"),
        ('"key_offset", "type": "u32"', '"spare", "type": "u32"', "SetThings.request.spare: there is no rule for a field that is ignored"),
        ('"name": "new"', '"name": "tap"', "routines.PlaceTHING: `tap` is both `port` and `tap` in Rust"),
        ('"size": 48', '"size": [48, 60]', "`reply!` can't declare its reply"),
        ('"count_of": "list"', '"max": 3', "SetThings.request.list: no field has its count"),
        ('"count_of": "more"', '"count_of": "list"', "SetThings.request.more: no field has its count"),
        ('"max": 128', '"max": 1024', "SetThings.request.key: it needs a `codec`"),
        (counts, counts.replace('"count_of": "list"', "-").replace('"count_of": "more"', '"count_of": "list"').replace("-", '"count_of": "more"'), "SetThings.request: the descriptors are in another order"),
    ]
    for old, new, message in cases + changed_exports:
        try:
            if (old, new, message) in cases:
                run(old, new)
            else:
                assert old in samples.EXPORT, old
                run(export=samples.EXPORT.replace(old, new, 1))
        except Problem as problem:
            assert message in str(problem), (message, str(problem))
        else:
            raise AssertionError(f"no problem with {new!r} for {old!r}")

    # Another type than `u8`, or one that is not understood, is no yes or no.
    for old, new in [('"there", "type": "u8"', '"there", "type": "Mode"'), ('"meaning": "1 if it is."', '"unknown": "1 or 0."')]:
        assert "HasThing = 3 -> HasThingReply" in run(export=samples.EXPORT.replace(old, new, 1))[f"{folder}/requests/generated.rs"], new
    # Bytes have no type to name, and a message that is written by hand is not generated.
    of_bytes = run(export=samples.EXPORT.replace('"all", "type": "ThingId", "in": "memory", "list": true', '"all", "type": "bytes", "in": "memory"', 1))
    assert "`all`: the things. *(recorded)* At 32, the\n    ///   descriptor of memory. `count` at" in of_bytes[f"{folder}/requests/generated.rs"]
    # Of an enum, only the values that the text names.
    named = run(export=samples.EXPORT.replace('"type": "State"', '"type": "State", "meaning": "`ON` now."', 1))
    assert "/// `ON` now. *(recorded)* 1 is `ON`.\n" in named[f"{folder}/requests/generated.rs"]
    assert "for `both.1` 3" in run('type = "[u32; 2]"', 'type = "Place"')[f"{folder}/requests/generated.rs"]
    assert uncapitalized("Mission Control has it.") == "Mission Control has it."

    # A part of the definitions that no documentation shows is only fine with a reason. That another place has the same words does
    # not count for it, and neither does the same evidence.
    class NoSecondFact(Generator):
        def ending(self, definition, crate, names):
            for lines in super().ending(definition, crate, names):
                yield lines[:1] if "stays" in lines[0] else lines

    class NoEvidence(Generator):
        def meaning(self, field, crate, names):
            return self.meaning_alone(field, crate, names)

    class NoSeen(Generator):
        def layout_of(self, field, message, crate, names, ours=None):
            return super().layout_of({key: value for key, value in field.items() if key != "seen"}, message, crate, names, ours)

    fact = '{"text": "The `thing` stays. See [the notes](note:things).", "evidence": "binary"}'
    twice = samples.EXPORT.replace(fact, f"{fact}, {fact}", 1)
    lost = '"routines.GetThing.facts.1.text" = "{0}"\n"routines.GetThing.facts.1.evidence" = "It goes with the text."'
    for kind, export, reason, message in (
        (Generator, twice, None, None),
        (NoSecondFact, twice, None, "these parts of the definitions: routines.GetThing.facts.1.text, routines.GetThing.facts.1.evidence"),
        (NoSecondFact, twice, "Not for us.", None),
        (NoSecondFact, twice, "", "unsaid.routines.GetThing.facts.1.text: it has to say why"),
        (NoEvidence, samples.EXPORT, None, "types.Pair.fields.0.evidence, types.Pair.fields.1.evidence"),
        (NoSeen, samples.EXPORT, None, "these parts of the definitions: routines.GetThing.request.fields.0.seen.values, "),
    ):
        try:
            run("[events]", "[events]" if reason is None else f"[unsaid]\n{lost.format(reason)}\n[events]", export, kind)
            assert message is None, f"{kind.__name__} has no problem"
        except Problem as problem:
            assert message and message in str(problem), str(problem)
    # The enums that decode the requests: those of the crates that a setting names are a group of `Call`, which has all others.
    assert "    Call -> CallReply {\n        GetThing,\n        SetThings,\n        HasThing,\n" in files[CALL] and "groups {\n    }" in files[CALL], files[CALL]
    calls = '[calls]\nGroupCall = { crates = ["group"], group = "Group", about = "routine" }\n[events]'
    grouped_calls = run("[events]", calls)
    assert "    /// A decoded routine.\n    GroupCall -> GroupReply {\n        GetThing,\n" in grouped_calls[f"{CRATES}/group/src/generated.rs"], grouped_calls[f"{CRATES}/group/src/generated.rs"]
    assert "Call -> CallReply {\n    }" in grouped_calls[CALL] and "\n        Group(GroupCall -> GroupReply),\n" in grouped_calls[CALL], grouped_calls[CALL]
    # The example is in the documentation of the request, and has Rust's names for a reply that is written by hand too.
    vector = '"vectors": [{"title": "One list", "from": "recorded", "recording": "one-1", "request_values": {}, "reply_values": {"things": 5}}], "reply": {"size": [40, 80]'
    listed = run('reply_by_hand = "it has a list"', 'reply_by_hand = "it has a list"\nreply_fields = { things = { name = "items" } }', samples.EXPORT.replace('"reply": {"size": [40, 80]', vector, 1))
    assert "- Reply: `items` = `5`." in listed[f"{folder}/generated/ListThings.txt"], listed[f"{folder}/generated/ListThings.txt"]
    assert "\n- `items`: the things." in listed[f"{folder}/generated/ListThingsReply.txt"], listed[f"{folder}/generated/ListThingsReply.txt"]
    # A type or a format has Rust's names of its fields too, also in its example.
    assert "- `top`: the high." in run("[events]", "[shared.Pair]\nhigh = 'top'\n[events]")["crates/models/src/generated/Two.txt"]
    # Fields that are one in Rust and that we know in another way each say so.
    alone = "// - `one`: the one. *(recorded)* At 44, a `u32`.\n        /// - `two`: the one. *(run)* At 48, a `u32`.\n"
    apart = '{"name": "one", "type": "u32", "meaning": "The one."}, {"name": "two", "type": "u32", "meaning": "The one.", "evidence": "run"}'
    apart = samples.EXPORT.replace('{"name": "one", "type": "u32"}, {"name": "two", "type": "u32"}', apart, 1)
    assert f"/// The one.\n        ///\n        /{alone}" in run('type = "[u32; 2]", doc = "Two."', 'type = "[u32; 2]"', apart)[f"{folder}/requests/generated.rs"]

    protocol_files.self_test()
    protocol_table.self_test()
    print("self-test ok", file=sys.stderr)


def main():
    root = Path(__file__).resolve().parent.parent
    match sys.argv[1:]:
        case ["--self-test"]:
            return self_test()
        case ["--check"] | ["--crate", _, _] | ["--all", _] | ["--all", _, "--format"]:
            mode, *arguments = sys.argv[1:]
        case _:
            sys.exit(__doc__)
    try:
        files = generate(root, load(), tomllib.loads((root / SETTINGS).read_text()), is_complete=mode == "--check")
    except Problem as problem:
        sys.exit(f"generate-protocol: {problem}")
    if mode == "--crate":
        crate, out = arguments
        protocol_files.clear(Path(out))
        protocol_files.write(protocol_files.of_crate(crate, files), Path(out))
        return 0
    if mode == "--all":
        out, *is_for_reader = arguments
        protocol_files.write(files, Path(out))
        if is_for_reader:
            protocol_files.rustfmt(Path(out), files, tomllib.loads((root / "Cargo.toml").read_text())["workspace"]["package"]["edition"])
        return 0
    wrong = [*protocol_files.not_included(root, files), *protocol_files.committed(root)]
    for line in wrong:
        print(line)
    print(f"{len(files)} generated files, {len(wrong)} wrong", file=sys.stderr)
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
