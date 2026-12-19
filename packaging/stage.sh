#!/bin/sh
# Copy the two release binaries into packaging/stage/bin. Usage: stage.sh DIR  (DIR holds dsd-toolbox-tauri and dsd-toolbox-tui)
set -eu
[ $# -eq 1 ] || { echo "usage: stage.sh DIR" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
rm -rf "$here/stage"
mkdir -p "$here/stage/bin"
for b in dsd-toolbox-tauri dsd-toolbox-tui; do
    install -m755 "$1/$b" "$here/stage/bin/$b"
done
ls -l "$here/stage/bin"
