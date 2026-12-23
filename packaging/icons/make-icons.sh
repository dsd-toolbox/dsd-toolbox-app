#!/bin/sh
# Every icon of the app from icon.svg (>= 48 px) and icon-small.svg (16, 24, 32 px). Deterministic: the same SVGs and tool versions give the same bytes.
#   ./make-icons.sh            write the files below
#   ./make-icons.sh --check    write nothing; fail when a committed icon differs from what the SVGs render to (CI)
# Needs: resvg 0.51.0 (`cargo install --locked resvg@0.51.0`), cargo (builds pack/, the .ico and .icns writer), and for the favicon nothing more.
# Writes:  ../data/icons/hicolor/<N>x<N>/apps/<appid>.png (16 24 32 48 64 128 256 512) and scalable/apps/<appid>.svg   (Linux: Flatpak, RPM, DEB, tarball)
#          ../../apps/tauri/src-tauri/icons/{32x32.png,128x128.png,128x128@2x.png,icon.png,icon.ico,icon.icns}        (Tauri bundle: Windows, macOS)
#          ../../apps/tauri/ui/favicon.svg and favicon.ico                                                              (the window's web view and any browser)
set -eu
here=$(cd "$(dirname "$0")" && pwd)
app=org.dsdtoolbox.DsdToolbox
root=$(cd "$here/../.." && pwd)
mode=install
if [ "${1:-}" = "--check" ]; then mode=check; fi
want_resvg=0.51.0
command -v resvg >/dev/null || { echo "resvg missing: cargo install --locked resvg@$want_resvg" >&2; exit 1; }
have=$(resvg --version | tr -dc '0-9.' | cut -d. -f1-3)
[ "$have" = "$want_resvg" ] || [ -n "${ICONS_ANY_RESVG:-}" ] || { echo "resvg $have found, $want_resvg needed for identical bytes (ICONS_ANY_RESVG=1 to go on anyway)" >&2; exit 1; }

work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
out=$work/out
mkdir -p "$out"

render() { # <svg> <size> <png>
    resvg -w "$2" -h "$2" "$1" "$3"
}
# the small master serves 16, 24 and 32 px, the big one everything else (hand-simplified details do not survive a 16 px downscale)
for n in 16 24 32; do render "$here/icon-small.svg" $n "$work/$n.png"; done
for n in 48 64 128 256 512 1024; do render "$here/icon.svg" $n "$work/$n.png"; done

for n in 16 24 32 48 64 128 256 512; do
    install -Dm644 "$work/$n.png" "$out/data/icons/hicolor/${n}x${n}/apps/$app.png"
done
install -Dm644 "$here/icon.svg" "$out/data/icons/hicolor/scalable/apps/$app.svg"

t=$out/tauri
mkdir -p "$t"
cp "$work/32.png" "$t/32x32.png"; cp "$work/128.png" "$t/128x128.png"; cp "$work/256.png" "$t/128x128@2x.png"; cp "$work/512.png" "$t/icon.png"

target=${ICONS_TARGET:-$work/target}
CARGO_TARGET_DIR=$target cargo build --quiet --release --locked --manifest-path "$here/pack/Cargo.toml"
pack=$target/release/icon-pack
"$pack" ico "$t/icon.ico" "$work/16.png" "$work/24.png" "$work/32.png" "$work/48.png" "$work/64.png" "$work/128.png" "$work/256.png"
"$pack" icns "$t/icon.icns" "$work/16.png" "$work/32.png" "$work/64.png" "$work/128.png" "$work/256.png" "$work/512.png" "$work/1024.png"
mkdir -p "$out/ui"
cp "$here/icon.svg" "$out/ui/favicon.svg"
"$pack" ico "$out/ui/favicon.ico" "$work/16.png" "$work/32.png" "$work/48.png"

# every generated file and where it goes
list=$work/list
{
    (cd "$out/data" && find icons -type f) | sort | while read -r f; do echo "$out/data/$f $root/packaging/data/$f"; done
    for f in 32x32.png 128x128.png "128x128@2x.png" icon.png icon.ico icon.icns; do echo "$t/$f $root/apps/tauri/src-tauri/icons/$f"; done
    for f in favicon.svg favicon.ico; do echo "$out/ui/$f $root/apps/tauri/ui/$f"; done
} > "$list"
bad=0
while read -r src dst; do
    if [ "$mode" = check ]; then
        cmp -s "$src" "$dst" || { echo "differs: ${dst#"$root"/}" >&2; bad=1; }
    else
        install -Dm644 "$src" "$dst"
    fi
done < "$list"
[ "$bad" = 0 ] || { echo "icons are stale: run packaging/icons/make-icons.sh" >&2; exit 1; }
if [ "$mode" = check ]; then echo "icons are up to date"; else echo "icons written from icon.svg and icon-small.svg"; fi
