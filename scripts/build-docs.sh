#!/usr/bin/env bash
# Build the API documentation of the crates (https://sugarplumproject.github.io/rust/), private items included.
# Usage: build-docs.sh linux|macos [[--unplaced] OUT] | join LINUX MACOS OUT
#   linux  every crate except those for macOS alone, for Linux x86_64. Needs the compositor's libraries: this repository's
#          development shell on Linux, or on a Mac `build-windowserver.sh --docs`.
#   macos  the crates for macOS alone and what they use, so that the links between them work. On macOS or
#          Linux.
#   --unplaced  leaves the pages of the generated sources where rustdoc has them, for a container without Python. OUT needs
#          place-generated-sources.py afterwards.
#   join   the site in OUT, from the two sections and the start page in docs/site.
# A warning is an error. Without OUT a section is only checked, once and in parallel. OUT is emptied first, if this script
# made it.
# A new crate is in the Linux section by itself. One that does not build there fails it, until it is added to mac_only.
set -Eeuo pipefail

usage() { sed -n '3s/^# //p' "$0" >&2; exit 2; }
die() { echo "build-docs: $*" >&2; exit 1; }

mac_only=(sugarplum-mach-relay sugarplum-presenter sugarplum-render-server sugarplum-sys)

# Empties DIR, or makes it. The mark tells its earlier output from a directory given by mistake.
fresh() { # DIR
    mkdir -p "$1"
    if [[ -n $(ls -A "$1") && ! -e $1/.sugarplum-docs ]]; then die "$1 has other files in it"; fi
    find "$1" -mindepth 1 -delete
    touch "$1/.sugarplum-docs"
}

# The workspace's crates that `cargo tree` finds with these arguments. Only they have a path as their source.
crates() { # CARGO-TREE-ARGUMENTS...
    cargo tree --locked --quiet --target "$triple" --edges normal --prefix none --format '{p}' "$@" |
        awk '/ \(\// { print $1 }' | sort -u
}

# The folder with a crate's pages. A program has the name of its binary.
pages() { # CRATE
    case $1 in
        sugarplum-installer-cli) echo sugarplum ;;
        *) echo "${1//-/_}" ;;
    esac
}

section() { # NAME [OUT]; `is_unplaced` says the rest
    local doc packages=() selection=() document names name
    if [[ $1 == linux ]]; then
        triple=x86_64-unknown-linux-gnu
        selection=(--workspace)
        for name in "${mac_only[@]}"; do selection+=(--exclude "$name"); done
    else
        triple=x86_64-apple-darwin
        for name in "${mac_only[@]}"; do selection+=(--package "$name"); done
    fi
    names=$(crates "${selection[@]}")
    [[ -n $names ]] || die "found no crates for $1"
    for name in $names; do packages+=(--package "$name"); done

    # Rustdoc adds to what is there, so a removed crate or item would stay.
    doc=${CARGO_TARGET_DIR:-target}/$triple/doc
    rm -rf "$doc"
    export RUSTDOCFLAGS="-D warnings"
    document=(cargo doc --locked --target "$triple" --no-deps --document-private-items)
    "${document[@]}" --keep-going "${packages[@]}"
    [[ $# -eq 2 ]] || return 0

    # Again, one after another: rustdoc links to another crate only if that one's pages are there. Cargo removes a crate's
    # pages just before rustdoc writes them anew, and does that only for a crate whose start page is gone. All crates are
    # named again because Cargo turns on the features that any of them wants.
    for name in $names; do rm "$doc/$(pages "$name")/index.html"; done
    "${document[@]}" --jobs 1 "${packages[@]}"
    for name in $names; do [[ -s $doc/$(pages "$name")/index.html ]] || die "rustdoc wrote no page for $name"; done
    if grep -rlE --include='*.html' 'href="(sugarplum_[a-z_]+::|[A-Z][A-Za-z]*")' "$doc"; then die 'the pages above have links that lead nowhere'; fi
    fresh "$2"
    cp -R "$doc/." "$2/"
    rm -f "$2/.lock"
    [[ -n $is_unplaced ]] || python3 -B scripts/place-generated-sources.py "$2"
}

# Rustdoc writes no index.html beside the crates (only with an unstable option), so list them.
section_page() { # DIR TITLE
    local page
    {
        cat <<HTML
<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>$2 - Sugarplum API documentation</title>
<link rel="stylesheet" href="../style.css">
</head>
<body>
<h1>$2</h1>
<ul>
HTML
        for page in "$1"/*/index.html; do
            page=${page%/index.html}
            page=${page##*/}
            echo "<li><a href=\"$page/index.html\"><code>$page</code></a></li>"
        done
        cat <<'HTML'
</ul>
<p><a href="../index.html">All sections</a></p>
</body>
</html>
HTML
    } > "$1/index.html"
}

join() { # LINUX MACOS OUT
    local link
    [[ -d $1/static.files && -d $2/static.files ]] || die "$1 or $2 is not a section that this script built"
    fresh "$3"
    mkdir "$3/linux" "$3/macos"
    cp -R "$1/." "$3/linux/"
    cp -R "$2/." "$3/macos/"
    rm -f "$3"/{linux,macos}/.sugarplum-docs
    cp docs/site/index.html docs/site/style.css "$3/"
    section_page "$3/linux" 'Linux crates'
    section_page "$3/macos" 'macOS crates'
    while IFS= read -r link; do
        [[ -s $3/$link ]] || die "docs/site/index.html links to $link, which the documentation does not have"
    done < <(grep -oE 'href="[^":]+"' docs/site/index.html | cut -d'"' -f2)
}

# The directories can be given relative to where this was called.
absolute() { if [[ $1 == /* ]]; then echo "$1"; else echo "$PWD/$1"; fi; }
mode=${1:-}
[[ $# -gt 0 ]] && shift
is_unplaced=
if [[ $mode != join && $# -eq 2 && $1 == --unplaced ]]; then
    is_unplaced=yes
    shift
fi
for path in "$@"; do [[ -n $path ]] || usage; done
paths=()
for path in "$@"; do paths+=("$(absolute "$path")"); done
cd "$(dirname "$0")/.."
case $mode:$# in
    linux:[01] | macos:[01]) section "$mode" ${paths[@]+"${paths[@]}"} ;;
    join:3) join "${paths[@]}" ;;
    *) usage ;;
esac
