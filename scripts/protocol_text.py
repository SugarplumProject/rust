"""How the texts of the definitions become the comments of generate-protocol.py."""

import re
import textwrap

WIDTH = 124
# The words that lose their capital letter when they no longer start a sentence. Any other word can be a name, and keeps it.
ORDINARY = set("""A An Another Bits By Comes Flags For Goes In It No None Not Null Number On One Options Our Perhaps Probably The There What
Whether Which""".split())
HEDGE = re.compile(r"\b(?:perhaps|probably|by (?:the|its|the routine's) name)\b", re.I)
# A piece of a definition's text: code, a link with words of its own, or a link to a routine or a type.
TOKEN = re.compile(r"`([^`]+)`|\[([^\]`]+)\]\([^)]*\)|\[([A-Z]\w*)\]")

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


def marked(text, inferred):
    """The text, which says that it is inferred if it is and does not sound like it."""
    return f"{text.removesuffix('.')} (inferred)." if inferred and not HEDGE.search(text) else text


def comment(text, indent, first="", rest=""):
    """The lines of one paragraph or list item of a `///` comment."""
    lines = textwrap.wrap(text, WIDTH - indent - 4, initial_indent=first, subsequent_indent=rest, break_long_words=False, break_on_hyphens=False)
    return [f"{' ' * indent}/// {line}" for line in lines]


def sentence(name, kind):
    """What a field is, if its definition leaves it to the name and the type."""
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
    return f"The {said}, a{'n' if noun[0] in 'aeiou' else ''} {noun}." if noun else f"The {said}."
