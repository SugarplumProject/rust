#!/usr/bin/env python3
"""Check that the requests and replies of the sugarplum-skylight-protocol crates are documented in the shape
docs/RUST_STYLE.md sets ("Documentation of Requests and Replies").

Run in the development shell: python3 scripts/check-mig-docs.py [--staged | --self-test]
Covers `request!`, `reply!` and the types that implement RequestMessage or ReplyMessage by hand. The **Reply:** of a
request must agree with the reply type it declares. The generator (crates/skylight-protocol/generator) writes most of these docs:
those of the declarations in a `generated.rs`, and texts that an `include_str!` of a `generated/NAME.txt` puts on the types that
are written by hand. They are checked in the same way. No such file is in the repository: this runs the generator, as a build
does, and `just show-generated` writes the files for a reader.
With --staged it reads the files as they are in Git's index, which is what a commit would have, and builds the generator from
there, in target/staged. Its target directory is target/staged-build and not the one of the checkout, because Cargo takes the two
generators for the same package, and would run the one that was built last. Prints each violation as
FILE:LINE and exits nonzero if there is one. It only reports; it does not rewrite the docs.
"""

import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

SOURCE = "crates/skylight-protocol/*/src/**/*"
GENERATOR = "sugarplum-skylight-protocol-generator"
SKIPPED = ("macros.rs", "tests.rs")  # The macros' own examples and patterns, and the tests.
# The labels in their order, and whether each is required.
REQUEST_LABELS = {"Client": False, "Request": True, "Reply": True, "Samples": True}
REPLY_LABELS = {"Layout": True, "Samples": False}
STARTS = {
    "Reply": (re.compile(r"none\b|a status\b|a boolean\b|\[`"), "`none`, `a status`, `a boolean` or a link to the reply"),
    "Samples": (re.compile(r"none\b|\d+\b"), "a number or `none`"),
    "Request": (re.compile(r"\d+ (?:to \d+ )?bytes\b"), "the size, as `40 bytes`"),
    "Layout": (re.compile(r"\d+ (?:to \d+ )?bytes\b"), "the size, as `40 bytes`"),
}
# The reply types a request may declare for each start of its **Reply:**; a link names the type itself. `none` is what
# the client waits for, and the server may send a status all the same.
DECLARED = {"none": ("()", "NoReply"), "a status": ("()",), "a boolean": ("bool",)}
INCLUDED = re.compile(r'\s*#\[doc = include_str!\(concat!\(env!\("OUT_DIR"\), "/([^"]+)"\)\)\]$')
END = re.compile(r"(?:\.|\*\(\w+\)\*)$")  # A period, or how we know it.
LABEL = re.compile(r"- \*\*(\w+):\*\*(?: (.*))?$")
REQUEST_SUMMARY = re.compile(r"`(\w+)` \((\d+)\): \S")
REPLY_SUMMARY = re.compile(r"The reply to \[`(\w+)`\](?:\([^)]*\))?: \S")
SHARED_SUMMARY = re.compile(r"The reply of the routines that \S")

ROUTINE = re.compile(r'id: MessageId\((\d+)\), name: "(\w+)"')
REQUEST_MACRO = re.compile(r"\s*(\w+) = (\d+) -> ([^{\n]*[^{\s])")
REPLY_MACRO = re.compile(r"\s*(\w+)\s+for (\w+), (\d+(?: to \d+)?) bytes")
TYPE = re.compile(r"pub (?:struct|enum) (\w+)")
IMPL = re.compile(r"impl(?:<.*?>)? (?:[\w:]+::)?(RequestMessage|ReplyMessage) for (\w+)")
ID = re.compile(r"const ID: \w+ = MessageId\((\d+)\)")
REPLY_TYPE = re.compile(r"^    type Reply = ([^;]+);", re.MULTILINE)


def doc_above(files, path, index):
    """(the line number of each line of the doc of the item at `index`, those lines), past the item's attributes. The lines of a
    text that the doc includes have the number of the attribute."""
    lines = files[path].splitlines()

    def is_doc(line):
        return line.lstrip().startswith("///") or INCLUDED.match(line)

    end = index
    while end and lines[end - 1].strip() and not is_doc(lines[end - 1]):
        if lines[end - 1].rstrip().endswith(("{", "}", ";")):
            return [index + 1], []
        end -= 1
    start = end
    while start and is_doc(lines[start - 1]):
        start -= 1
    numbers, doc = [], []
    for at in range(start, end):
        if included := INCLUDED.match(lines[at]):
            text = files.get(f"{path.partition('/src/')[0]}/src/{included[1]}", "")
            # The next line of the doc is a paragraph of its own, because the text ends with a line break.
            more = [*text.splitlines(), ""] if at + 1 < end else text.splitlines()
        else:
            more = [lines[at].strip()[3:].removeprefix(" ")]
        numbers += [at + 1] * len(more)
        doc += more
    return numbers or [index + 1], doc


def items(files):
    """Every request and reply, as dicts, and the violation of each one whose declaration can't be found."""
    found, missing, types, by_hand = [], [], {}, []
    for path, text in files.items():
        if Path(path).name in SKIPPED or not path.endswith(".rs"):
            continue
        lines = text.splitlines()

        def item(kind, name, index, **rest):
            numbers, doc = doc_above(files, path, index)
            return {"kind": kind, "name": name, "path": path, "lines": numbers, "doc": doc, **rest}

        for index, line in enumerate(lines):
            if line.strip() in ("request! {", "reply! {"):
                at = index + 1
                while at < len(lines) and lines[at].lstrip().startswith(("///", "#[")):
                    at += 1
                rest = "\n".join(lines[at : at + 3])
                if line.startswith("request") and (match := REQUEST_MACRO.match(rest)):
                    found.append(item("request", match[1], at, id=int(match[2]), reply=match[3]))
                elif line.startswith("reply") and (match := REPLY_MACRO.match(rest)):
                    found.append(item("reply", match[1], at, request=match[2], size=match[3]))
                else:
                    missing.append((path, at + 1, "can't read this declaration: teach scripts/check-mig-docs.py its form"))
            elif match := TYPE.match(line):
                types[match[1]] = item("type", match[1], index)
            elif match := IMPL.match(line):
                end = lines.index("}", index) if "}" in lines[index:] else len(lines)
                body = "\n".join(lines[index:end])
                by_hand.append((path, index + 1, match[1], match[2], ID.search(body), REPLY_TYPE.search(body)))
    for path, line, trait, name, number, reply in by_hand:
        if name not in types or (trait == "RequestMessage" and not (number and reply)):
            missing.append((path, line, f"can't find `pub struct {name}`, or its id or reply type in the `impl`"))
        elif trait == "RequestMessage":
            found.append({**types[name], "kind": "request", "id": int(number[1]), "reply": reply[1]})
        else:
            found.append({**types[name], "kind": "reply"})
    return found, missing


def split(doc):
    """(the summary, [(line offset, label or None, text)] of the list after it, the line offset of what is left)."""
    at = doc.index("") if "" in doc else len(doc)
    summary, bullets = " ".join(doc[:at]), []
    at += 1
    while at < len(doc) and doc[at]:
        if match := LABEL.match(doc[at]):
            bullets.append((at, match[1], match[2] or ""))
        elif doc[at].startswith("  ") and bullets:
            offset, label, text = bullets[-1]
            bullets[-1] = (offset, label, f"{text} {doc[at].strip()}".strip())
        else:
            bullets.append((at, None, doc[at]))
        at += 1
    return summary, bullets, at


def check_summary(item, summary, routines, requests):
    if item["kind"] == "request":
        apple = routines.get(item["id"], item["name"])
        match = REQUEST_SUMMARY.match(summary)
        if not match or (match[1], int(match[2])) != (apple, item["id"]):
            yield f"start with `` `{apple}` ({item['id']}): `` and what it does"
    elif match := REPLY_SUMMARY.match(summary):
        if match[1] != item.get("request", match[1]) or match[1] not in requests:
            yield f"it is not the reply to `{match[1]}`"
        elif f"[`{item['name']}`]" not in requests[match[1]]:
            yield f"link `{item['name']}` in the **Reply:** of `{match[1]}`"
    elif "request" in item or not SHARED_SUMMARY.match(summary):
        shared = "" if "request" in item else ", or with `The reply of the routines that `"
        yield f"start with ``The reply to [`{item.get('request', 'Request')}`]: `` and what it holds{shared}"


def agrees(text, declared):
    """Whether the text of a **Reply:** is about the reply type the request declares."""
    if match := re.match(r"\[`(\w+)`\]", text):
        return match[1] == declared.partition("<")[0]
    return any(text.startswith(start) and declared in types for start, types in DECLARED.items())


def check_item(item, routines, requests):
    """(line, message) for each violation of one item."""
    lines, doc = item["lines"], item["doc"]
    line = lines[0]
    if not doc:
        yield line, "it has no documentation"
        return
    summary, bullets, rest = split(doc)
    for message in check_summary(item, summary, routines, requests):
        yield line, message
    labels = REQUEST_LABELS if item["kind"] == "request" else REPLY_LABELS
    order = " ".join(f"**{label}:**" for label in labels)
    seen = []
    for offset, label, text in bullets:
        if label not in labels:
            yield lines[offset], f"after the summary comes a list of only {order}, with other text in paragraphs after it"
            continue
        seen.append(label)
        if label in STARTS and not STARTS[label][0].match(text):
            yield lines[offset], f"**{label}:** must start with {STARTS[label][1]}"
        elif label == "Reply" and not agrees(text, item["reply"]):
            yield lines[offset], f"**Reply:** does not agree with the declared reply, `{item['reply']}`"
        elif label == "Layout" and "size" in item and (size := text.partition(" bytes")[0]) != item["size"]:
            yield lines[offset], f"**Layout:** says {size} bytes, and `reply!` {item['size']}"
        if not END.search(text):
            yield lines[offset], f"end **{label}:** with a period, or with how we know it"
    if seen != [label for label in labels if label in seen]:
        yield line, f"put each label once, in the order {order}"
    for label, required in labels.items():
        if required and label not in seen:
            yield line, f"**{label}:** is missing"
    for offset in range(rest, len(doc)):
        if LABEL.match(doc[offset]):
            yield lines[offset], "keep the labels in one list, right after the summary"


def check(files):
    """Every violation in `files` (path -> text), as `FILE:LINE: message`, and the number of requests and replies."""
    routines = {int(number): name for text in files.values() for number, name in ROUTINE.findall(text)}
    found, violations = items(files)
    requests = {}
    for item in found:
        if item["kind"] == "request":
            bullets = split(item["doc"])[1]
            requests[item["name"]] = next((text for _, label, text in bullets if label == "Reply"), "")
    for item in found:
        for line, message in check_item(item, routines, requests):
            violations.append((item["path"], line, f"`{item['name']}`: {message}"))
    return [f"{path}:{line}: {message}" for path, line, message in sorted(violations)], len(found)


def read(root, target):
    """The files (path -> text) of the repository in `root`, and those that its generator writes, which is built in `target`."""
    with tempfile.TemporaryDirectory() as folder:
        command = ["cargo", "run", "--quiet", "--locked", "--package", GENERATOR, "--target-dir", target, "--", "--all", folder]
        done = subprocess.run(command, cwd=root, stderr=subprocess.PIPE, text=True)
        if done.returncode:
            sys.exit(done.stderr.strip())
        return {str(path.relative_to(base)): path.read_text() for base in (root, Path(folder)) for path in sorted(base.glob(SOURCE)) if path.suffix in (".rs", ".txt")}


def update(folder, wanted):
    """Make `folder` the same as `wanted`. A file that is the same already keeps its age, so that Cargo sees no change."""

    def files(base):
        return {path.relative_to(base) for path in base.rglob("*") if path.is_file()} if base.exists() else set()

    there = files(wanted)
    for path in files(folder) - there:
        (folder / path).unlink()
    for path in there:
        old, new = folder / path, wanted / path
        if not old.is_file() or old.read_bytes() != new.read_bytes():
            old.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(new, old)


def read_staged(root, target):
    """The same for what is in Git's index."""
    staged = target / "staged"
    with tempfile.TemporaryDirectory() as folder:
        subprocess.run(["git", "-C", root, "checkout-index", "--all", f"--prefix={folder}/"], check=True)
        update(staged, Path(folder))
    return read(staged, target / "staged-build")


SAMPLE_TABLE = 'Routine { id: MessageId(1), name: "GetPIDOf" }, Routine { id: MessageId(2), name: "Flush" },'
SAMPLE = """request! {
    /// `GetPIDOf` (1): a process.
    ///
    /// - **Client:** `SLSGetPIDOf`.
    /// - **Request:** 40 to 80 bytes.
    /// - **Reply:** [`GetPidOfReply`](super::GetPidOfReply), or status 1000
    ///   for none.
    /// - **Samples:** 3.
    ///
    /// More about it.
    #[derive(Copy)]
    GetPidOf = 1 -> GetPidOfReply {
        /// The window.
        wid: WindowId,
    }
}

/// `Flush` (2): draw.
///
/// - **Request:** 40 bytes.
/// - **Reply:** none.
/// - **Samples:** none; the layout is from the stub.
#[derive(Clone)]
pub struct Flush {
}

reply! {
    /// The reply to [`GetPidOf`](super::GetPidOf): the process.
    ///
    /// - **Layout:** 40 bytes: a status and the process.
    GetPidOfReply
        for GetPidOf, 40 bytes
}

/// The reply of the routines that return a flag.
///
/// - **Layout:** 40 bytes: a status and the flag.
pub struct FlagReply<R> {
}

impl RequestMessage for Flush {
    /// Its number.
    const ID: MessageId = MessageId(2);
    type Reply = ();
}

impl<R: RequestMessage> ReplyMessage for FlagReply<R> {
}
"""


def self_test():
    def run(old="", new=""):
        assert old in SAMPLE, old
        return check({"table.rs": SAMPLE_TABLE, "a/replies.rs": SAMPLE.replace(old, new, 1)})

    assert run() == ([], 4), run()
    ports = " GetPidOfReply\n    ports {\n        /// The port.\n        port: MoveSend,\n    }\n    body {"
    assert run(" GetPidOfReply {", ports) == ([], 4), run(" GetPidOfReply {", ports)
    cases = [
        ("`GetPIDOf` (1)", "`GetPidOf` (1)", 2, "start with `` `GetPIDOf` (1): ``"),
        ("`GetPIDOf` (1)", "`GetPIDOf` (1, 3 samples)", 2, "start with"),
        ("`Flush` (2)", "`Flush` (3)", 18, "start with"),
        ("    /// - **Samples:** 3.\n", "", 2, "**Samples:** is missing"),
        ("/// - **Reply:** none.\n", "", 18, "**Reply:** is missing"),
        ("**Reply:** none.", "**Reply:** never answered.", 21, "must start with `none`"),
        ("    /// - **Request:** 40 to 80 bytes.\n", "", 2, "**Request:** is missing"),
        ("**Request:** 40 bytes", "**Request:** a word", 20, "must start with the size"),
        ("**Samples:** 3", "**Samples:** some", 8, "must start with a number"),
        ("Samples:** 3.", "Samples:** 3", 8, "with a period"),
        ("**Client:**", "**Overlay:**", 4, "a list of only"),
        ("- **Client:** `SLSGetPIDOf`.", "Client: `SLSGetPIDOf`.", 4, "a list of only"),
        ("    /// More about it.", "    /// - **Client:** x.", 10, "in one list"),
        ("/// - **Reply:** none.\n", "/// - **Samples:** 1.\n/// - **Reply:** none.\n", 18, "in the order"),
        ("or status 1000\n", "or\n    ///\n    /// status 1000\n", 6, "with a period"),
        ("The reply to [`GetPidOf`]", "The reply to [`Flush`]", 28, "not the reply to `Flush`"),
        ("The reply to [`GetPidOf`](super::GetPidOf)", "The reply", 28, "start with ``The reply to [`GetPidOf`]"),
        ("[`GetPidOfReply`](super::GetPidOfReply)", "a status", 28, "link `GetPidOfReply`"),
        ("40 bytes: a status and the process", "44 bytes: a status and the process", 30, "says 44 bytes, and `reply!` 40"),
        ("GetPidOf, 40 bytes", "GetPidOf, 40 to 80 bytes", 30, "says 40 bytes, and `reply!` 40 to 80"),
        ("The reply of the routines", "A reply of the routines", 35, "or with `The reply of"),
        ("pub struct Flush {", "struct Flush {", 41, "can't find `pub struct Flush`"),
        ("40 bytes: a status and the flag", "a status and the flag", 37, "must start with the size"),
        ("GetPidOf = 1 -> GetPidOfReply {", "GetPidOf = 1 {", 12, "can't read this declaration"),
        ("-> GetPidOfReply {", "-> bool {", 6, "the declared reply, `bool`"),
        ("-> GetPidOfReply {", "-> bool\n    ports { port: MoveSend }\n    body {", 6, "the declared reply, `bool`"),
        ("**Reply:** none.", "**Reply:** a boolean.", 21, "the declared reply, `()`"),
        ("    type Reply = ();\n", "", 41, "or its id or reply type"),
        ("///\n/// - **Request:** 40 bytes.\n/// - **Reply:** none.\n/// - **Samples:** none; the layout is from the stub.\n", "", 18, "is missing"),
    ]
    for old, new, line, message in cases:
        found, _ = run(old, new)
        assert any(f.startswith(f"a/replies.rs:{line}: ") and message in f for f in found), (new, found)

    # A text that is included is part of the doc, and a statement can end with how we know it.
    source = """#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/Flush.txt"))]
/// Ours.
#[derive(Clone)]
pub struct Flush {
}

impl RequestMessage for Flush {
    const ID: MessageId = MessageId(2);
    type Reply = ();
}
"""
    text = """`Flush` (2): draws.

- **Request:** 40 bytes.
- **Reply:** a status:
  - 1000 if there is none. *(binary)*
  - 1001 if there is another. *(recorded)*
- **Samples:** none.

# On the wire

- `window`: the window.
"""
    files = {"table.rs": SAMPLE_TABLE, "a/src/part/requests.rs": source, "a/src/generated/Flush.txt": text}
    assert check(files) == ([], 1), check(files)
    for old, new, message in [
        ("`Flush` (2)", "`Flush` (3)", "a/src/part/requests.rs:1: `Flush`: start with"),
        ("- **Samples:** none.\n", "", "**Samples:** is missing"),
        ("*(recorded)*", "(recorded)", "with how we know it"),
        ("- `window`: the window.", "- **Reply:** none.", "in one list"),
    ]:
        found, _ = check(files | {"a/src/generated/Flush.txt": text.replace(old, new, 1)})
        assert any(message in line for line in found), (new, found)
    found, _ = check({path: text for path, text in files.items() if not path.endswith(".txt")})
    assert found, "a text that is not there"

    with tempfile.TemporaryDirectory() as folder:
        old, new = Path(folder, "old"), Path(folder, "new")
        for base, texts in ((old, {"a/same": "1", "a/changed": "2", "gone": "3"}), (new, {"a/same": "1", "a/changed": "4", "b/new": "5"})):
            for path, text in texts.items():
                (base / path).parent.mkdir(parents=True, exist_ok=True)
                (base / path).write_text(text)
        os.utime(old / "a/same", (1, 1))
        update(old, new)
        assert {path.relative_to(old).as_posix(): path.read_text() for path in old.rglob("*") if path.is_file()} == {"a/same": "1", "a/changed": "4", "b/new": "5"}
        assert (old / "a/same").stat().st_mtime == 1, "a file that did not change is new"
    print("self-test ok", file=sys.stderr)


def main():
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    if sys.argv[1:] not in ([], ["--staged"]):
        sys.exit(__doc__)
    root = Path(__file__).resolve().parent.parent
    target = Path(os.environ.get("CARGO_TARGET_DIR") or root / "target").absolute()
    violations, count = check((read_staged if sys.argv[1:] else read)(root, target))
    for violation in violations:
        print(violation)
    print(f"{count} requests and replies, {len(violations)} violations", file=sys.stderr)
    return 1 if violations or not count else 0


if __name__ == "__main__":
    sys.exit(main())
