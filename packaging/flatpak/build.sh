#!/bin/sh
# Build the Flatpak bundle from packaging/stage with flatpak build-init (no flatpak-builder needed).
# Needs org.gnome.Platform//51 installed. Output: packaging/dist/org.dsdtoolbox.DsdToolbox-<version>.flatpak
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
ver=$(cat "$here/VERSION")
app=org.dsdtoolbox.DsdToolbox
work=$here/flatpak/work
rm -rf "$work"
mkdir -p "$here/dist" "$work"
flatpak build-init "$work/build" "$app" org.gnome.Platform org.gnome.Platform 51
f=$work/build/files
install -Dm755 "$here/stage/bin/dsd-toolbox-tauri" "$f/bin/dsd-toolbox-tauri"
install -Dm755 "$here/stage/bin/dsd-toolbox-tui" "$f/bin/dsd-toolbox-tui"
install -Dm644 "$here/data/$app.png" "$f/share/icons/hicolor/256x256/apps/$app.png"
install -Dm644 "$here/data/$app.desktop" "$f/share/applications/$app.desktop"
install -Dm644 "$here/data/$app.metainfo.xml" "$f/share/metainfo/$app.metainfo.xml"
flatpak build-finish "$work/build" --command=dsd-toolbox-tauri \
    --socket=wayland --socket=fallback-x11 --share=ipc --device=dri \
    --filesystem=xdg-music \
    --talk-name=org.freedesktop.Notifications \
    --talk-name=org.freedesktop.portal.Desktop
flatpak build-export "$work/repo" "$work/build"
flatpak build-bundle "$work/repo" "$here/dist/$app-$ver.flatpak" "$app"
rm -rf "$work"
ls -l "$here/dist/$app-$ver.flatpak"
