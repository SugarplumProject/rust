"""The export of the definitions as generate-protocol.py reads it: every key that it can have, and a mark for each part that the
documentation has to show.

The mark is a character that no text has. It goes along with what is written about the part, and is taken out of the files at the
end. So a part whose mark is in no file is in no documentation, even if another one says the same.
"""

import re

PLAIN = "plain"  # What decides how something is written, or is checked by the tests of the crates, such as an offset.
SHOWN = "shown"  # What the documentation has to show.


class Table:
    """An object whose keys are names, and what each of them has."""

    def __init__(self, each):
        self.each = each


FACT = {"text": SHOWN, "evidence": SHOWN}
RULE = {"id": PLAIN, "who": PLAIN, "level": SHOWN, "text": SHOWN, "why": SHOWN, "evidence": SHOWN}
NOTES = {"facts": [FACT], "rules": [RULE], "unknowns": [SHOWN]}
SAID = {"meaning": SHOWN, "unknown": SHOWN, "ignored": SHOWN, "note": SHOWN, "evidence": SHOWN, "hex": PLAIN}
SEEN = {"values": SHOWN, "distinct": SHOWN, "at_least": SHOWN, "not_saved": SHOWN}
WIRE = {key: PLAIN for key in ("name", "at", "type", "wire", "list", "times", "size_of")}
MESSAGE = {
    "size": PLAIN,
    "recorded_sizes": PLAIN,
    "fields": [WIRE | SAID | {key: PLAIN for key in ("after", "in", "right", "length_of", "count_of", "max")} | {"seen": SEEN}],
}
ERROR = {"code": PLAIN, "when": SHOWN, "evidence": SHOWN, "refused": PLAIN}
ORIGIN = {"name": PLAIN, "title": SHOWN, "from": PLAIN, "recording": SHOWN}
VECTOR = ORIGIN | {
    "status": SHOWN, "cut": SHOWN, "no_reply": SHOWN,
    "request": SHOWN, "request_memory": [SHOWN], "request_values": Table(SHOWN),
    "reply": SHOWN, "reply_memory": [SHOWN], "reply_values": Table(SHOWN),
}
ROUTINE = NOTES | {
    "id": PLAIN, "ports": PLAIN, "subject": PLAIN, "summary": SHOWN, "summary_evidence": SHOWN, "one_way": PLAIN, "one_way_evidence": SHOWN,
    "samples": PLAIN, "request": MESSAGE, "reply": MESSAGE, "errors": [ERROR], "vectors": [VECTOR],
}
VALUE = {"value": PLAIN, "bit": PLAIN, "name": PLAIN, "apple": SHOWN, "meaning": SHOWN, "unknown": SHOWN, "evidence": SHOWN}
TYPE = NOTES | {
    "kind": PLAIN, "summary": SHOWN, "evidence": SHOWN, "hex": PLAIN, "size": PLAIN, "wire": PLAIN, "fields": [WIRE | SAID], "values": [VALUE],
    "apple": {"name": SHOWN, "source": SHOWN, "where": SHOWN}, "other_values": SHOWN, "other_values_evidence": SHOWN,
    "life": {"made_by": SHOWN, "ends_with": SHOWN, "after": SHOWN, "evidence": SHOWN},
}
PANEL_FIELD = WIRE | SAID | {
    "key": PLAIN, "bits": PLAIN, "repeats": SHOWN, "big_endian": PLAIN, "events": SHOWN, "seen": SHOWN,
    "values": [{"value": PLAIN, "meaning": SHOWN, "evidence": SHOWN}],
}
STEP = {"routine": PLAIN, "title": SHOWN, "only": SHOWN, "text": SHOWN, "evidence": SHOWN}
FORMAT = NOTES | {
    "kind": PLAIN, "sent_by": PLAIN, "summary": SHOWN, "summary_evidence": SHOWN, "evidence": SHOWN,
    "from": PLAIN, "size": PLAIN, "size_chosen": PLAIN, "mapped": SHOWN, "access": SHOWN,
    "panels": [{"title": SHOWN, "summary": SHOWN, "fields": [PANEL_FIELD]}],
    "parts": [{"title": SHOWN, "repeats": SHOWN, "steps": [STEP]}],
    "examples": [ORIGIN | {"bytes": SHOWN, "values": PLAIN}],
}
EXPORT = {"format": PLAIN, "build": PLAIN, "table": PLAIN, "routines": Table(ROUTINE), "types": Table(TYPE), "formats": Table(FORMAT)}

FIRST_MARK = 0xF0000  # Of the planes for private use, which have room for 131,068.
MARKS = re.compile("[\U000f0000-\U0010fffd]")


class Text(str):
    """A text of the export, with its mark."""

    mark = ""


class Node(dict):
    """An object of the export. `marks` has those of its parts that are no text."""

    def __init__(self, items=()):
        super().__init__(items)
        self.marks = {}


class Export:
    """The export with its marks. `places` has the path of each."""

    def __init__(self, data, problem):
        self.problem, self.places = problem, {}
        self.data = self.read(data, EXPORT, "")

    def new_mark(self, path):
        mark = chr(FIRST_MARK + len(self.places))
        self.places[mark] = path
        return mark

    def read(self, value, shape, path):
        if value is None or shape is PLAIN:
            return value
        if shape is SHOWN:
            if isinstance(value, str):
                value = Text(value)
                value.mark = self.new_mark(path)
            return value
        if isinstance(shape, list):
            return [self.read(each, shape[0], f"{path}.{at}") for at, each in enumerate(value)]
        node = Node()
        for key, each in value.items():
            here = f"{path}.{key}".removeprefix(".")
            inner = shape.each if isinstance(shape, Table) else shape.get(key)
            if inner is None:
                raise self.problem(f"the definitions have {here}, and nothing here knows what to do with a `{key}` there")
            node[key] = self.read(each, inner, here)
            if inner is SHOWN and not isinstance(each, str) and each is not None:
                node.marks[key] = self.new_mark(here)
        return node


def mark(node, key):
    """The mark of a part that goes with what is written about it, if it has one."""
    value = node.get(key)
    return value.mark if isinstance(value, Text) else getattr(node, "marks", {}).get(key, "")


def marks_in(text):
    return set(MARKS.findall(text))


def without_marks(text):
    return MARKS.sub("", text)
