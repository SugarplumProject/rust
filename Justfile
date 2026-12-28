set positional-arguments

# Apple's: a GNU ar earlier in PATH writes archives that Apple's linker rejects.
export AR := "/Library/Developer/CommandLineTools/usr/bin/ar"
export RANLIB := "/Library/Developer/CommandLineTools/usr/bin/ranlib"

# Cargo does not see that a file changed if its mtime is old (scripts/protocol_inputs.py). Without Python or the
# definitions it is empty, for the recipes that need neither.
export SUGARPLUM_BUILD_GENERATOR_HASH := `if command -v python3 >/dev/null; then python3 -B scripts/protocol_inputs.py || true; fi`

mac := "--target x86_64-apple-darwin --workspace --exclude sugarplum-windowserver"

# List available recipes
default:
    @just --list

# Run every check that works on macOS; `just test-linux` covers the compositor and its crates on Linux
check: check-quick check-cargo

# The checks that take seconds: links, formatting, Cargo manifests, and the docs and generated code of the MIG messages
check-quick: check-links
    cargo fmt --all -- --check
    python3 scripts/check-cargo-manifests.py --self-test
    python3 scripts/check-cargo-manifests.py
    python3 scripts/check-mig-docs.py --self-test
    python3 scripts/check-mig-docs.py
    python3 -B scripts/protocol_inputs.py --self-test
    python3 -B scripts/generate-protocol.py --self-test
    python3 -B scripts/generate-protocol.py --check
    python3 -B scripts/place-generated-sources.py --self-test
    @version=$(rustc -V | cut -d' ' -f2); grep -q -- "--default-toolchain $version " crates/windowserver/Dockerfile.build || { echo "crates/windowserver/Dockerfile.build does not install rustc $version, the version of this shell" >&2; exit 1; }

# Write the generated code and documentation to look at, formatted. A build makes its own, which nobody has to run this for
show-generated out="dist/generated":
    @if [[ "$1" == dist/generated ]]; then rm -rf "$1"; fi
    python3 -B scripts/generate-protocol.py --all "$1" --format
    @echo "The files are in $1, each where it would be in the repository."

# What the commit hook runs
check-commit: check-quick

# Clippy, the tests and rustdoc of the crates that build on macOS
check-cargo: clippy test check-docs

# Clippy for the crates that build on macOS; the push hook runs it
clippy:
    cargo clippy {{ mac }} --all-targets -- -D warnings

# The tests of the crates that build on macOS. Nothing else should run beside the relay's, which counts port names
test:
    cargo test {{ mac }}
    # Natively, to count the relay's port names: under Rosetta some appear that are not its own (SugarplumProject/sugarplum#126).
    cargo test -p sugarplum-mach-relay --test relay

# Rustdoc of the crates that build on macOS, without keeping it
check-docs:
    RUSTDOCFLAGS="-D warnings" cargo doc --locked {{ mac }} --no-deps --document-private-items

# Check the links between the files and to their headings; `just check-links --web` also checks web links
check-links mode="":
    #!/usr/bin/env bash
    set -euo pipefail
    offline=(--offline)
    case "{{ mode }}" in
        '') ;;
        --web) offline=() ;;
        *) echo 'Usage: just check-links [--web]' >&2; exit 2 ;;
    esac
    files=()
    while IFS= read -r -d '' file; do
        if [[ -f $file ]]; then files+=("$file"); fi
    done < <(git ls-files -coz --exclude-standard -- '*.md')
    if ((${#files[@]} == 0)); then echo 'check-links: git listed no Markdown files' >&2; exit 1; fi
    lychee "${offline[@]}" --include-fragments --no-progress -- "${files[@]}"

# Build the API documentation as https://sugarplumproject.github.io/rust/ has it into dist/docs, on macOS with Docker for the Linux section
docs:
    scripts/build-docs.sh macos dist/docs-macos
    scripts/build-windowserver.sh --docs dist/docs-linux
    scripts/build-docs.sh join dist/docs-linux dist/docs-macos dist/docs

# Cross-compile the compositor for Debian x86_64 in Docker: [--rebuild-image | --check | --test | --docs] [OUT]
build-windowserver *args:
    bash scripts/build-windowserver.sh "$@"

# Clippy, rustdoc and the tests of the compositor and its crates for Linux, in Docker
test-linux:
    bash scripts/build-windowserver.sh --test

# Build and check the layer readback library and the Mach relay on macOS
build-mach-o out="dist/mach-o":
    bash scripts/build-mach-o.sh "$1"

# Use the Git hooks in scripts/git-hooks (once per clone): `check-commit` before a commit, Clippy before a push from macOS
install-git-hooks:
    git config core.hooksPath scripts/git-hooks
