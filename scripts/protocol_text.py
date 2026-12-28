"""How the texts of the definitions become the comments of generate-protocol.py."""

import re
import textwrap

WIDTH = 124
# The words that lose their capital letter when they no longer start a sentence. Any other word can be a name, and keeps it.
ORDINARY = set("""A Always An Another Bits By Byte Comes Flags For Front Goes Height How In It Length No None Not Null Number On One Options Our
Perhaps Pixels Probably Seconds The There What Whether Which Width""".split())
# A piece of a definition's text: code, a link with words of its own, or a link to a routine or a type.
TOKEN = re.compile(r"`([^`]+)`|\[([^\]`]+)\]\(([^)]*)\)|\[([A-Z]\w*)\]")
# A word that would start a list if it came first in a line: it stays on the line of the word before it.
LIST_MARK = re.compile(r" (?=(?:[-+*]|\d+[.)])(?: |$))")

# How we know something, in the words of the documentation. The definitions have the short ones, and the book explains them.
EVIDENCE = {"mac": "recorded", "binary": "binary", "run": "run", "inferred": "inferred", "public": "public"}


def known(text, evidence):
    """The text, and how we know it."""
    return f"{text} *({EVIDENCE[evidence]})*"


def uncapitalized(text, is_summary=False):
    """A sentence as it goes on after a colon. A summary starts with what the routine does, as `Gets`."""
    word = re.match(r"[A-Z][a-z]*\b", text)
    is_ordinary = word and (word[0] in ORDINARY or is_summary and word[0].endswith("s"))
    return text[0].lower() + text[1:] if is_ordinary else text


def condition(when):
    """When a status is sent, as it goes on after its number."""
    if when == "Not known.":
        return "for a reason that is not known."
    return uncapitalized(when) if when.startswith("For ") else f"if {uncapitalized(when)}"


def wrapped(text, width):
    """The lines of one paragraph, heading or list item of a comment. An item starts with `- `, after two spaces for each list
    that it is in."""
    start = re.match(r" *- ", text)
    start = start[0] if start else ""
    text = LIST_MARK.sub("\0", text.removeprefix(start))
    return [line.replace("\0", " ") for line in textwrap.wrap(
        text, width, initial_indent=start, subsequent_indent=" " * len(start), break_long_words=False, break_on_hyphens=False)]


def flowed(items, width):
    """The lines of a comment of several paragraphs, with an empty one between them. A paragraph is a list of what starts on a line
    of its own: one text, or the items of a list."""
    lines = []
    for item in items:
        lines += [""] if lines else []
        for text in item:
            lines += wrapped(text, width)
    return lines


def paragraphs(items, indent):
    """The same as a `///` comment."""
    return [f"{' ' * indent}/// {line}".rstrip() for line in flowed(items, WIDTH - indent - 4)]


def sentence(name, kind, is_list=False):
    """What a field is, if its definition leaves it to the name and the type. Of a list, the name says enough."""
    words = re.findall(r"[A-Z][a-z]+", kind)
    noun = [word.lower() for word in words if word not in ("Id", "Uuid")]
    initials = "".join(word[0] for word in noun)
    if words and words[0] == "Space":
        noun[0] = "Space"
    said, noun = name.replace("_", " ").replace(".", "'s "), " ".join(noun)
    if name == initials or f" {said}" in f" {noun.lower()}":
        return f"The {noun}."
    if noun and f" {noun.lower()}s".endswith(f" {said}"):
        return f"The {noun}s."
    if noun and said == "id":
        return f"The id of the {noun}."
    if not noun or is_list:
        return f"The {said}."
    return f"The {said}, {'' if noun.endswith('s') else 'an ' if noun[0] in 'aeiou' else 'a '}{noun}."
