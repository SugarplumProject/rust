"""The documentation that generate-protocol.py writes: what the definitions say about a message, in the words of docs/RUST_STYLE.md."""

import json
import re

from protocol_export import Text, mark, marks_in, without_marks
from protocol_text import TOKEN, Block, condition, known, sentence, uncapitalized

BOOK = "https://sugarplumproject.github.io/macos-internals"
MODELS = "sugarplum_models"
NUMBER_WORDS = {1: "one", 2: "two", 3: "three", 4: "four", 6: "six", 8: "eight"}
NUMBERS = ("u8", "u16", "u32", "i32", "f32", "u64", "i64", "f64")
MOST_SHOWN = 12  # Of the items of a list in an example.
MOST_SIZES = 6  # That were recorded of a message, before only the least and the most are named.
MOST_BYTES, FIRST_BYTES = 64, 32  # Of bytes that nothing here reads: how many are shown whole, and else how many of them.
MOST_LINES = 12  # Of the bytes of an example.


def listing(items, last="and"):
    return items[0] if len(items) == 1 else f"{', '.join(items[:-1])} {last} {items[-1]}"


def capitalized(text):
    return text[0].upper() + text[1:]


def snake(name):
    return re.sub(r"(?<=[a-z])(?=[A-Z])", "_", name).lower()


def crate_name(crate):
    """The name in Rust of a crate that a subject names, or of `models`."""
    return MODELS if crate == "models" else "sugarplum_skylight_protocol" + ("" if crate == "meta" else f"_{crate.replace('-', '_')}")


def shown(value, in_hex=False):
    """A value as a reader wants it, without the marks of code."""
    if isinstance(value, int) and (in_hex and value or value >= 2**31):
        return f"{value:#x}"
    if isinstance(value, float):
        return "f32::MAX" if value > 3.4028e38 and value < 3.4029e38 else repr(value).removesuffix(".0")
    if isinstance(value, list):
        inner = [shown(each, in_hex) for each in value[:MOST_SHOWN]]
        return f"[{', '.join([*inner, '…'] if len(value) > MOST_SHOWN else inner)}]"
    return value if isinstance(value, str) and value else json.dumps(value)


def code(field, value):
    """A value of a field as code, or in the words of the definitions, such as those for a region."""
    if field.get("type") == "bytes" and isinstance(value, str):
        return bytes_as_code(bytes.fromhex(value), len(value) // 2)
    said = shown(value, field.get("hex", False))
    return said if isinstance(value, str) and field.get("wire") != "text" else f"`{said}`"


def in_words(data):
    """Bytes in hexadecimal, with a space after each 4."""
    return data.hex(" ", -4)


def start_of(data, size):
    """The bytes to show of data that has this size, of which maybe only the start was saved, and what to say about them."""
    shown = data if len(data) <= MOST_BYTES else data[:FIRST_BYTES]
    return (data, "") if len(shown) == size else (shown, f"the first {len(shown)} of {size} bytes")


def bytes_as_code(data, size):
    """Bytes that the definitions don't read, as the value of a field."""
    shown, cut = start_of(data, size)
    if not size:
        return "no bytes"
    return f"`{in_words(shown)} …` ({cut})" if cut else f"`{in_words(shown)}`"


def in_bytes(size):
    """The size of a message, which is a number or the least and the most."""
    if isinstance(size, int):
        return f"{size} bytes"
    least, most = size
    return f"{least} bytes or more" if most is None else f"{least} to {most} bytes"


def recorded_sizes(message):
    if not (sizes := message.get("recorded_sizes")):
        return ""
    return f", {listing([str(size) for size in sizes]) if len(sizes) <= MOST_SIZES else f'{sizes[0]} to {sizes[-1]}'} in the recordings"


def by_recording(counts):
    """Counts of the samples in each recording. The sum is first if there are several."""
    each = [f"{number} in `{name}`" for name, number in counts.items()]
    return each[0] if len(each) == 1 else f"{sum(counts.values())}: {', '.join(each)}"


def times(number):
    return "once" if number == 1 else f"{number} times"


def seen(field):
    """The values that a field had in the recordings, as sentences, or none."""
    found = field.get("seen")
    if not found:
        return ""
    if "distinct" in found:
        said = f"{'at least ' if found.get('at_least') else ''}{found['distinct']} different values{mark(found, 'distinct')}{mark(found, 'at_least')}"
    else:
        values = [(code(field, value), count) for value, count in found["values"]]
        if len(values) == 1 and values[0][1] > 1 and "not_saved" not in found:
            said = f"always {values[0][0]}"
        else:
            said = ", ".join(f"{value} ({times(count)})" for value, count in values)
    values_mark = mark(found, "values")
    said = f"Seen: {said}.{values_mark}" if said else ""
    missing = found.get("not_saved")
    return " ".join(filter(None, [said, f"The memory of {missing} sample{'s' if missing > 1 else ''} was not saved.{mark(found, 'not_saved')}{'' if said else values_mark}" if missing else ""]))


def place(field):
    """Where a field of a message is, as it goes on after a name or starts a sentence."""
    at = str(field["at"])
    for after in field.get("after", []):
        size = f"{after['each']} × `{after['count']}`" if after["each"] > 1 else f"`{after['count']}`"
        at += f" plus {size}{' padded to 4' if after['padded'] else ''}"
    return f"at {at}"


def on_wire(field):
    """What a field is on the wire."""
    if field.get("in") == "port":
        return f"a port descriptor (`{field['right']}`)"
    many = field.get("list")
    if field.get("in") == "memory":
        return "the descriptor of memory with an array" if many else "the descriptor of memory"
    wire, count = field["wire"], field.get("times", 1)
    if wire == "text":
        return "a text that ends with a NUL"
    if match := re.fullmatch(r"(\w+)\[(\d+)\]", wire):
        wire, count = match[1], int(match[2])
    if wire not in NUMBERS:
        return f"an array of {wire} each" if many else wire
    if many:
        return f"an array of `{wire}`" if count == 1 else f"an array of {NUMBER_WORDS.get(count, count)} `{wire}` each"
    return f"{'an' if wire[0] in 'if' else 'a'} `{wire}`" if count == 1 else f"{NUMBER_WORDS.get(count, count)} `{wire}`"


class Docs:
    """The part of the generator that writes texts. It has `routines`, `types`, `settings` and `subjects`, and `reach`, which is
    the crates that each crate can name in a link. `called` and `nameless` have what Rust calls the fields."""

    # --- Texts and links ---

    def text(self, text, crate, fields):
        """A text of the definitions for rustdoc: links to our types where the crate can name them, and else to the book, and
        Rust's names of the fields. Its mark is at the end."""

        def replace(match):
            code, words, target, name = match.groups()
            if words:
                if not (page := self.settings.get("topics", target)):
                    raise self.problem(f"topics: no page of the book is about {target}")
                return f"[{words}]({BOOK}/{page})"
            return f"`{self.one_name(fields.get(code, code))}`" if code else self.link(name, crate)

        return TOKEN.sub(replace, text) + (text.mark if isinstance(text, Text) else "")

    @staticmethod
    def one_name(ours):
        """What a text calls a field: one that is several in Rust has all their names."""
        return ours if isinstance(ours, str) else "`, `".join(ours)

    def link(self, name, crate):
        """A link to a routine or a type of the definitions."""
        if name in self.subjects:
            ours, path = self.rust_name(name), f"{crate_name(self.subjects[name].partition('/')[0])}::{self.rust_name(name)}"
            return self.reached(ours, path, crate) or f"[`{name}`]({self.page_of(name)})"
        if name in self.types:
            ours = self.settings.peek("types").get(name, name).partition("<")[0]
            linked = ours in self.modules and self.reached(ours, f"{self.modules[ours]}::{ours}", crate)
            if linked:
                self.settings.item(ours, "use", self.modules[ours])
            return linked or f"[`{name}`]({BOOK}/reference/types.html#{name.lower()})"
        return f"`{name}`"

    def reached(self, name, path, crate):
        """A link to an item of Rust, if the crate can name it."""
        own, theirs = crate_name(crate), path.partition("::")[0]
        if theirs != own and theirs not in self.reach.get(own, ()):
            return None
        return f"[`{name}`]({re.sub(rf'^{own}::', 'crate::', path)})"

    def page_of(self, name):
        """The address of a routine's entry in the book: its page is that of its subject, unless it has one of its own."""
        subject = self.subjects[name]
        usual, own = self.settings.peek("book").get(subject), self.settings.get("book", name)
        if usual is None or usual == own:
            raise self.problem(f"book.{name}: {subject} has {'no page' if usual is None else 'that page'}")
        return f"{BOOK}/reference/{own or self.settings.get('book', subject)}.html#{name.lower()}"

    # --- Fields ---

    def meaning(self, field, crate, names):
        """What a field means, and how we know."""
        said = known(self.meaning_alone(field, crate, names), field["evidence"])
        return f"{said} {self.text(field['note'], crate, names)}" if "note" in field else said

    def meaning_alone(self, field, crate, names):
        """The same without how we know it, and without the note."""
        if "unknown" in field:
            return self.not_understood(field["unknown"], crate, names)
        if key := next((key for key in ("ignored", "meaning") if key in field), None):
            return self.text(field[key], crate, names)
        return sentence(field["name"], field.get("type", ""), field.get("list", False))

    def not_understood(self, text, crate, names):
        if not text:
            return "Not understood." + (text.mark if isinstance(text, Text) else "")
        return f"Not understood: {uncapitalized(self.text(text, crate, names))}"

    def layout_of(self, field, message, crate, names, ours=None):
        """Where a field is and what was seen there, and the same of the words that only say how long it is and where. `ours` is
        its type in Rust, whose link the reader has already."""
        said = f"{place(field)}, {on_wire(field)}"
        kind = field["type"]
        if kind in self.types and self.rust_type(kind) not in re.findall(r"\w+", ours or ""):
            said += f" ({self.link(kind, crate)})"
        said = [f"{said}.", seen(field)]
        if whole := field.get("part_of"):
            about = f"{uncapitalized(self.meaning(whole, crate, names))} {seen(whole)}".strip()
            said.append(f"It is the first field of `{whole['name']}` {place(whole)}, a {self.link(whole['type'], crate)}: {about}")
        for other in self.about_length(field, message):
            said.append(f"`{other['name']}` {place(other)}, {on_wire(other)}: {uncapitalized(self.meaning(other, crate, names))}")
            said.append(seen(other))
        return " ".join(filter(None, said))

    def rust_type(self, kind):
        """The Rust type for one of the definitions, without its parameters."""
        return self.settings.peek("types").get(kind, kind).partition("<")[0]

    @staticmethod
    def about_length(field, message):
        """The words of a message that belong to a field: its size, its count, and the offset of a text."""
        keys = ("size_of", "length_of", "count_of")
        for other in message:
            is_offset = field.get("wire") == "text" and other["name"] == f"{field['name']}_offset"
            if is_offset or field["name"] in [other[key] for key in keys if key in other]:
                yield other

    def item(self, name, field, message, crate, names):
        """The item of a list about one field."""
        return f"- `{name}`: {uncapitalized(self.meaning(field, crate, names))} {capitalized(self.layout_of(field, message, crate, names))}"

    def described(self, message, crate, names):
        """The items of a list with every field of a message, for one that is written by hand or that has no type of its own."""
        fields = message["fields"]
        companions = {other["name"] for field in fields for other in self.about_length(field, fields)}
        for field in fields:
            if field["name"] not in companions:
                yield self.item(names.get(field["name"], field["name"]), field, fields, crate, names)

    # --- Messages ---

    def ending(self, definition, crate, names):
        """The sections about a routine, a type or a format, after what is special to each."""
        if facts := definition["facts"]:
            yield ["# What Big Sur does"]
            yield [f"- {known(self.text(fact['text'], crate, names), fact['evidence'])}" for fact in facts]
        for who, title in (("client", "# Rules for callers"), ("server", "# Rules for the server")):
            if rules := [rule for rule in definition["rules"] if rule["who"] == who]:
                yield [title]
                said = [(f"The {who} {rule['level']}{mark(rule, 'level')} {self.text(rule['text'], crate, names)}. {self.text(rule['why'], crate, names)}", rule) for rule in rules]
                yield [f"- {known(text, rule['evidence'])}" for text, rule in said]
        if unknowns := definition["unknowns"]:
            yield ["# Not known"]
            yield [f"- {self.text(text, crate, names)}" for text in unknowns]

    def examples(self, name, crate, names):
        """The recorded messages of a routine: the values of their fields, and their bytes."""
        vectors = self.routines[name]["vectors"]
        if vectors:
            yield ["# Example" if len(vectors) == 1 else "# Examples"]
        for vector in vectors:
            said = [f"{self.example_of(vector, crate, names)}."]
            said += [f"Only the start of its memory was saved.{mark(vector, 'cut')}"] if vector.get("cut") else []
            said += [f"Its reply was not saved.{mark(vector, 'no_reply')}"] if vector.get("no_reply") else []
            items, rows = [], []
            for way in ("request", "reply"):
                if way == "reply" and "status" in vector:
                    items.append(f"- Reply: the status {vector['status']}.{mark(vector, 'status')}")
                if way not in vector:
                    continue
                message = self.routines[name][way] or {"fields": []}
                rows.append((way, bytes.fromhex(vector[way]), vector[way].mark))
                values, memory = self.values_in(name, way, message, vector, names)
                rows += memory
                if values:
                    items.append(f"- {way.capitalize()}: {', '.join(values)}.")
            lines = list(self.lines(rows))
            if len(lines) > MOST_LINES:
                said.append(f"The entry in the book has its bytes.{''.join(sorted(marks_in(''.join(lines))))}")
            yield [" ".join(said)]
            if items:
                yield items
            if len(lines) <= MOST_LINES:
                yield Block(["```text", *lines, "```"])

    def example_of(self, vector, crate, names):
        """What a message or a record is an example of, and where it was recorded."""
        origin = f"recorded in `{vector['recording']}`{mark(vector, 'recording')}" if vector["from"] == "recorded" else "made up"
        return f"{capitalized(self.text(vector['title'], crate, names))}, {origin}"

    @staticmethod
    def lines(rows):
        """The lines of a block with these bytes, 32 on each. A row is a name, its bytes and what stands after them."""
        width = max(len(label) for label, _, _ in rows)
        for label, data, note in rows:
            lines = [in_words(data[at : at + 32]) for at in range(0, len(data), 32)] or ["no bytes"]
            lines[-1] += note
            yield from (f"{'' if at else label:<{width}}  {line}" for at, line in enumerate(lines))

    def values_in(self, name, way, message, vector, names):
        """The values of the fields in an example, and the memory that they were read from, for `lines`. What the definitions
        don't read is shown as bytes. A size, a count or an offset is only in the bytes of the message."""
        fields, found, values, rows, sizes = message["fields"], vector[f"{way}_values"], [], [], ""
        data, memory = bytes.fromhex(vector[way]), iter(vector.get(f"{way}_memory", []))
        hidden = {other["name"] for field in fields for other in self.about_length(field, fields)}
        for field in fields:
            theirs, key = field["name"], (name, field["name"])
            ours = self.called.get(key) or self.nameless.get(key) or names.get(theirs, theirs)
            its_mark, held = mark(found, theirs), None
            if field.get("in") == "memory" and (held := next(memory, None)) is not None:
                size = int.from_bytes(data[field["at"] + 12 :][:4], "little")
                if theirs in found:
                    shown, cut = start_of(bytes.fromhex(held), size)
                    rows.append((ours, shown, (f" … ({cut})" if cut else "") + held.mark))
                else:
                    values.append((ours, bytes_as_code(bytes.fromhex(held), size) + held.mark))
            if theirs in hidden:
                sizes += its_mark
                continue
            if theirs in found and (members := self.members(name, way, field)):
                parts = [(self.called.get((name, each["name"]), each["name"]), code(each, value)) for each, value in zip(members, found[theirs], strict=True)]
                values += [*parts[:-1], (parts[-1][0], parts[-1][1] + its_mark)]
            elif theirs in found:
                parts = [(ours, code(field, found[theirs]))] if isinstance(ours, str) else [(each, code(field, value)) for each, value in zip(ours, found[theirs], strict=True)]
                values += [*parts[:-1], (parts[-1][0], parts[-1][1] + its_mark)]
            elif field.get("wire") == "bytes" and "status" not in vector:
                before = [(after["each"] * found[after["count"]], after["padded"]) for after in field.get("after", [])]
                at = field["at"] + sum((size + 3) // 4 * 4 if is_padded else size for size, is_padded in before)
                size = next(found[other["name"]] for other in fields if other.get("size_of") == theirs)
                values.append((ours, bytes_as_code(data[at:][:size], size)))
            elif held is None and field.get("in") != "port" and "status" not in vector:
                raise self.problem(f"{name}.{way}.{theirs}: the example {vector['title']} has no value for it")
        said = [f"`{ours}` = {value}" for ours, value in self.joined_values(values)]
        return [*said[:-1], *(each + sizes for each in said[-1:])], rows

    @staticmethod
    def joined_values(values):
        """The names and values, those of a field that is several in the definitions put together: `point.0` and `point.1` are the
        parts of `point`."""
        result = []
        for ours, value in values:
            whole, _, at = ours.rpartition(".")
            if at.isdecimal() and int(at) and result and result[-1][0] == whole and len(result[-1][1]) == int(at):
                result[-1][1].append(value)
            else:
                result.append((whole, [value]) if at == "0" else (ours, [value]))
        for ours, parts in result:
            said, marks = without_marks(", ".join(parts)).replace("`", ""), "".join(sorted(marks_in("".join(parts))))
            yield ours, f"`[{said}]`{marks}" if len(parts) > 1 else parts[0]

    def request_docs(self, name, crate, reply):
        """The documentation of a request. `reply` is what it declares, and its path if it is a type of its own."""
        routine, names = self.routines[name], self.rust_names(name)
        summary = self.text(routine["summary"], crate, names)
        summary = known(summary, routine["summary_evidence"]) if "summary_evidence" in routine else summary
        yield [f"`{name}` ({routine['id']}): {uncapitalized(summary, is_summary=True)}"]
        bullets = []
        if client := self.settings.get("routines", name, "client"):
            bullets.append(f"- **Client:** {client}.")
        ports = listing(routine["ports"], "or")
        bullets.append(f"- **Request:** {in_bytes(routine['request']['size'])}{recorded_sizes(routine['request'])}, to the {ports} port.")
        bullets += self.reply_bullets(name, crate, names, *reply)
        samples = routine.get("samples")
        bullets.append("- **Samples:** " + ("none, because nobody has counted them." if samples is None else f"{by_recording(samples)}." if samples else "none."))
        yield bullets

    def reply_bullets(self, name, crate, names, reply, path):
        """What the client gets: a value, or one of the errors."""
        routine = self.routines[name]
        kind, is_shared = reply.partition("<")[0], reply == "bool" or "<Self" in reply
        size = f" ({in_bytes(routine['reply']['size'])})" if routine["reply"] else ""
        if reply == "()":
            said = f"a status{size}" if routine["reply"] else "none"
        else:
            said = f"a boolean{size}" if reply == "bool" else f"[`{kind}`]({path}){size if is_shared else ''}"
        said = known(said, routine["one_way_evidence"]) if "one_way_evidence" in routine else said
        errors = []
        for error in routine["errors"]:
            when = condition(self.text(error["when"], crate, names))
            text = known(f"{error['code']} {when}", error["evidence"])
            errors.append(f"{text} Seen: {by_recording(error['refused'])}." if "refused" in error else text)
        if is_shared:
            fields = list(self.described(routine["reply"], crate, names))
            said += f", {fields[0].removeprefix('- ')}" if len(fields) == 1 else ":"
            yield f"- **Reply:** {said}"
            yield from [f"  {field}" for field in fields] if len(fields) > 1 else []
            if errors:
                yield f"  - Or a status: {errors[0]}" if len(errors) == 1 else "  - Or a status:"
        else:
            if errors:
                said += {"()": "" if routine["reply"] else ". A client that asks for one gets a status"}.get(reply, ", or a status")
                said += f": {errors[0]}" if len(errors) == 1 else ":"
            yield f"- **Reply:** {said}{'' if errors else '.'}"
        yield from [f"  {'  ' if is_shared else ''}- {error}" for error in errors] if len(errors) > 1 else []

    def request_ending(self, name, crate):
        """What follows the list, and the fields if there is no declaration that has them."""
        names = self.rust_names(name)
        yield from self.ending(self.routines[name], crate, names)
        yield from self.examples(name, crate, names)
        yield [f"In the book: [{name}]({self.page_of(name)})."]
        if doc := self.settings.get("routines", name, "doc"):
            yield [doc]

    def call_by_hand(self, name, way):
        """Note what Rust calls the fields of a message whose type is written by hand. The examples are in the documentation of
        the request and have the fields of both, so this comes before any documentation."""
        where = ("routines", name, "request" if way == "request" else "reply_fields")
        for field in self.settings.peek(*where):
            if ours := self.settings.get(*where, field, "name"):
                if field.startswith("unknown_"):
                    self.nameless[name, field] = ours
                else:
                    self.call(name, field, ours)

    def by_hand(self, name, crate, way, reply=None):
        """The documentation of a message whose type is written by hand, which has its fields too."""
        message, names = self.routines[name][way], self.rust_names(name)
        items = list(self.described(message, crate, names))
        held = [item[3:].partition("`")[0] for item in items]
        yield from self.request_docs(name, crate, reply) if way == "request" else self.reply_docs(name, crate, held)
        if items:
            yield ["# On the wire"]
            yield items
        if way == "request":
            yield from self.request_ending(name, crate)

    def reply_docs(self, name, crate, held):
        """The documentation of a reply. `held` is the names of its fields."""
        message, rust = self.routines[name]["reply"], self.rust_name(name)
        ports = [field for field in message["fields"] if field.get("in") == "port"]
        memory = [field for field in message["fields"] if field.get("in") == "memory"]
        size = in_bytes(message["size"]) + recorded_sizes(message)
        if ports or memory:
            parts = [f"the port{'s' if len(ports) > 1 else ''}"] if ports else []
            parts += ["the descriptor of its memory" if len(memory) == 1 else "the descriptors of its memory"] if memory else []
            rest = ", then the other fields without a status" if len(ports) + len(memory) < len(message["fields"]) else ""
            size += f", complex: {listing(parts)}{rest}."
        else:
            size += ": a status of 0, then the fields."
        yield [f"The reply to [`{rust}`](crate::{rust}): {listing([f'`{each}`' for each in held])}."]
        yield [f"- **Layout:** {size}"]
