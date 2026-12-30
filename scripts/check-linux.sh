#!/usr/bin/env bash
# Clippy or the tests for Linux x86_64 of the compositor and its crates, which a Mac cannot build, and of the `sugarplum` program.
# Usage: check-linux.sh clippy | test [CARGO-TEST-ARGUMENTS...]
# It needs the compositor's libraries: CI runs it in the development shell on Linux, build-windowserver.sh in Docker.
set -euo pipefail

usage() { echo 'Usage: check-linux.sh clippy | test [CARGO-TEST-ARGUMENTS...]' >&2; exit 2; }

# Without `sugarplum-skylight-protocol-generator`, which is no part of the compositor. Its tests need Git and its sample files.
packages=(-p sugarplum-windowserver -p sugarplum-windowserver-base -p sugarplum-keyboard -p sugarplum-ipc -p sugarplum-skylight-protocol
    -p 'sugarplum-skylight-protocol-[!g]*' -p sugarplum-logging
    -p sugarplum-installer-apple-media -p sugarplum-installer-setup -p sugarplum-installer-cli)
target=x86_64-unknown-linux-gnu

[[ $# -gt 0 ]] || usage
mode=$1
shift
cd "$(dirname "$0")/.."
case $mode in
    clippy) cargo clippy --locked "${packages[@]}" --all-targets --target "$target" -- -D warnings ;;
    test) cargo test --locked "${packages[@]}" --target "$target" "$@" ;;
    *) usage ;;
esac
