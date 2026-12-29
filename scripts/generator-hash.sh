#!/usr/bin/env bash
# Print a hash of everything that the generated code of the sugarplum-skylight-protocol crates depends on.
# Usage: generator-hash.sh [--self-test]
# It covers the names and the contents of the generator's sources and settings, the build script that runs it, and the crates'
# manifests, because the documentation of a crate can only link to the crates that it depends on. And the definitions of the
# messages with their table, if SUGARPLUM_HARNESS_MIG_DEFINITIONS names their folder. Where the files are and how old they are
# makes no difference, so a copy in the Nix store has the same hash.
# Cargo only sees that a file is newer than the last build, so one that was put back with its old mtime would leave the previous
# code. The build script (crates/skylight-protocol/build.rs) runs again if SUGARPLUM_BUILD_GENERATOR_HASH changes, and the
# Justfile, the development shell and build-windowserver.sh set that to this hash.
# It has to work with the Bash 3.2 of macOS, and without Python.
set -euo pipefail
export LC_ALL=C

die() { echo "generator-hash: $*" >&2; exit 1; }

sha256=(sha256sum)
command -v sha256sum >/dev/null || sha256=(shasum -a 256)

# The names of the files, relative to the repository. flake.nix copies these for the development shell, so it has to know of a
# new one.
inputs() {
    printf 'crates/skylight-protocol/%s\n' build.rs generate.toml &&
        find crates/skylight-protocol/generator/src -type f -name '*.rs' &&
        find crates -mindepth 2 -maxdepth 3 -type f -name Cargo.toml
}

# Hashes the files that standard input names, each with its name.
each() { sort | tr '\n' '\0' | xargs -0 "${sha256[@]}"; }

digest() { # ROOT [DEFINITIONS]
    local definitions=${2:-} files
    # `set -e` does nothing in front of `||`, so each step names the next.
    files=$(cd "$1" && inputs | each) || die "can't read all files in $1"
    if [[ -n $definitions ]]; then
        [[ -d $definitions ]] || die "SUGARPLUM_HARNESS_MIG_DEFINITIONS: there is no folder $definitions"
        files+=$'\ndefinitions\n'$(
            cd "$definitions" &&
                find . -type f \( -name '*.sky' -o -name '*.toml' \) | each &&
                cd .. &&
                find . -maxdepth 1 -name '*.tsv' | each
        ) || die "can't read all files in $definitions"
    fi
    "${sha256[@]}" <<< "$files" | cut -d' ' -f1
}

self_test() {
    local folder before file seen=()
    folder=$(mktemp -d)
    # shellcheck disable=SC2064 # the name as it is now
    trap "rm -rf '$folder'" EXIT
    local one=$folder/one two=$folder/two\ with\ a\ space
    mkdir -p "$one"/crates/{plain,skylight-protocol/{generator/src/text,window}} "$one/data/definitions/types"
    # One name for each kind of file.
    for file in crates/{plain,skylight-protocol/{generator,window}}/Cargo.toml crates/skylight-protocol/{build.rs,generate.toml} \
        crates/skylight-protocol/generator/src/{lib,text/words}.rs data/{table.tsv,definitions/{recordings.toml,types/One.sky}}; do
        echo "$file" > "$one/$file"
    done
    cp -R "$one" "$two"
    # Another age, and files that nothing generates from.
    find "$two" -type f -exec touch -t 200001010000 {} +
    echo other > "$two/crates/plain/lib.rs"
    echo other > "$two/data/definitions/README.md"
    before=$(digest "$one" "$one/data/definitions")
    [[ ${#before} -eq 64 && $(digest "$two" "$two/data/definitions") == "$before" ]] || die 'the place or the age of the files counts'
    seen=("$before" "$(digest "$one")")
    # Every file counts, and its name does.
    while IFS= read -r file; do
        echo more >> "$two/$file"
        seen+=("$(digest "$two" "$two/data/definitions")")
        cp "$one/$file" "$two/$file"
    done < <(cd "$one" && find . -type f)
    mv "$two/data/definitions/types/One.sky" "$two/data/definitions/types/Two.sky"
    seen+=("$(digest "$two" "$two/data/definitions")")
    [[ ${#seen[@]} -eq 13 && $(printf '%s\n' "${seen[@]}" | sort -u | wc -l) -eq 13 ]] || die "a change has the same hash: ${seen[*]}"
    # A file that is missing has no hash.
    rm "$two/crates/skylight-protocol/generate.toml"
    if (digest "$two") >/dev/null 2>&1; then die 'a missing file has a hash'; fi
    if (digest "$one" "$one/none") >/dev/null 2>&1; then die 'missing definitions have a hash'; fi
    echo 'generator-hash: self-test ok' >&2
}

case $*:$# in
    :0) digest "$(dirname "$0")/.." "${SUGARPLUM_HARNESS_MIG_DEFINITIONS:-}" ;;
    --self-test:1) self_test ;;
    *) sed -n '3s/^# //p' "$0" >&2; exit 2 ;;
esac
