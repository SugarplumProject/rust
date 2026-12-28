#!/usr/bin/env python3
"""Write the `request!` and `reply!` declarations of the sugarplum-skylight-protocol crates from the definitions of the
messages in the skylight-protocol repository.

Run in the development shell: python3 scripts/generate-protocol.py --crate CRATE OUT | --all OUT [--format] | --check | --self-test
  --crate  is what the build script of a crate runs, with its folder, such as `crates/skylight-protocol/window`. The crate
           includes what this writes to OUT.
  --all    writes the files of every crate to OUT, each where it would be in the repository; --format formats them for a reader.
  --check  writes nothing. It fails if nothing needs a setting, if no source file includes a generated file, or if Git has one.
The definitions are the JSON file that SUGARPLUM_HARNESS_MIG_DEFINITIONS names. What they don't say, because it is only
about Rust, is in crates/skylight-protocol/generate.toml. It covers the groups that are listed there. This writes a
`generated.rs` for the requests and one for the replies of each subject, one with the names that Rust gives to fields, for the
tests in meta/tests/definitions/, one with the table of all routines, and those with the constants of `FieldId` and
`EventType`. A message, field or type that no setting covers is an
error, and so is a routine in the `calls!` of such a group that no subject has.
"""

import json
import os
import re
import sys
import tempfile
import tomllib
from pathlib import Path

import protocol_files
import protocol_table
from protocol_text import TOKEN, comment, condition, known, marked, sentence, uncapitalized

VARIABLE = "SUGARPLUM_HARNESS_MIG_DEFINITIONS"
FORMAT = 6  # The version of the export that this reads.
CRATES = "crates/skylight-protocol"
SETTINGS = f"{CRATES}/generate.toml"
NAMES = f"{CRATES}/meta/tests/definitions/names/generated.rs"
TABLE = f"{CRATES}/base/src/table/generated.rs"
EVENT_FIELDS = f"{CRATES}/connection/src/event_stream/generated.rs"
EVENT_SHAPES = f"{CRATES}/connection/src/event_stream/shapes/generated.rs"
EVENT_TYPES = "crates/models/src/input/generated.rs"
BASE = "sugarplum_skylight_protocol_base"
BOOK = "https://sugarplumproject.github.io/macos-internals/reference"
HEADER = "// scripts/generate-protocol.py writes this from the definitions of the messages, when the crate is built."
NUMBER_WORDS = {1: "one", 2: "two", 8: "eight"}
NUMBERS = ("u8", "u16", "u32", "i32", "f32", "u64", "i64", "f64")
BUILT_IN = {*NUMBERS, "bool", "Self", "String", "Vec"}
HANDLE = "sugarplum_models::PortHandle"
NAME_MAX = 128  # The most bytes of a text that the codec `Name` takes.
SETTING_KEYS = {"subjects", "book", "use", "types", "codecs", "names", "joined", "not", "events", "routines"}
ROUTINE_KEYS = {"name", "by_hand", "reply", "reply_by_hand", "doc", "request", "joined", "reply_fields"}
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


class Generator:
    def __init__(self, export, settings):
        if export.get("format") != FORMAT:
            raise Problem(f"{VARIABLE} names an export of format {export.get('format')}, and this reads format {FORMAT}")
        self.routines, self.types, self.formats = export["routines"], export["types"], export["formats"]
        self.settings = settings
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
        own = "sugarplum_models" if crate == "models" else f"sugarplum_skylight_protocol_{crate.replace('-', '_')}"
        return re.sub(rf"^{own}\b", "crate", module) + f"::{name}"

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

    # --- Texts ---

    def text(self, text, crate, fields):
        """A text of the definitions for rustdoc: links to our types where we have them, and Rust's names of the fields."""

        def replace(match):
            code, words, name = match.groups()
            if code:
                return f"`{fields.get(code, code)}`"
            if words:
                return words
            if self.subjects.get(name, "").partition("/")[0] == crate:
                return f"[`{self.rust_name(name)}`](crate::{self.rust_name(name)})"
            if name in self.types:
                kind = self.settings.peek("types").get(name, name).partition("<")[0]
                if kind in self.modules:
                    return f"[`{kind}`]({self.path(kind, crate)})"
            return f"`{name}`"

        return TOKEN.sub(replace, text)

    def field_text(self, field, is_marked=None):
        """What is said about a field. `is_marked` puts the evidence behind it, and `None` only says what is inferred."""
        if "unknown" in field:
            said = f"Not understood: {uncapitalized(field['unknown'])}" if field["unknown"] else "Not understood."
        else:
            said = field.get("meaning") or sentence(field["name"], field["type"])
        if is_marked is not None:
            return known(said, field["evidence"]) if is_marked else said
        said = marked(said, field.get("evidence") == "inferred" and field.get("unknown") != "")
        return f"{said} {field['note']}" if "note" in field else said

    # --- Fields ---

    def fields(self, routine, way):
        """The ports of a message: name, right, constant and text. And the fields of its body in the order of the wire: name,
        type, codec and text. A list, a text or memory is where its count is."""
        where = ("routines", routine, "request" if way == "request" else "reply_fields")
        message = self.routines[routine][way]["fields"]
        by_name = {field["name"]: field for field in message}
        texts = {f"{field['name']}_offset" for field in message if field.get("wire") == "text"}
        ports, body, counted = [], [], []
        for field in message:
            held = next((field[key] for key in ("size_of", "length_of", "count_of") if key in field), None)
            if field.get("in") == "port":
                ports.append(self.port(routine, (*where, field["name"]), field))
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
        return ports, self.in_rust(routine, where, body)

    def in_rust(self, routine, where, body):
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
                    texts = {self.field_text(field) for field in joined}
                    if len(texts) > 1 and "doc" not in rule:
                        raise Problem(f"{setting}: the fields of {routine} have different texts, so it needs a `doc`")
                    text = marked(rule["doc"], any(field.get("evidence") == "inferred" for field in joined)) if "doc" in rule else texts.pop()
                    result.append((name, rule["type"], "", text))
                    if path[0] == "joined":
                        self.joined_anywhere.add(name)
                    for at, part in enumerate(parts):
                        if not part.startswith("unknown_"):
                            self.call(routine, part, f"{name}.{at}", is_own=path[0] == "routines")
                    if rule["type"].startswith("["):
                        self.arrays.add((routine, name))
                    body = body[len(parts) :]
                    break
            else:
                result += self.one(routine, (*where, body[0]["name"]), body[0])
                body = body[1:]
        return result

    def split(self, where, field):
        """The fields of a structure that Rust has no type for, or the field itself."""
        path = (*where, field["name"], "split")
        if self.settings.peek(*path) is not True:
            return [field]
        self.settings.get(*path)
        if not (members := self.types.get(field["type"], {}).get("fields")):
            raise Problem(f"{'.'.join(path)}: `{field['type']}` is no structure")
        return [{**member, "name": f"{field['name']}.{member['name']}"} for member in members]

    def port(self, routine, where, field):
        """The name, right, constant and text of a port. Only one in a reply can be a constant."""
        theirs, text = field["name"], self.field_text(field)
        name = self.settings.get(*where, "name")
        self.call(routine, theirs, name or theirs, is_own=name is not None)
        if doc := self.settings.get(*where, "doc"):
            text = f"{text} {doc}"
        right = "".join(word.capitalize() for word in field["right"].split("_"))
        constant = self.settings.get(*where, "constant") if where[2] == "reply_fields" else None
        return name or theirs, right, constant, text

    def one(self, routine, where, field):
        """One field of a definition, which is several in Rust if it has `names`."""
        own = {key: self.settings.get(*where, key) for key in self.settings.peek(*where) if key in FIELD_KEYS}
        theirs, text, setting = field["name"], self.field_text(field), ".".join(where)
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
        if not theirs.startswith("unknown_"):
            self.call(routine, theirs, name, is_own="name" in own)
            for at, member in enumerate(self.types.get(field["type"], {}).get("fields", [])):
                self.call(routine, f"{theirs}.{member['name']}", f"{name}.{at}")
        if kind in NUMBERS:
            text += self.values(field["type"], text)
        text = f"{text} {own['doc']}" if "doc" in own else text
        return [(each, kind, codec, text) for each in names]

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
            for field in (self.routines[name][way] or {"fields": []})["fields"]:
                theirs = field["name"]
                found[theirs] = self.settings.peek("names").get(theirs) or theirs
                found[theirs] = self.renamed.get((name, theirs), found[theirs])
                whole, _, at = found[theirs].rpartition(".")
                if (name, whole) in self.arrays:
                    found[theirs] = f"{whole}[{at}]"
        return found

    def held(self, name, reply, crate, names):
        """What a reply holds whose type does not say it, because many routines share it."""
        fields = self.routines[name]["reply"]["fields"]
        said = [(names[field["name"]], self.text(self.field_text(field), crate, names)) for field in fields]
        if reply != "ArrayReply<Self>":
            return ", " + " ".join(f"`{field}`: {uncapitalized(text)}" for field, text in said)
        memory, count = fields
        unit = "items" if "count_of" in count else "bytes"
        told = f", `{said[0][0]}`: {uncapitalized(said[0][1])}"
        if memory["type"] == "bytes":
            return f"{told} The count is of {unit}."
        kind = (self.settings.get("types", memory["type"]) or memory["type"]).partition("<")[0]
        kind = f"{'an array of' if memory.get('list') else 'a'} [`{kind}`]({self.path(kind, crate)})"
        return f"{told} It is {kind}, and the count is of {unit}."

    def book(self, name):
        """The link to a routine's entry: its page is that of its subject, unless it has one of its own."""
        subject = self.subjects[name]
        usual, own = self.settings.peek("book").get(subject), self.settings.get("book", name)
        if usual is None or usual == own:
            raise Problem(f"book.{name}: {subject} has {'no page' if usual is None else 'that page'}")
        page = own or self.settings.get("book", subject)
        return f"In the book: [{name}]({BOOK}/{page}.html#{name.lower()})."

    def declared(self, fields, crate, names, indent):
        """The lines of the fields between two braces."""
        lines = []
        for name, kind, codec, text in fields:
            lines += comment(self.text(text, crate, names), indent)
            lines.append(f"{' ' * indent}{name}: {kind}{f' as {codec}' if codec else ''},")
        return lines

    def declared_ports(self, ports, crate, names):
        lines = ["    ports {"]
        for name, right, _, text in ports:
            lines += [*comment(self.text(text, crate, names), 8), f"        {name}: {right},"]
        return [*lines, "    }"]

    def request(self, name, crate):
        """The declaration of a request, and the paths that it needs."""
        routine = self.routines[name]
        ports, body = self.messages[name, "request"]
        if ports and not body:
            raise Problem(f"{name}: `request!` can't declare ports without a body")
        reply, _ = self.reply_type(name)
        said, imports = {"()": "a status" if routine["reply"] else "none", "bool": "a boolean"}.get(reply), set()
        if said is None:
            reply_name = reply.partition("<")[0]
            path = self.path(reply_name, crate) if reply_name in self.modules else f"crate::{reply_name}"
            said, imports = f"[`{reply_name}`]({path})", {path}
        names = self.rust_names(name)
        is_shared = reply == "bool" or "<Self" in reply
        said += self.held(name, reply, crate, names) if is_shared else ""
        summary = marked(self.text(routine["summary"], crate, names), routine.get("summary_evidence") == "inferred")
        lines = [*comment(f"`{name}` ({routine['id']}): {uncapitalized(summary, is_summary=True)}", 4), "    ///"]
        if errors := [f"{error['code']} {condition(self.text(error['when'], crate, names))}" for error in routine["errors"]]:
            said += {"none": ". A client that asks for one gets a status", "a status": ""}.get(said, " Or a status" if is_shared else ", or a status")
            said += f": {errors[0]}" if len(errors) == 1 else ":"
        lines += comment(f"- **Reply:** {said}{'' if errors or is_shared else '.'}", 4, rest="  ")
        for error in errors if len(errors) > 1 else []:
            lines += comment(f"- {error}", 4, first="  ", rest="    ")
        lines.append("    ///")
        lines += comment(self.book(name), 4)
        if doc := self.settings.get("routines", name, "doc"):
            lines += ["    ///", *comment(doc, 4)]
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
        held = [f"`{field[0]}`" for field in [*ports, *body]]
        held = " and ".join(filter(None, [", ".join(held[:-1]), held[-1]]))
        size = f"{message['size']} bytes: a status of 0, then the fields."
        if ports:
            size = f"{message['size']} bytes, complex: the port{'s' if len(ports) > 1 else ''}{', then the other fields without a status' if body else ''}."
        lines = comment(f"The reply to [`{rust}`](crate::{rust}): {held}.", 4)
        lines += ["    ///", *comment(f"- **Layout:** {size}", 4, rest="  ")]
        for port, _, constant, text in fixed:
            always = f"Our server always sends [`PortHandle::{constant}`]({HANDLE}::{constant})."
            lines += ["    ///", *comment(f"`{port}`: {uncapitalized(self.text(text, crate, names))} {always}", 4)]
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
        text = self.text(self.field_text(field, is_marked=not values), crate, {})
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
            # After the first sentence, which says what the type is.
            text = re.sub(r"\.(?= |$)", lambda _: f" (`{value['apple']}`).", text, count=1) if "apple" in value else text
            lines += [*comment(known(text, value["evidence"]), 4), f"    pub const {value['name']}: Self = Self({value['value']});"]
        # `pub` as in `event_constants`.
        return "\n".join([HEADER, "", "pub use super::EventType;", "", *lines, "}", ""])

    # --- Files ---

    def files(self, is_complete=True):
        """The generated files: path -> text. Without `is_complete` a setting may be left over."""
        for subject, names in self.settings.peek("subjects").items():
            for name in names:
                self.settings.item(name, "subjects", subject)
                if not self.settings.get("routines", name, "by_hand"):
                    self.messages[name, "request"] = self.fields(name, "request")
                if self.reply_type(name)[1]:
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
        result[NAMES] = self.names_for_the_tests()
        result[TABLE] = protocol_table.routine_table(self.table, HEADER, Problem)
        result |= {EVENT_FIELDS: self.event_constants(), EVENT_SHAPES: self.event_shapes(), EVENT_TYPES: self.event_types()}
        if is_complete and (unused := self.settings.unused()):
            raise Problem("nothing needs these settings, so remove them: " + ", ".join(unused))
        return result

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


def paragraphs(items, indent):
    """The lines of a comment of several paragraphs. A paragraph is a text, or the items of a list."""
    lines = []
    for item in items:
        lines += [f"{' ' * indent}///"] if lines else []
        for text in item:
            lines += comment(text, indent, rest="  " if text.startswith("- ") else "")
    return lines


def grouped(paths):
    """The `use` lines for these paths, one for each module."""
    modules = {}
    for path in sorted(paths):
        module, _, name = path.rpartition("::")
        modules.setdefault(module, []).append(name)
    return "\n".join(f"use {module}::{{{', '.join(names)}}};" for module, names in modules.items())


def unlisted(root, settings):
    """The routines in the `calls!` of the crates with a subject that no subject has."""
    subjects, missing = settings["subjects"], []
    listed = {settings.get("routines", {}).get(name, {}).get("name", name) for names in subjects.values() for name in names}
    for crate in sorted({subject.partition("/")[0] for subject in subjects}):
        for path in sorted((root / CRATES / crate / "src").rglob("*.rs")):
            for calls in re.findall(r"^calls! \{(.*?)^\}", path.read_text(), re.M | re.S):
                missing += [name for name in re.findall(r"^\s*\w+\((\w+)\),", calls, re.M) if name not in listed]
    return missing


def generate(root, export, settings, is_complete=True):
    if missing := unlisted(root, settings):
        raise Problem(f"subjects: a `calls!` has {', '.join(missing)}, and no subject does")
    return Generator(export, Settings(settings)).files(is_complete)


def load():
    name = os.environ.get(VARIABLE)
    if not name:
        raise Problem(f"{VARIABLE} is not set. Run this in the development shell (`nix develop`), which sets it.")
    try:
        return json.loads(Path(name).read_text())
    except (OSError, ValueError) as error:
        raise Problem(f"{VARIABLE}: can't read {name}: {error}") from error


SAMPLE_EXPORT = """{"format": 6, "table": [],
"formats": {"Event": {"panels": [
 {"title": "Every event", "fields": [{"name": "format", "at": 0, "type": "u32", "evidence": "mac"}]},
 {"title": "Mouse", "fields": [
  {"name": "type", "key": 9, "type": "EventType", "wire": "u32", "meaning": "See [EventType] and [ThingId].", "evidence": "mac"},
  {"name": "unknown_3", "key": 3, "type": "i32", "wire": "i32", "times": 15, "unknown": "", "evidence": "mac", "seen": "0 or 1", "note": "Apple calls it `it`."}]},
 {"title": "Others", "fields": [
  {"name": "text", "key": 5, "type": "u32", "wire": "u32", "list": true, "events": "key, scroll", "meaning": "Text.", "evidence": "inferred"},
  {"name": "blob", "key": 6, "type": "bytes", "events": "posted events", "meaning": "Bytes.", "evidence": "binary"},
  {"name": "place", "key": 7, "type": "f32", "wire": "f32", "times": 2, "big_endian": true, "events": "types 1 and 2", "meaning": "Where.", "evidence": "run"},
  {"name": "phase", "key": 8, "type": "u64", "wire": "u64", "events": "all", "evidence": "public", "seen": "0",
   "values": [{"value": 0, "meaning": "No phase.", "evidence": "mac"}, {"value": 1, "meaning": "Began.", "evidence": "public"}]}]}]}},
"types": {"EventType": {"kind": "enum", "wire": "u32", "values": [{"value": 0, "name": "NULL", "apple": "kNull", "meaning": "None.", "evidence": "public"},
  {"value": 20, "name": "GONE", "meaning": "Gone.", "evidence": "mac"}]},
 "ThingId": {}, "Mode": {}, "State": {"kind": "enum", "values": [{"value": 1, "name": "ON"}, {"value": 2, "name": "OFF"}, {"value": 3, "name": null}]},
 "Frame": {"fields": [{"name": "left", "type": "i32"}, {"name": "mode", "type": "Mode"}, {"name": "size", "type": "u32"}]},
 "Pair": {"fields": [{"name": "high"}, {"name": "low"}]}},
"routines": {
 "GetThing": {"id": 1, "summary": "Gets a thing and its `color`, as [SetThings] and [CopyOther] do.", "summary_evidence": "inferred",
  "errors": [{"code": 1000, "when": "`thing` is no [ThingId]."}, {"code": 1001, "when": "Dock has it."}],
  "request": {"fields": [{"name": "thing", "type": "ThingId", "wire": "u32"}]},
  "reply": {"size": 48, "fields": [{"name": "x", "type": "i32", "meaning": "Across."}, {"name": "y", "type": "i32", "meaning": "Down.", "evidence": "inferred"},
   {"name": "color", "type": "Mode", "meaning": "Probably its color.", "evidence": "inferred"},
   {"name": "unknown_44", "type": "Mode", "unknown": "A [mode](note:mode)."}]}},
 "SetThings": {"id": 2, "summary": "Sets things.", "errors": [{"code": 1002, "when": "There are none."}], "reply": null,
  "request": {"fields": [{"name": "list", "type": "ThingId", "in": "memory", "list": true}, {"name": "pair", "type": "Pair"},
   {"name": "key_offset", "type": "u32", "ignored": "Not read."}, {"name": "key_length", "type": "u32", "length_of": "key"},
   {"name": "key", "type": "str", "wire": "text", "max": 128, "meaning": "Which."}, {"name": "count", "type": "u32", "count_of": "list"},
   {"name": "more", "type": "ThingId", "in": "memory", "list": true}, {"name": "more_count", "type": "u32", "count_of": "more"},
   {"name": "unknown_80", "type": "u32", "times": 2, "unknown": ""}]}},
 "HasThing": {"id": 3, "summary": "Asks for a thing.", "errors": [{"code": 1000, "when": "There is none."}], "request": {"fields": []},
  "reply": {"size": 40, "fields": [{"name": "there", "type": "u8", "wire": "u8", "meaning": "1 if it is.", "evidence": "inferred"}]}},
 "CopyThings": {"id": 4, "summary": "Lists things.", "errors": [], "request": {"fields": []}, "reply": {"size": 60, "fields": [
  {"name": "all", "type": "ThingId", "in": "memory", "list": true, "meaning": "The things."}, {"name": "count", "type": "u32", "count_of": "all"}]}},
 "CountThings": {"id": 5, "summary": "Counts things.", "errors": [], "request": {"fields": []},
  "reply": {"size": 40, "fields": [{"name": "count", "type": "u32", "wire": "u32", "meaning": "Finder has 0."}]}},
 "PlaceTHING": {"id": 6, "summary": "Places a thing.", "errors": [{"code": 1000, "when": "Not known."}, {"code": 1001, "when": "For `two` 3: it is taken."}],
  "request": {"fields": [{"name": "tap", "type": "port", "in": "port", "right": "MOVE_SEND", "meaning": "Where to."}, {"name": "frame", "type": "Frame"}, {"name": "state", "type": "State"},
   {"name": "one", "type": "u32"}, {"name": "two", "type": "u32"}]},
  "reply": {"size": 64, "fields": [{"name": "old", "type": "port", "in": "port", "right": "COPY_SEND", "meaning": "The old one."},
   {"name": "new", "type": "port", "in": "port", "right": "MOVE_SEND", "meaning": "The new one."}, {"name": "thing", "type": "ThingId"}]}},
 "ListThings": {"id": 7, "summary": "Lists [PlaceTHING]'s things.", "errors": [], "request": {"fields": []}, "reply": {"size": [40, 80], "fields": [{"name": "things", "type": "ThingId"}]}},
 "CopyOther": {}
}}"""
SAMPLE_SETTINGS = """subjects = { "group/part" = ["GetThing", "SetThings", "HasThing", "CopyThings", "CountThings", "PlaceTHING", "ListThings"] }
book = { "group/part" = "page", SetThings = "other" }
types = { Mode = "WireMode", Pair = "Two", State = "u32" }
codecs = { memory_list = "Outside", text = "Name" }
names = { thing = "id" }
joined = { point = { fields = ["x", "y"], each = "i32", type = "Point", doc = "A place." } }
[events]
names = { 3 = "THREE", 5 = "TEXT", 6 = "BLOB", 7 = "PLACE", 8 = "PHASE", 9 = "TYPE" }
groups = { Mouse = "mouse events" }
docs = { 6 = "Ours." }
[use]
sugarplum_models = ["ArrayReply", "Outside", "Name", "EventType", "Place", "Point", "ThingId", "Two", "WordsReply"]
sugarplum_skylight_protocol_group = ["WireMode"]
[not]
Copy = ["String", "Vec"]
Eq = ["Two"]
[routines.CountThings]
reply = "WordsReply<Self, 1>"
[routines.ListThings]
reply_by_hand = "it has a list"
[routines.PlaceTHING]
name = "PlaceThing"
joined = { place = { fields = ["frame.left", "frame.mode"], each = ["i32", "Mode"], type = "Place", doc = "Where it is." }, both = { fields = ["one", "two"], each = "u32", type = "[u32; 2]", doc = "Two." } }
request = { tap = { name = "port" }, frame = { split = true }, "frame.size" = { name = "size" } }
reply_fields = { old = { constant = "NULL" } }
[routines.GetThing.reply_fields]
color = { name = "hue" }
unknown_44 = { name = "mode", doc = "Ours." }
[routines.SetThings.request]
list = { name = "things" }
unknown_80 = { names = ["a", "b"] }
"""
SAMPLE_REQUESTS = """
request! {
    /// `GetThing` (1): gets a thing and its `hue`, as [`SetThings`](crate::SetThings) and `CopyOther` do (inferred).
    ///
    /// - **Reply:** [`GetThingReply`](crate::GetThingReply), or a status:
    ///   - 1000 if `id` is no [`ThingId`](sugarplum_models::ThingId).
    ///   - 1001 if Dock has it.
    ///
    /// In the book: [GetThing](https://sugarplumproject.github.io/macos-internals/reference/page.html#getthing).
    #[derive(Copy, Eq)]
    GetThing = 1 -> GetThingReply {
        /// The thing.
        id: ThingId,
    }
}

request! {
    /// `SetThings` (2): sets things.
    ///
    /// - **Reply:** none. A client that asks for one gets a status: 1002 if there are none.
    ///
    /// In the book: [SetThings](https://sugarplumproject.github.io/macos-internals/reference/other.html#setthings).
    SetThings = 2 -> () {
        /// The pair.
        pair: Two,
        /// Which.
        key: String as Name,
        /// The list, a thing.
        things: Vec<ThingId> as Outside,
        /// The more, a thing.
        more: Vec<ThingId> as Outside,
        /// Not understood.
        a: u32,
        /// Not understood.
        b: u32,
    }
}

request! {
    /// `HasThing` (3): asks for a thing.
    ///
    /// - **Reply:** a boolean, `there`: 1 if it is (inferred). Or a status: 1000 if there is none.
    ///
    /// In the book: [HasThing](https://sugarplumproject.github.io/macos-internals/reference/page.html#hasthing).
    HasThing = 3 -> bool
}

request! {
    /// `CopyThings` (4): lists things.
    ///
    /// - **Reply:** [`ArrayReply`](sugarplum_models::ArrayReply), `all`: the things. It is an array of
    ///   [`ThingId`](sugarplum_models::ThingId), and the count is of items.
    ///
    /// In the book: [CopyThings](https://sugarplumproject.github.io/macos-internals/reference/page.html#copythings).
    CopyThings = 4 -> ArrayReply<Self>
}

request! {
    /// `CountThings` (5): counts things.
    ///
    /// - **Reply:** [`WordsReply`](sugarplum_models::WordsReply), `count`: Finder has 0.
    ///
    /// In the book: [CountThings](https://sugarplumproject.github.io/macos-internals/reference/page.html#countthings).
    CountThings = 5 -> WordsReply<Self, 1>
}

request! {
    /// `PlaceTHING` (6): places a thing.
    ///
    /// - **Reply:** [`PlaceThingReply`](crate::PlaceThingReply), or a status:
    ///   - 1000 for a reason that is not known.
    ///   - 1001 for `both[1]` 3: it is taken.
    ///
    /// In the book: [PlaceTHING](https://sugarplumproject.github.io/macos-internals/reference/page.html#placething).
    #[derive(Copy, Eq)]
    PlaceThing = 6 -> PlaceThingReply
    ports {
        /// Where to.
        port: MoveSend,
    }
    body {
        /// Where it is.
        place: Place,
        /// The frame's size.
        size: u32,
        /// The state. 1 is `ON`, 2 is `OFF`. Others have no name.
        state: u32,
        /// Two.
        both: [u32; 2],
    }
}

request! {
    /// `ListThings` (7): lists [`PlaceThing`](crate::PlaceThing)'s things.
    ///
    /// - **Reply:** [`ListThingsReply`](crate::ListThingsReply).
    ///
    /// In the book: [ListThings](https://sugarplumproject.github.io/macos-internals/reference/page.html#listthings).
    ListThings = 7 -> ListThingsReply
}
"""
SAMPLE_REPLIES = """
reply! {
    /// The reply to [`GetThing`](crate::GetThing): `point`, `hue` and `mode`.
    ///
    /// - **Layout:** 48 bytes: a status of 0, then the fields.
    GetThingReply for GetThing, 48 bytes
    status body {
        /// A place (inferred).
        point: Point,
        /// Probably its color.
        hue: WireMode,
        /// Not understood: a mode. Ours.
        mode: WireMode,
    }
}

reply! {
    /// The reply to [`PlaceThing`](crate::PlaceThing): `old`, `new` and `id`.
    ///
    /// - **Layout:** 64 bytes, complex: the ports, then the other fields without a status.
    ///
    /// `old`: the old one. Our server always sends [`PortHandle::NULL`](sugarplum_models::PortHandle::NULL).
    PlaceThingReply for PlaceThing, 64 bytes
    fixed ports { NULL: CopySend }
    ports {
        /// The new one.
        new: MoveSend,
    }
    body {
        /// The thing.
        id: ThingId,
    }
}
"""
SAMPLE_EVENT_FIELDS = """
pub use super::FieldId;

impl FieldId {
    /// Not understood. *(recorded)*
    ///
    /// Field 3, 15 `i32`, in mouse events. Seen: 0 or 1. Apple calls it `it`.
    pub const THREE: Self = Self(3);
    /// Text. *(inferred)*
    ///
    /// Field 5, a list of `u32`, in key and scroll events.
    pub const TEXT: Self = Self(5);
    /// Bytes. *(binary)* Ours.
    ///
    /// Field 6, bytes, in posted events.
    pub const BLOB: Self = Self(6);
    /// Where. *(run)*
    ///
    /// Field 7, two `f32`, in events of types 1 and 2.
    pub const PLACE: Self = Self(7);
    /// The phase. Field 8, one `u64`, in every event.
    ///
    /// - 0: No phase. *(recorded)*
    /// - 1: Began. *(public)*
    ///
    /// Seen: 0.
    pub const PHASE: Self = Self(8);
    /// See [`EventType`](sugarplum_models::EventType) and [`ThingId`](sugarplum_models::ThingId). *(recorded)*
    ///
    /// Field 9, one [`EventType`](sugarplum_models::EventType) (`u32`), in mouse events.
    pub const TYPE: Self = Self(9);
}
"""
SAMPLE_EVENT_SHAPES = """
    (FieldId::THREE, Wire::Int, Some(15)),
    (FieldId::TEXT, Wire::Int, None),
    (FieldId::BLOB, Wire::Bytes, None),
    (FieldId::PLACE, Wire::Float, Some(2)),
    (FieldId::PHASE, Wire::Wide, Some(1)),
    (FieldId::TYPE, Wire::Int, Some(1)),
];
"""
SAMPLE_EVENT_TYPES = """
pub use super::EventType;

impl EventType {
    /// None (`kNull`). *(public)*
    pub const NULL: Self = Self(0);
    /// Gone. *(recorded)*
    pub const GONE: Self = Self(20);
}
"""


def self_test():
    def run(old="", new="", export=SAMPLE_EXPORT):
        assert old in SAMPLE_SETTINGS, old
        return Generator(json.loads(export), Settings(tomllib.loads(SAMPLE_SETTINGS.replace(old, new, 1)))).files()

    files, folder = run(), f"{CRATES}/group/src/part"
    assert set(files) == {f"{folder}/requests/generated.rs", f"{folder}/replies/generated.rs", NAMES, TABLE, EVENT_FIELDS, EVENT_SHAPES, EVENT_TYPES}, set(files)
    for name, expected in ((EVENT_FIELDS, SAMPLE_EVENT_FIELDS), (EVENT_SHAPES, SAMPLE_EVENT_SHAPES), (EVENT_TYPES, SAMPLE_EVENT_TYPES)):
        assert files[name].endswith(expected), files[name]
    for name, expected in (("requests", SAMPLE_REQUESTS), ("replies", SAMPLE_REPLIES)):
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
        ("groups = {", "group = {", "events.group: there is no such setting"),
        (', doc = "A place."', "", "joined.point: the fields of GetThing have different texts"),
    ]
    counts = SAMPLE_EXPORT[SAMPLE_EXPORT.index('"count_of": "list"}') : SAMPLE_EXPORT.index('"count_of": "more"}') + 19]
    changed_exports = [
        ('"format": 6', '"format": 3', "an export of format 3"),
        ('"big_endian": true, ', "", "field 7 of an event is of a type that no recorded one has"),
        ('"name": "GONE"', '"name": null', "types.EventType: 20 has no name"),
        (', {"name": "frame", "type": "Frame"}, {"name": "state", "type": "State"},\n   {"name": "one", "type": "u32"}, {"name": "two", "type": "u32"}', "", "PlaceTHING: `request!` can't declare ports without a body"),
        ('"key_offset", "type": "u32"', '"spare", "type": "u32"', "SetThings.request.spare: there is no rule for a field that is ignored"),
        ('"name": "new"', '"name": "tap"', "routines.PlaceTHING: `tap` is both `port` and `tap` in Rust"),
        ('"size": 48', '"size": [48, 60]', "`reply!` can't declare its reply"),
        ('"count_of": "list"', '"max": 3', "SetThings.request.list: no field has its count"),
        ('"count_of": "more"', '"count_of": "list"', "SetThings.request.more: no field has its count"),
        ('"max": 128', '"max": 1024', "SetThings.request.key: it needs a `codec`"),
        (counts, counts.replace('"list"}', '"-"}').replace('"more"}', '"list"}').replace('"-"}', '"more"}'), "SetThings.request: the descriptors are in another order"),
    ]
    for old, new, message in cases + changed_exports:
        try:
            if (old, new, message) in cases:
                run(old, new)
            else:
                assert old in SAMPLE_EXPORT, old
                run(export=SAMPLE_EXPORT.replace(old, new, 1))
        except Problem as problem:
            assert message in str(problem), (message, str(problem))
        else:
            raise AssertionError(f"no problem with {new!r} for {old!r}")

    # Another type than `u8`, or one that is not understood, is no yes or no.
    for old, new in [('"there", "type": "u8"', '"there", "type": "Mode"'), ('"meaning": "1 if it is."', '"unknown": "1 or 0."')]:
        assert "HasThing = 3 -> HasThingReply" in run(export=SAMPLE_EXPORT.replace(old, new, 1))[f"{folder}/requests/generated.rs"], new
    # Bytes have no type to name, and a message that is written by hand is not generated.
    of_bytes = run(export=SAMPLE_EXPORT.replace('"all", "type": "ThingId", "in": "memory", "list": true', '"all", "type": "bytes", "in": "memory"', 1))
    assert "`all`: the things. The count is of items.\n" in of_bytes[f"{folder}/requests/generated.rs"]
    assert "ListThings" not in "".join(run("reply_by_hand", 'by_hand = "so"\nreply_by_hand').values())
    # Of an enum, only the values that the text names.
    named = run(export=SAMPLE_EXPORT.replace('"type": "State"', '"type": "State", "meaning": "`ON` now."', 1))
    assert "/// `ON` now. 1 is `ON`.\n" in named[f"{folder}/requests/generated.rs"]
    assert "for `both.1` 3" in run('type = "[u32; 2]"', 'type = "Place"')[f"{folder}/requests/generated.rs"]
    assert marked("A version, by the routine's name.", True) == "A version, by the routine's name."
    assert uncapitalized("Mission Control has it.") == "Mission Control has it."

    with tempfile.TemporaryDirectory() as root:
        source = Path(root, CRATES, "group/src/requests.rs")
        source.parent.mkdir(parents=True)
        source.write_text("calls! {\n    /// Ours.\n    Call -> Reply {\n        A(One),\n        B(Two),\n        C(Three),\n    }\n}\n")
        found = unlisted(Path(root), {"subjects": {"group/part": ["ONE"], "other": ["Three"]}, "routines": {"ONE": {"name": "One"}}})
        assert found == ["Two"], found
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
