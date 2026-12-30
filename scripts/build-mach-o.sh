#!/usr/bin/env bash
# Build the Mach-O files of our Rust code into OUT: sugarplum-mach-relay (crates/mach-relay) and sugarplum-render-server
# (crates/render-server), launchd jobs inside Darling. It checks the relay's libraries and that neither has chained fixups,
# which Darling's dyld cannot load.
set -Eeuo pipefail

[[ $# -eq 1 && -n $1 ]] || { echo "Usage: $0 OUT" >&2; exit 2; }
project_root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$1"
out=$(cd "$1" && pwd)
relay_out="$out/sugarplum-mach-relay"
render_server_out="$out/sugarplum-render-server"
rm -f "$relay_out" "$render_server_out"

clt_bin=/Library/Developer/CommandLineTools/usr/bin
sdk_dir=/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk

export TMPDIR=/tmp
# Kept between runs (gitignored `target/`) so cargo builds incrementally.
rust_target="$project_root/target/overlays"

rust_env() {
    (
        cd "$project_root"
        export MACOSX_DEPLOYMENT_TARGET=11.0 SDKROOT="$sdk_dir"
        export CARGO_TARGET_DIR="$rust_target"
        # A GNU ar earlier in PATH writes archives that Apple's linker rejects.
        export AR="$clt_bin/ar"
        export RANLIB="$clt_bin/ranlib"
        export CARGO_PROFILE_RELEASE_PANIC=abort
        # The files go into a package for other people, so they must not name folders of this Mac. That also makes them the same in
        # every checkout.
        local cargo_home=${CARGO_HOME:-$HOME/.cargo}
        export RUSTFLAGS="--remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$project_root=/rust"
        "$@"
    )
}
# Cargo decides by mtime, so a source put back with an old mtime would leave the previous code in the output.
rust_env cargo clean --workspace --release --target x86_64-apple-darwin
rust_build() { rust_env cargo rustc --locked --release --target x86_64-apple-darwin "$@"; }

# The Mach relay. It links libSystem only.
rust_build -p sugarplum-mach-relay --bin sugarplum-mach-relay -- -C link-arg=-Wl,-no_fixup_chains
install -m 0755 "$rust_target/x86_64-apple-darwin/release/sugarplum-mach-relay" "$relay_out"

# The render server. It finds Apple's calls when it starts, so a library that it only has bindings for is not linked.
rust_build -p sugarplum-render-server --bin sugarplum-render-server -- -C link-arg=-Wl,-no_fixup_chains -C link-arg=-Wl,-dead_strip_dylibs
install -m 0755 "$rust_target/x86_64-apple-darwin/release/sugarplum-render-server" "$render_server_out"

echo "=== Verification: load commands ==="
for bin in "$relay_out" "$render_server_out"; do
    echo "--- $bin ---"
    "$clt_bin/otool" -L "$bin"
    load_commands=$("$clt_bin/otool" -l "$bin")
    if grep -q LC_DYLD_CHAINED_FIXUPS <<< "$load_commands"; then
        echo "ERROR: LC_DYLD_CHAINED_FIXUPS present in $bin" >&2
        exit 1
    fi
    grep -q LC_DYLD_INFO_ONLY <<< "$load_commands" || {
        echo "ERROR: LC_DYLD_INFO_ONLY missing in $bin" >&2
        exit 1
    }
done

# The relay must start in a prefix with no Big Sur framework loaded.
relay_links=$("$clt_bin/otool" -L "$relay_out")
if grep -qE '\.framework/|libobjc' <<< "$relay_links"; then
    echo "ERROR: the relay links a framework: $relay_links" >&2
    exit 1
fi
