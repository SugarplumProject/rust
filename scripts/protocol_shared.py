"""The documentation of what several messages share, for generate-protocol.py: the types and the formats of the definitions."""

from protocol_docs import BOOK, MODELS, Docs, capitalized, code, in_words, listing, on_wire, place, shown, snake
from protocol_export import mark
from protocol_text import known, uncapitalized

ONLY_IN_BOOK = "only_in_book"  # The setting that names what has no type in Rust, and so no documentation there.
SENDERS = {"server": "WindowServer", "client": "the client", "both": "both sides"}
# The types whose constants are generated, and have what is known of each value.
WITH_CONSTANTS = ("EventType",)


class SharedDocs(Docs):
    """The part of the generator for types and formats. Each function that writes about one returns two lists of paragraphs: what
    it is, and the rest, because a type of ours can be both a type and a format there."""

    def shared(self):
        """Where each type and format of the definitions is described: (the crate, the type of ours) -> its (kind, name)s,
        without those that only the book has."""
        found = {}
        for kind, table in (("types", self.types), ("formats", self.formats)):
            for name in table:
                if self.settings.item(name, ONLY_IN_BOOK):
                    continue
                ours = self.rust_type(name) if kind == "types" else self.settings.get("formats", name)
                module = self.modules.get(ours, "")
                if not module.startswith("sugarplum_"):
                    raise self.problem(f"{kind}.{name}: no type of ours is that, so it needs one in `use`, or to be in `{ONLY_IN_BOOK}`")
                self.settings.get("types", name)
                self.settings.item(ours, "use", module)
                found.setdefault((self.crate_of(module), ours), []).append((kind, name))
        return found

    @staticmethod
    def crate_of(module):
        """The crate of a module, as a subject names it."""
        crate = module.partition("::")[0]
        return "models" if crate == MODELS else crate.removeprefix("sugarplum_skylight_protocol").lstrip("_").replace("_", "-") or "meta"

    def shared_docs(self, parts, crate):
        """The documentation of a type of ours."""
        intro, rest, pages = [], [], []
        for kind, name in parts:
            first, more = self.type_docs(name, crate) if kind == "types" else self.format_docs(name, crate)
            intro += first
            rest = more + rest
            pages.append(f"[{name}]({self.page_of_shared(kind, name)})")
        return [*intro, *rest, [f"In the book: {listing(pages)}."]]

    def page_of_shared(self, kind, name):
        """The address of the entry in the book."""
        if kind == "types":
            return f"{BOOK}/reference/types.html#{name.lower()}"
        if not (page := self.settings.get("book", name)):
            raise self.problem(f"book.{name}: the format has no page")
        return f"{BOOK}/reference/{page}.html#{snake(name).replace('_', '-')}"

    def shared_field_names(self, name, fields):
        """Rust's names of the fields of a type or a format, where they differ from those of the definitions."""
        return {field["name"]: ours for field in fields if (ours := self.settings.get("shared", name, field["name"]))}

    # --- Types ---

    def type_docs(self, name, crate):
        definition = self.types[name]
        names = self.shared_field_names(name, definition.get("fields", []))
        bullets = []
        if apple := definition.get("apple"):
            where, source = apple["where"].removeprefix("in "), apple["source"]
            said = f"`{apple['name']}`{mark(apple, 'name')}"
            said = f"{said} in a header from the community{mark(apple, 'source')}, " if source == "community" else f"{known(said, source)}, in "
            bullets.append(f"- **Apple's name:** {said}{where}.{mark(apple, 'where')}")
        size, wire = definition.get("size"), definition.get("wire")
        said = f"{size} bytes" if size else f"bytes (`{wire}`)" if definition["kind"] == "bytes" else on_wire({"wire": wire})
        bullets.append(f"- **On the wire:** {said}.")
        intro = [[known(self.text(definition["summary"], crate, names), definition["evidence"])], bullets]
        rest = [*self.type_fields(definition, crate, names), *self.type_values(name, definition, crate)]
        if life := definition.get("life"):
            lines = [("Made by", "made_by"), ("Ends with", "ends_with"), ("After that", "after")]
            said = [f"- **{label}:** {self.text(life[key], crate, {})}" for label, key in lines if key in life]
            rest += [["# Lifetime"], [*said[:-1], known(said[-1], life["evidence"])]]
        rest += self.ending(definition, crate, names)
        if users := [routine for routine in self.routines if self.uses(routine, name)]:
            rest += [["# Used by"], [f"{listing([self.link_or_name(user, crate) for user in users])}."]]
        return intro, rest

    def uses(self, routine, name):
        """Whether a message of a routine has a type, or a structure with it."""

        def has(kind):
            return kind == name or any(has(field["type"]) for field in self.types.get(kind, {}).get("fields", []))

        messages = [self.routines[routine].get(way) or {"fields": []} for way in ("request", "reply")]
        return any(has(field["type"]) for message in messages for field in message["fields"])

    def link_or_name(self, routine, crate):
        """A link to a routine that the crate can name, or its name alone: a list of links to the book is hard to read."""
        link = self.link(routine, crate)
        return f"`{routine}`" if BOOK in link else link

    def type_fields(self, definition, crate, names):
        """The fields of a structure, each at its offset in it."""
        fields = []
        for field in definition.get("fields", []):
            kind = self.types.get(field["type"], {})
            fields.append({"wire": f"{kind['size']} bytes" if "size" in kind else kind.get("wire", field["type"])} | field)
        if fields:
            yield ["# Fields"]
            yield [self.item(names.get(field["name"], field["name"]), field, fields, crate, names) for field in fields]

    def type_values(self, name, definition, crate):
        """What each value or bit means."""
        items = []
        for value in definition.get("values", []) if name not in WITH_CONSTANTS else []:
            number = f"Bit {value['bit']}" if "bit" in value else f"`{shown(value['value'], definition.get('hex', False))}`"
            called = f", `{value['name']}`" if value.get("name") else ""
            called += f" (`{value['apple']}`){mark(value, 'apple')}" if "apple" in value else ""
            text = self.text(value["meaning"], crate, {}) if "meaning" in value else self.not_understood(value["unknown"], crate, {})
            items.append(f"- {number}{called}: {uncapitalized(known(text, value['evidence']))}")
        if "other_values" in definition:
            items.append(f"- Any other: {uncapitalized(known(self.text(definition['other_values'], crate, {}), definition['other_values_evidence']))}")
        if items:
            yield ["# Bits" if definition["kind"] == "flags" else "# Values"]
            yield items

    # --- Formats ---

    def format_docs(self, name, crate):
        definition = self.formats[name]
        names = self.shared_field_names(name, [field for panel in definition["panels"] for field in panel["fields"]])
        summary = self.text(definition["summary"], crate, names)
        summary = known(summary, definition["summary_evidence"]) if "summary_evidence" in definition else summary
        intro = [[summary], [f"- **Sent by:** {SENDERS[definition['sent_by']]}."]]
        rest = []
        for panel in definition["panels"]:
            rest.append([f"# {self.text(panel['title'], crate, {})}"])
            rest += [[self.text(panel["summary"], crate, {})]] if "summary" in panel else []
            rest.append([line for field in panel["fields"] for line in self.panel_field(name, field, crate, names)])
        rest += [*self.format_examples(definition, crate, names), *self.ending(definition, crate, names)]
        return intro, rest

    def panel_field(self, name, field, crate, names):
        """The item of a list about a field of a format. It has an offset, or the number of an event's field, or the bits of a
        word."""
        constant = self.settings.get("events", "names", str(field["key"])) if "key" in field else None
        module = self.modules.get("FieldId", "")
        self.settings.item("FieldId", "use", module)
        link = constant and self.reached(f"FieldId::{constant}", f"{module}::FieldId::{constant}", crate)
        if name == "Event" and constant:
            yield f"- {link}: field {field['key']}."
            return
        values = field.get("values", [])
        said = known(self.meaning_alone(field, crate, names), field["evidence"])
        if "bits" in field:
            where = "bits {} to {}".format(*field["bits"])
        elif "key" in field:
            where = f"field {field['key']}" + (f" ({link})" if link else "")
        else:
            where = "after the field before it" if field["at"] is None else place(field)
        if "repeats" in field:
            where += f", repeated: see “{field['repeats']}”{mark(field, 'repeats')}"
        elif "bits" not in field:
            kind = field["type"]
            where += f", {'bytes' if kind == 'bytes' else on_wire(field)}" + (" (big-endian)" if field.get("big_endian") else "")
            where += f" ({self.link(kind, crate)})" if kind in self.types else ""
        said = [uncapitalized(said), f"{capitalized(where)}."]
        said += [f"Seen: {self.text(field['seen'], crate, names)}."] if "seen" in field else []
        said += [self.text(field["note"], crate, names)] if "note" in field else []
        yield f"- `{names.get(field['name'], field['name'])}`: {' '.join(said)}"
        yield from [f"  - {value['value']}: {known(self.text(value['meaning'], crate, {}), value['evidence'])}" for value in values]

    def format_examples(self, definition, crate, names):
        """The recorded bytes of a format, and the values in them."""
        examples = definition["examples"]
        fields = {field["name"]: field for panel in definition["panels"] for field in panel["fields"]}
        if examples:
            yield ["# Example" if len(examples) == 1 else "# Examples"]
        for example in examples:
            values, of_event = [], {}
            for name, value in example["values"]:
                # The format word is the first of an event, and `kind` that of a record of the stream.
                of_event = self.fields_of_event() if name == "format" else {} if name == "kind" else of_event
                field, ours = of_event.get(name) or (fields.get(name, {}), names.get(name, name))
                values += [f"`{ours}` = {code(field, value)}"] if value is not None else []
            yield [f"{self.example_of(example, crate, {})}."]
            yield [f"- Bytes: `{in_words(bytes.fromhex(example['bytes']))}`.{mark(example, 'bytes')}", f"- Values: {', '.join(values)}."]

    def fields_of_event(self):
        """The fields of an event, each with the constant of `FieldId`: by the names that they have in the definitions."""
        fields = [field for panel in self.formats["Event"]["panels"] for field in panel["fields"]]
        constants = self.settings.peek("events", "names")
        return {field["name"]: (field, constants.get(str(field.get("key")), field["name"])) for field in fields}
