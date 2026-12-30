#!/usr/bin/env bash
# Cross-build the compositor for x86_64 Debian 13 in Docker, as OUT/sugarplum-windowserver.
# Usage: build-windowserver.sh [--rebuild-image | --check | --test | --docs | --command] [OUT]
#   OUT      is dist/windowserver in this repository by default.
#   --check  runs Clippy and rustdoc with warnings as errors on the compositor and
#            its crates for Linux, and writes their test binaries to OUT/tests/
#            to run elsewhere. The macOS checks cannot build the compositor.
#   --test   does what --check does, then runs each test binary in a linux/amd64 container (emulated on an arm64 Mac; image
#            `sugarplum/windowserver-test:debian13` from crates/windowserver/Dockerfile.test, built once and cached), prints
#            each binary's result line and exits nonzero if any binary fails. The recordings test runs too when
#            SUGARPLUM_HARNESS_MIG_RECORDINGS names the directory of recorded scenarios. `just test-linux` runs it.
#   --command  builds the `sugarplum` command instead, as OUT/sugarplum. In a run of its own, because Cargo would build the crates that
#            both use with the features that either of them needs.
#   --docs   writes the Linux section of the API documentation to OUT (build-docs.sh). `just docs` runs it.
# Each checkout has a Docker volume of its own for what Cargo builds, sugarplum-ws-target-HASH. Cargo compares only mtimes, so
# in a shared one it would take what another checkout built for its own. A run removes the volumes of checkouts that are gone.
# A second build of the same checkout waits for the first. Only the tests of --test run without that lock, so don't start
# another --check or --test with the same OUT until they are done: it replaces OUT/tests.
# In every mode SUGARPLUM_HARNESS_MIG_DEFINITIONS must name the folder with the definitions of the messages, as it does in the
# development shell, because the build generates code from them. Their table is the .tsv file beside the folder.
set -Eeuo pipefail

usage() { sed -n '3s/^# //p' "$0" >&2; exit 2; }
die() { echo "build-windowserver: $*" >&2; exit 1; }

ROOT="$(cd "$(dirname "$0")/.." && pwd -P)"
IMAGE="sugarplum/windowserver-build:debian13"
CRATE_DIR="$ROOT/crates/windowserver"
LABEL=org.sugarplum.checkout  # Of a volume: the checkout that it belongs to.

mode=
case "${1:-}" in
    --rebuild-image | --check | --test | --docs | --command) mode=$1; shift ;;
    -*) usage ;;
esac
[[ $# -le 1 ]] || usage
if [[ $# -eq 1 && -z $1 ]]; then usage; fi
OUT_DIR=${1:-"$ROOT/dist/windowserver"}
recordings=${SUGARPLUM_HARNESS_MIG_RECORDINGS:-}
if [[ -n $recordings ]]; then
    [[ -d $recordings ]] || die "SUGARPLUM_HARNESS_MIG_RECORDINGS: there is no directory $recordings"
    recordings=$(cd "$recordings" && pwd)
fi
# The path is resolved because the container has no Nix store.
definitions=${SUGARPLUM_HARNESS_MIG_DEFINITIONS:-}
[[ -n $definitions ]] ||
    die "this needs SUGARPLUM_HARNESS_MIG_DEFINITIONS, which the development shell sets: nix develop -c $0${mode:+ $mode}"
[[ -d $definitions && -r $definitions ]] ||
    die "SUGARPLUM_HARNESS_MIG_DEFINITIONS: there is no readable folder $definitions"
definitions=$(realpath "$definitions")
definitions_mount=(-v "$definitions:/mig/definitions:ro" -e SUGARPLUM_HARNESS_MIG_DEFINITIONS=/mig/definitions)
for table in "${definitions%/*}"/*.tsv; do
    [[ -f $table ]] || die "SUGARPLUM_HARNESS_MIG_DEFINITIONS: there is no .tsv file with the table beside $definitions"
    definitions_mount+=(-v "$table:/mig/${table##*/}:ro")
done
# Not the one of the environment, which can be of other files.
generator_hash=$(SUGARPLUM_HARNESS_MIG_DEFINITIONS=$definitions bash "$ROOT/scripts/generator-hash.sh")
mkdir -p "$OUT_DIR"
OUT_DIR=$(cd "$OUT_DIR" && pwd)

docker volume ls --filter "label=$LABEL" --format "{{.Name}} {{.Label \"$LABEL\"}}" |
    while IFS= read -r volume; do
        checkout=${volume#* }
        volume=${volume%% *}
        if [[ -e $checkout/Cargo.toml ]]; then continue; fi
        # Another run can be using it, or have removed it.
        if docker volume rm "$volume" >/dev/null 2>&1; then
            echo "build-windowserver: removed the volume $volume, because $checkout no longer exists" >&2
        fi
    done || true
target_volume=sugarplum-ws-target-$(printf %s "$ROOT" | git hash-object --stdin | cut -c1-12)
docker volume create --label "$LABEL=$ROOT" "$target_volume" >/dev/null

# Always build: the layer cache makes an unchanged Dockerfile cheap, and Dockerfile changes are picked up.
if [[ $mode == --rebuild-image ]]; then
    docker build --no-cache --network=host -t "$IMAGE" -f "$CRATE_DIR/Dockerfile.build" "$CRATE_DIR"
else
    docker build --network=host -t "$IMAGE" -f "$CRATE_DIR/Dockerfile.build" "$CRATE_DIR"
fi

docker run --rm --network=host \
    -v "$ROOT:/src:ro" \
    -v "$OUT_DIR:/out" \
    -v "$target_volume:/target" \
    -v aqua4darling-ws-cargo:/usr/local/cargo/registry \
    -v aqua4darling-ws-cargo-git:/usr/local/cargo/git \
    "${definitions_mount[@]}" \
    -e "SUGARPLUM_BUILD_GENERATOR_HASH=$generator_hash" \
    -w /src \
    "$IMAGE" \
    bash -c '
        set -Eeuo pipefail
        # Until the container ends. Cargo has a lock too, but not between its commands, and not while a binary is copied.
        exec 9>/target/.build-windowserver.lock
        if ! flock --nonblock 9; then
            echo "build-windowserver: waiting for another build of this checkout" >&2
            flock 9
        fi
        # All checkouts share the downloads, but not the lock that Cargo has for them, which is outside these volumes.
        flock /usr/local/cargo/registry/.build-windowserver.lock cargo fetch --locked
        export CARGO_TARGET_DIR=/target
        export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc
        export CC_x86_64_unknown_linux_gnu=x86_64-linux-gnu-gcc
        export PKG_CONFIG_ALLOW_CROSS=1
        export PKG_CONFIG_LIBDIR=/usr/lib/x86_64-linux-gnu/pkgconfig:/usr/share/pkgconfig
        if [[ $1 == --docs ]]; then exec scripts/build-docs.sh linux --unplaced /out; fi
        if [[ $1 == --check || $1 == --test ]]; then
            scripts/check-linux.sh clippy
            scripts/build-docs.sh linux
            rm -rf /out/tests
            mkdir /out/tests
            scripts/check-linux.sh test --no-run 2>&1 |
                tee /dev/stderr |
                sed -n "s/.*Executable .*(\(.*\))$/\1/p" |
                while read -r test; do
                    name=${test##*/}
                    install -m 0755 "$test" "/out/tests/${name%-*}"
                done
            exit
        fi
        package=sugarplum-windowserver program=sugarplum-windowserver
        if [[ $1 == --command ]]; then package=sugarplum-installer-cli program=sugarplum; fi
        # Cargo decides by mtime, so a source put back with an old mtime would leave the previous code in the binary.
        cargo clean --workspace --release --target x86_64-unknown-linux-gnu
        cargo build --locked --package "$package" --release --target x86_64-unknown-linux-gnu
        binary=/target/x86_64-unknown-linux-gnu/release/$program
        file "$binary"
        x86_64-linux-gnu-readelf -d "$binary" | grep NEEDED || true
        staged=$(mktemp "/out/.$program.XXXXXX")
        trap "rm -f -- \"\$staged\"" EXIT
        install -m 0755 "$binary" "$staged"
        mv -f "$staged" "/out/$program"
    ' bash "$mode"

if [[ $mode == --test ]]; then
    TEST_IMAGE="sugarplum/windowserver-test:debian13"
    docker build --network=host --platform linux/amd64 -t "$TEST_IMAGE" -f "$CRATE_DIR/Dockerfile.test" "$CRATE_DIR"
    mounts=("${definitions_mount[@]}")
    if [[ -n $recordings ]]; then
        mounts+=(-v "$recordings:/recordings:ro" -e SUGARPLUM_HARNESS_MIG_RECORDINGS=/recordings)
    fi
    failed=()
    for test in "$OUT_DIR"/tests/*; do
        name=${test##*/}
        output=$(docker run --rm --platform linux/amd64 "${mounts[@]}" -v "$OUT_DIR/tests:/tests:ro" -w /tmp \
            "$TEST_IMAGE" "/tests/$name" 2>&1) && status=0 || status=$?
        # `cargo test` prints one `test result:` line; a binary that did not get that far has no line, so show its last one.
        result=$(grep "^test result:" <<<"$output" | tail -1 || true)
        printf '%-32s %s\n' "$name" "${result:-no result: $(tail -1 <<<"$output")}"
        if ((status != 0)); then
            failed+=("$name")
            grep -E "^(failures:|    [a-z_:0-9]+$|---- |thread )" <<<"$output" >&2 || true
        fi
    done
    if ((${#failed[@]})); then
        echo "failed: ${failed[*]}" >&2
        exit 1
    fi
elif [[ $mode == --docs ]]; then
    # The container has no Python.
    python3 -B "$ROOT/scripts/place-generated-sources.py" "$OUT_DIR"
    du -sh "$OUT_DIR"
elif [[ $mode == --check ]]; then
    ls -lh "$OUT_DIR/tests"
elif [[ $mode == --command ]]; then
    ls -lh "$OUT_DIR/sugarplum"
else
    ls -lh "$OUT_DIR/sugarplum-windowserver"
fi
