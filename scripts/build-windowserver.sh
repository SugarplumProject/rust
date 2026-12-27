#!/usr/bin/env bash
# Cross-build the compositor for x86_64 Debian 13 in Docker, as OUT/sugarplum-windowserver.
# Usage: build-windowserver.sh [--rebuild-image | --check | --test | --docs] [OUT]
#   OUT      is dist/windowserver in this repository by default.
#   --check  runs Clippy and rustdoc with warnings as errors on the compositor and
#            its crates for Linux, and writes their test binaries to OUT/tests/
#            to run elsewhere. The macOS checks cannot build the compositor.
#   --test   does what --check does, then runs each test binary in a linux/amd64 container (emulated on an arm64 Mac; image
#            `sugarplum/windowserver-test:debian13` from crates/windowserver/Dockerfile.test, built once and cached), prints
#            each binary's result line and exits nonzero if any binary fails. The recordings test runs too when
#            SUGARPLUM_HARNESS_MIG_RECORDINGS names the directory of recorded scenarios. SUGARPLUM_HARNESS_MIG_DEFINITIONS must
#            name the exported message definitions, as it does in the development shell. `just test-linux` runs it.
#   --docs   writes the Linux section of the API documentation to OUT (build-docs.sh). `just docs` runs it.
set -Eeuo pipefail

usage() { sed -n '3s/^# //p' "$0" >&2; exit 2; }
die() { echo "build-windowserver: $*" >&2; exit 1; }

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
IMAGE="sugarplum/windowserver-build:debian13"
CRATE_DIR="$ROOT/crates/windowserver"

mode=
case "${1:-}" in
    --rebuild-image | --check | --test | --docs) mode=$1; shift ;;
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
definitions=
if [[ $mode == --test ]]; then
    # Checked before the build, which takes minutes. The path is resolved because the container has no Nix store.
    definitions=${SUGARPLUM_HARNESS_MIG_DEFINITIONS:-}
    [[ -n $definitions ]] ||
        die "--test needs SUGARPLUM_HARNESS_MIG_DEFINITIONS, which the development shell sets: nix develop -c $0 --test"
    [[ -f $definitions && -r $definitions ]] ||
        die "SUGARPLUM_HARNESS_MIG_DEFINITIONS: there is no readable file $definitions"
    definitions=$(realpath "$definitions")
fi
mkdir -p "$OUT_DIR"
OUT_DIR=$(cd "$OUT_DIR" && pwd)

# Always build: the layer cache makes an unchanged Dockerfile cheap, and Dockerfile changes are picked up.
if [[ $mode == --rebuild-image ]]; then
    docker build --no-cache --network=host -t "$IMAGE" -f "$CRATE_DIR/Dockerfile.build" "$CRATE_DIR"
else
    docker build --network=host -t "$IMAGE" -f "$CRATE_DIR/Dockerfile.build" "$CRATE_DIR"
fi

docker run --rm --network=host \
    -v "$ROOT:/src:ro" \
    -v "$OUT_DIR:/out" \
    -v aqua4darling-ws-target:/target \
    -v aqua4darling-ws-cargo:/usr/local/cargo/registry \
    -v aqua4darling-ws-cargo-git:/usr/local/cargo/git \
    -w /src \
    "$IMAGE" \
    bash -c '
        set -Eeuo pipefail
        export CARGO_TARGET_DIR=/target
        export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc
        export CC_x86_64_unknown_linux_gnu=x86_64-linux-gnu-gcc
        export PKG_CONFIG_ALLOW_CROSS=1
        export PKG_CONFIG_LIBDIR=/usr/lib/x86_64-linux-gnu/pkgconfig:/usr/share/pkgconfig
        if [[ $1 == --docs ]]; then exec scripts/build-docs.sh linux /out; fi
        if [[ $1 == --check || $1 == --test ]]; then
            packages=(-p sugarplum-windowserver -p sugarplum-windowserver-base -p sugarplum-keyboard -p "sugarplum-skylight-protocol*" -p sugarplum-logging)
            cargo clippy --locked "${packages[@]}" --all-targets --target x86_64-unknown-linux-gnu -- -D warnings
            scripts/build-docs.sh linux
            rm -rf /out/tests
            mkdir /out/tests
            cargo test --locked --no-run "${packages[@]}" --target x86_64-unknown-linux-gnu 2>&1 |
                tee /dev/stderr |
                sed -n "s/.*Executable .*(\(.*\))$/\1/p" |
                while read -r test; do
                    name=${test##*/}
                    install -m 0755 "$test" "/out/tests/${name%-*}"
                done
            exit
        fi
        # Cargo decides by mtime, so a source put back with an old mtime would leave the previous code in the binary.
        cargo clean --workspace --release --target x86_64-unknown-linux-gnu
        cargo build --locked --package sugarplum-windowserver --release --target x86_64-unknown-linux-gnu
        binary=/target/x86_64-unknown-linux-gnu/release/sugarplum-windowserver
        file "$binary"
        x86_64-linux-gnu-readelf -d "$binary" | grep NEEDED || true
        staged=$(mktemp /out/.sugarplum-windowserver.XXXXXX)
        trap "rm -f -- \"\$staged\"" EXIT
        install -m 0755 "$binary" "$staged"
        mv -f "$staged" /out/sugarplum-windowserver
    ' bash "$mode"

if [[ $mode == --test ]]; then
    TEST_IMAGE="sugarplum/windowserver-test:debian13"
    docker build --network=host --platform linux/amd64 -t "$TEST_IMAGE" -f "$CRATE_DIR/Dockerfile.test" "$CRATE_DIR"
    mounts=(-v "$definitions:/mig-definitions.json:ro" -e SUGARPLUM_HARNESS_MIG_DEFINITIONS=/mig-definitions.json)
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
    du -sh "$OUT_DIR"
elif [[ $mode == --check ]]; then
    ls -lh "$OUT_DIR/tests"
else
    ls -lh "$OUT_DIR/sugarplum-windowserver"
fi
