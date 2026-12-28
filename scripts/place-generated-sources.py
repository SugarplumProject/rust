#!/usr/bin/env python3
"""Put rustdoc's pages of generated source files beside those of the other source files.

Usage: python3 scripts/place-generated-sources.py DOCS | --self-test
Rustdoc files the page of a source outside of its crate under the whole path, and the generated ones are in the `OUT_DIR` of
their crate. So the pages would have a path of the computer that built them, and an address that changes. This moves
`src/CRATE/…/build/…/out/requests/generated.rs.html` to `src/CRATE/requests/generated.rs.html`, with the links to it and in it,
and fails if a page still has such a path. scripts/build-docs.sh runs it.
"""

import re
import sys
import tempfile
from pathlib import Path

OUT_DIR = re.compile(r"/.*/build/[^/]+/(?:[0-9a-f]+/)?out(?=/)")


def place(docs):
    """Move the pages, and give how many there are."""
    sources, places, folders = docs / "src", {}, set()
    for page in sorted(sources.rglob("*.html")):
        crate, _, rest = str(page.relative_to(sources)).partition("/")
        if found := OUT_DIR.match(f"/{rest}"):
            new = sources / crate / f"/{rest}"[found.end() + 1 :]
            if new.exists() or new in places.values():
                raise ValueError(f"{new}: two sources have this page")
            places[page] = new
            folders.add((crate, found[0]))
    for page, new in places.items():
        up, less = ("../" * (len(path.relative_to(docs).parts) - 1) for path in (page, new))
        text = page.read_text()
        new.parent.mkdir(parents=True, exist_ok=True)
        new.write_text(re.sub(rf'(?<![./]){re.escape(up)}(?!\.\./)', less, text))
        page.unlink()
        for folder in page.parents:
            if any(folder.iterdir()):
                break
            folder.rmdir()
    for page in docs.rglob("*.html"):
        text = page.read_text()
        changed = text
        for crate, folder in folders:
            changed = changed.replace(f"{crate}{folder}/", f"{crate}/").replace(f"`{folder}/", "`OUT_DIR/")
        if changed != text:
            page.write_text(changed)
    for path in docs.rglob("*"):
        if path.is_file() and re.search(rb"/debug/build/|/release/build/", path.read_bytes()):
            raise ValueError(f"{path} has a path of the build")
    return len(places)


def self_test():
    out = "/tmp/a-b/target/debug/build/one-two/0a1b/out"
    with tempfile.TemporaryDirectory() as folder:
        docs = Path(folder)
        page = docs / f"src/one_two{out}/part/generated.rs.html"
        page.parent.mkdir(parents=True)
        up = "../" * (len(page.relative_to(docs).parts) - 1)
        page.write_text(f'<meta content="Source of the Rust file `{out}/part/generated.rs`."><a href="{up}one_two/x.html" data-root="{up}">')
        mine = docs / "src/one_two/lib.rs.html"
        mine.write_text("mine")
        item = docs / "one_two/part/struct.A.html"
        item.parent.mkdir(parents=True)
        item.write_text(f'<a href="../../src/one_two{out}/part/generated.rs.html#1-2">')
        assert place(docs) == 1
        assert sorted(path.name for path in (docs / "src/one_two").iterdir()) == ["lib.rs.html", "part"]
        moved = (docs / "src/one_two/part/generated.rs.html").read_text()
        assert moved == '<meta content="Source of the Rust file `OUT_DIR/part/generated.rs`."><a href="../../../one_two/x.html" data-root="../../../">', moved
        assert item.read_text() == '<a href="../../src/one_two/part/generated.rs.html#1-2">', item.read_text()
        assert place(docs) == 0
        item.write_text("in /x/debug/build/y")
        try:
            place(docs)
        except ValueError as problem:
            assert "struct.A.html" in str(problem)
        else:
            raise AssertionError("a path of the build was not found")
    print("self-test ok", file=sys.stderr)


def main():
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    if len(sys.argv) != 2 or not Path(sys.argv[1], "src").is_dir():
        sys.exit(__doc__)
    try:
        print(f"{place(Path(sys.argv[1]))} pages of generated sources", file=sys.stderr)
    except ValueError as problem:
        sys.exit(f"place-generated-sources: {problem}")


if __name__ == "__main__":
    main()
