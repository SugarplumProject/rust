"""Where the files of generate-protocol.py go, and the checks that the crates include them and that Git has none of them.

A file is called what it would be called in the repository: `crates/skylight-protocol/window/src/lists/requests/generated.rs`. The
build script of a crate has its files in `OUT_DIR` instead, without the crate and `src/`."""

import re
import subprocess
import tempfile
from pathlib import Path

NAMES = ("*generated.rs", "*generated/*.txt")  # The files that only a build has.
INCLUDED = re.compile(r'\binclude(?:_str)?!\(\s*concat!\(\s*env!\("OUT_DIR"\),\s*"/([^"]+)",?\s*\),?\s*\)')
MODULE = re.compile(r"^\s*(?:pub(?:\([^)]*\))? )?mod (\w+);", re.M)


def crate_of(path):
    return re.split("/(?:src|tests)/", path)[0]


def in_out_dir(path):
    """Where a file is below the `OUT_DIR` of its crate."""
    return path.removeprefix(f"{crate_of(path)}/").removeprefix("src/")


def of_crate(crate, files):
    """The files of one crate, by their place below its `OUT_DIR`."""
    return {in_out_dir(path): text for path, text in files.items() if crate_of(path) == crate}


def clear(folder):
    """Remove the generated files of an earlier build. Cargo keeps `OUT_DIR`, so one that is no longer made would still be included."""
    for path in [*folder.rglob("generated.rs"), *folder.rglob("generated/*.txt")]:
        path.unlink()


def write(files, folder):
    for path, text in files.items():
        (folder / path).parent.mkdir(parents=True, exist_ok=True)
        (folder / path).write_text(text)


def rustfmt(folder, files, edition):
    """Format the files for a reader. A build does without it."""
    subprocess.run(["rustfmt", "--edition", edition, *(folder / path for path in files if path.endswith(".rs"))], check=True)


def without_comments(text):
    """Rust without the comments that can hide a line."""
    return re.sub(r"/\*.*?\*/", "", re.sub(r"^\s*//.*$", "", text, flags=re.M), flags=re.S)


def built(root, crate):
    """The text of the source files that a crate builds: its roots, its tests, and every module that one of them declares."""
    waiting = [path for path in (root / crate).rglob("*.rs") if path.name in ("lib.rs", "main.rs")]
    found = {}
    while waiting:
        path = waiting.pop()
        if path in found:
            continue
        found[path] = text = without_comments(path.read_text())
        below = path.parent if path.name in ("lib.rs", "main.rs") else path.with_suffix("")
        waiting += [each for name in MODULE.findall(text) if (each := below / f"{name}.rs").is_file()]
    return found


def not_included(root, files):
    """The files that no source file of their crate includes, and what a source file includes that is not made, a line for each."""
    manifests = {str(path.parent.relative_to(root)) for path in (root / "crates").rglob("Cargo.toml")}
    for crate in sorted(manifests | {crate_of(path) for path in files}):
        sources = {path: INCLUDED.findall(text) for path, text in built(root, crate).items()}
        included = {name for names in sources.values() for name in names}
        own = {in_out_dir(path): path for path in files if crate_of(path) == crate}
        for name in sorted(set(own) - included):
            yield f"{own[name]}: no source file that {crate} builds includes it"
        for path, names in sorted(sources.items()):
            for name in sorted(set(names) - set(own)):
                yield f"{path.relative_to(root)}: it includes {name}, which the generator does not make"


def committed(root):
    """The generated files that Git has, a line for each. One that is deleted and only not staged yet is fine."""

    def git(*arguments):
        done = subprocess.run(["git", "-C", str(root), *arguments], capture_output=True, text=True)
        if done.returncode > 1 or done.stderr:
            raise OSError(done.stderr.strip())
        return done.stdout.splitlines()

    marked = git("grep", "--cached", "-lE", "^(//|#).*@generated", "--", "*.rs")
    for path in sorted({*git("ls-files", "--", *NAMES), *marked}):
        if (root / path).exists():
            yield f"{path}: a build writes the generated files, and Git should have none"


def self_test():
    files = ["crates/a/src/generated/One.txt", "crates/a/src/part/generated.rs", "crates/a/tests/all/generated.rs", "crates/a/src/lost/generated.rs", "crates/a/src/generated.rs"]
    texts = dict.fromkeys([*files, "crates/a-b/src/generated.rs"], "")
    assert list(of_crate("crates/a", texts))[:3] == ["generated/One.txt", "part/generated.rs", "tests/all/generated.rs"]
    assert list(of_crate("crates/a-b", texts)) == ["generated.rs"]
    sources = {
        "src/lib.rs": 'mod part;\npub(crate) mod deep;\n// mod lost;\n#[doc = include_str!(concat!(env!("OUT_DIR"), "/generated/One.txt"))]\nstruct One;\n',
        "src/part.rs": 'mod generated {\n    include!(concat!(\n        env!("OUT_DIR"),\n        "/part/generated.rs"\n    ));\n}\n',
        "src/lost.rs": 'include!(concat!(env!("OUT_DIR"), "/lost/generated.rs"));\n',
        "src/deep.rs": '/*\ninclude!(concat!(env!("OUT_DIR"), "/generated.rs"));\n*/\n',
        "tests/all/main.rs": "mod names;\n",
        "tests/all/names.rs": 'include!(concat!(env!("OUT_DIR"), "/tests/all/generated.rs"));\n',
    }
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        write({f"crates/a/{path}": text for path, text in sources.items()}, root)
        found = [line.partition(":")[0] for line in not_included(root, files)]
        assert found == ["crates/a/src/generated.rs", "crates/a/src/lost/generated.rs"], found
        found = list(not_included(root, [path for path in files if "One" not in path and "lost" not in path and path != files[-1]]))
        assert found == ["crates/a/src/lib.rs: it includes generated/One.txt, which the generator does not make"], found
        (root / "crates/a/Cargo.toml").write_text("")
        assert len(list(not_included(root, []))) == 3  # Also of a crate that has no generated file left.
        out = root / "out"
        write({"generated/Old.txt": "", "part/generated.rs": "", "kept.txt": ""}, out)
        clear(out)
        assert [path.name for path in out.rglob("*") if path.is_file()] == ["kept.txt"]
        write({path: "// Written.\n" for path in files} | {"crates/a/src/table.rs": "// @generated by a tool.\n", "crates/a/src/mine.rs": '"@generated"'}, root)
        for arguments in (["init", "-q"], ["add", "-A"]):
            subprocess.run(["git", "-C", folder, *arguments], check=True)
        found = [line.partition(":")[0] for line in committed(root)]
        assert found == sorted([*files, "crates/a/src/table.rs"]), found
        (root / files[0]).unlink()
        assert len(list(committed(root))) == len(files)
