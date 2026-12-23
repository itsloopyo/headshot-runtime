#!/bin/sh
# SPDX-License-Identifier: LicenseRef-Headshot-Runtime
# Copyright (c) 2026 itsloopyo

# Copies the licence files of every crate compiled into a package for a target, and the Rust
# standard library's copyright file, into a folder: crate-licenses.sh <package> <target> <out>.
# Run in the rust container, where the crates' sources are in Cargo's registry and the repository
# is /src. <out> is a licences folder under one of the build folders, as the tasks name them.
set -eu
[ $# -eq 3 ] || { echo "usage: crate-licenses.sh <package> <target> <out>" >&2; exit 1; }
package=$1
target=$2
out=$3
case "$out" in
  packages/headshot/build/licenses/rust | swift/HeadshotARKit/build/licenses/rust | android/build/licenses/rust) ;;
  *) echo "crate-licenses.sh: $out is not a licences folder this script writes" >&2; exit 1 ;;
esac
rm -rf "/src/${out:?}"
mkdir -p "$out"
cp "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" "$out/RUST-STANDARD-LIBRARY-COPYRIGHT.html"
# (Into a file first: dash has no pipefail, and a cargo tree that failed in the pipe would
# leave the loop nothing to copy and the script passing.)
crates=$(mktemp)
trap 'rm -f "$crates"' EXIT
cargo tree -q --locked -p "$package" --target "$target" -e normal,no-proc-macro --prefix none --format '{p}' > "$crates"
grep -v '(/src/' "$crates" | sed 's/ (\*)$//' | sort -u | while read -r name version; do
  dir=$(ls -d /usr/local/cargo/registry/src/*/"$name-${version#v}")
  found=$(find "$dir" -maxdepth 1 -type f \( -iname 'LICENSE*' -o -iname 'LICENCE*' -o -iname 'COPYING*' -o -iname 'COPYRIGHT*' -o -iname 'NOTICE*' -o -iname 'UNLICENSE' \))
  [ -n "$found" ] || { echo "$name $version has no licence file in $dir" >&2; exit 1; }
  mkdir -p "$out/$name-${version#v}"
  for f in $found; do cp "$f" "$out/$name-${version#v}/"; done
done
echo "crate licences in $out: $(ls "$out" | wc -l) entries"
