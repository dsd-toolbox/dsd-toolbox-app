#!/bin/sh
# Build the release tarball and SHA256SUMS that install.sh consumes. Needs packaging/stage (see stage.sh).
# Usage: tarball.sh x86_64-linux   (or aarch64-linux)
set -eu
[ $# -eq 1 ] || { echo "usage: tarball.sh x86_64-linux|aarch64-linux" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
ver=$(cat "$here/VERSION")
name=dsd-toolbox-$ver-$1
out=$here/dist
rm -rf "${out:?}/$name"
mkdir -p "$out/$name/bin" "$out/$name/share/applications" "$out/$name/share/icons/hicolor/256x256/apps" "$out/$name/share/metainfo"
install -m755 "$here"/stage/bin/* "$out/$name/bin/"
install -m644 "$here/data/org.dsdtoolbox.DsdToolbox.desktop" "$out/$name/share/applications/"
install -m644 "$here/data/org.dsdtoolbox.DsdToolbox.png" "$out/$name/share/icons/hicolor/256x256/apps/"
install -m644 "$here/data/org.dsdtoolbox.DsdToolbox.metainfo.xml" "$out/$name/share/metainfo/"
tar -C "$out" --owner=0 --group=0 -czf "$out/$name.tar.gz" "$name"
rm -rf "${out:?}/$name"
(cd "$out" && sha256sum "$name.tar.gz" >> SHA256SUMS && sort -u -k2 SHA256SUMS -o SHA256SUMS)
ls -l "$out/$name.tar.gz"
