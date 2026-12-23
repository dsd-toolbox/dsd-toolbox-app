#!/bin/sh
# Refresh vendor/dsd-measure and vendor/dsd-signal from a checkout of the dsd-measure repository.
# Usage: vendor/update-dsd-measure.sh /path/to/dsd-measure-rs
# Takes the committed HEAD only (git archive), without tests, test vectors or oracle files.
# Then applies vendor/patches/*.patch. When one no longer applies, the script stops: if the fix is in the new
# snapshot, delete the patch file and its line in VENDORED.md; if not, redo the patch.
set -eu
src=${1:?path to the dsd-measure repository}
here=$(cd "$(dirname "$0")" && pwd)
commit=$(git -C "$src" rev-parse HEAD)
rm -rf "$here/dsd-measure" "$here/dsd-signal"
mkdir -p "$here/dsd-measure" "$here/dsd-signal"
git -C "$src" archive HEAD crates/dsd-measure/Cargo.toml crates/dsd-measure/API.md crates/dsd-measure/data crates/dsd-measure/src \
  | tar -x -C "$here/dsd-measure" --strip-components=2
git -C "$src" archive HEAD crates/dsd-signal/Cargo.toml crates/dsd-signal/src | tar -x -C "$here/dsd-signal" --strip-components=2
for d in dsd-measure dsd-signal; do
  git -C "$src" archive HEAD LICENSE-MIT LICENSE-APACHE | tar -x -C "$here/$d"
  sed -i 's/^version.workspace = true/version = "0.1.0"/; s/^edition.workspace = true/edition = "2021"/; s/^license.workspace = true/license = "MIT OR Apache-2.0"/; s/^rust-version.workspace = true/rust-version = "1.80"/; /^\[dev-dependencies\]/,$d' "$here/$d/Cargo.toml"
done
for p in "$here"/patches/*.patch; do
  [ -e "$p" ] || continue
  patch -d "$here" -p2 --forward --fuzz=0 < "$p" || { echo "does not apply: $p" >&2; exit 1; }
done
sed -i "s/at commit [0-9a-f]*/at commit $commit/" "$here/VENDORED.md"
echo "vendored dsd-measure at $commit"
