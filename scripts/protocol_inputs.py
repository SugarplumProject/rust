#!/usr/bin/env python3
"""The files that the generated code depends on, and a hash of them. The build script and the hash use this list.

Usage: python3 scripts/protocol_inputs.py [--list | --self-test]
Without an argument it prints the hash. It covers the name and the contents of each file, and the contents of the definitions
that SUGARPLUM_HARNESS_MIG_DEFINITIONS names, if it is set. Where the files are and how old they are makes no difference, so a
copy in the Nix store has the same hash. With --list it prints the files, relative to the repository, and not the definitions.
Cargo only sees that a file is newer than the last build, so one that was put back with its old mtime would leave the previous
code. The build script (crates/skylight-protocol/build.rs) runs again if SUGARPLUM_BUILD_GENERATOR_HASH changes, and the
Justfile, the development shell and scripts/build-windowserver.sh set that to this hash.
"""

import hashlib
import os
import sys
import tempfile
from pathlib import Path

VARIABLE = "SUGARPLUM_HARNESS_MIG_DEFINITIONS"
# The generator, its settings, the build script that runs it, and the manifests, because the documentation of a crate can only
# link to the crates that it depends on. flake.nix copies these for the development shell, so it has to know of a new one.
INPUTS = (
    "scripts/generate-protocol.py",
    "scripts/protocol_*",
    "crates/skylight-protocol/generate.toml",
    "crates/skylight-protocol/build.rs",
    "crates/*/Cargo.toml",
    "crates/skylight-protocol/*/Cargo.toml",
)


def inputs(root):
    """The names of the files, sorted. A name without a `*` is there even if the file is not, so that reading it fails."""
    names = {name for name in INPUTS if "*" not in name}
    return sorted(names.union(path.relative_to(root).as_posix() for name in INPUTS if "*" in name for path in root.glob(name)))


def digest(root, definitions):
    files = [(name, root / name) for name in inputs(root)]
    if definitions:
        files.append(("definitions", Path(definitions)))
    result = hashlib.sha256()
    for name, path in files:
        for part in (name.encode(), path.read_bytes()):
            result.update(len(part).to_bytes(8, "big") + part)  # The length keeps apart what follows each other.
    return result.hexdigest()


def self_test():
    def write(root, files):
        for name, text in files.items():
            (root / name).parent.mkdir(parents=True, exist_ok=True)
            (root / name).write_text(text)
        return root

    files = {name.replace("*", "one"): name for name in INPUTS}
    with tempfile.TemporaryDirectory() as folder:
        one, two = (write(Path(folder, name), files) for name in ("one", "two"))
        write(two, {"scripts/other.py": "", "crates/one/src/lib.rs": "", "Cargo.toml": ""})
        os.utime(two / INPUTS[0], (1, 1))
        definitions = write(one, {"definitions.json": "{}"}) / "definitions.json"
        assert inputs(one) == inputs(two) == sorted(files), inputs(two)
        before = digest(one, None)
        assert digest(two, None) == before
        seen = {before, digest(one, definitions)}
        for name, text in files.items():
            age = (two / name).stat()
            (two / name).write_text(f"{text}.")
            os.utime(two / name, ns=(age.st_atime_ns, age.st_mtime_ns))
            seen.add(digest(two, None))
            (two / name).write_text(text)
        assert digest(two, None) == before
        # The end of one file is not the start of the next, and a name is not contents.
        for moved in ({"a": "b", "c": ""}, {"a": "", "c": "b"}, {"ab": "", "c": ""}):
            for path in two.glob("scripts/protocol_*"):
                path.unlink()
            seen.add(digest(write(two, {f"scripts/protocol_{name}": text for name, text in moved.items()}), None))
        definitions.write_text("{ }")
        seen.add(digest(one, definitions))
        assert len(seen) == len(files) + 6, len(seen)
        (two / INPUTS[0]).unlink()
        for root, named in ((one, one / "none.json"), (two, None)):
            try:
                digest(root, named)
            except FileNotFoundError:
                continue
            raise AssertionError("a missing file has a hash")
    print("self-test ok", file=sys.stderr)


def main():
    root = Path(__file__).resolve().parent.parent
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    if sys.argv[1:] not in ([], ["--list"]):
        sys.exit(__doc__)
    try:
        print("\n".join(inputs(root)) if sys.argv[1:] else digest(root, os.environ.get(VARIABLE)))
    except OSError as problem:
        sys.exit(f"protocol_inputs: can't read {problem.filename}: {problem.strerror}")


if __name__ == "__main__":
    main()
