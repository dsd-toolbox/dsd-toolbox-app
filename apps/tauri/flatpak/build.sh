#!/bin/bash
# Builds org.dsdtoolbox.DsdToolbox.flatpak from the release binary (workspace target dir), using the
# already installed org.gnome.Platform//51 as runtime. No flatpak-builder. Run from anywhere.
set -e
cd "$(dirname "$0")"
APP=org.dsdtoolbox.DsdToolbox
BIN=../../../target/release/dsd-toolbox-tauri
OUT=../../../out/flatpak
rm -rf "$OUT/build" "$OUT/repo"; mkdir -p "$OUT"
flatpak build-init "$OUT/build" $APP org.gnome.Platform org.gnome.Platform 51
install -Dm755 $BIN "$OUT/build/files/bin/dsd-toolbox-tauri"
mkdir -p "$OUT/build/files/share/icons"
cp -r ../../../packaging/data/icons/hicolor "$OUT/build/files/share/icons/"
install -Dm644 $APP.desktop "$OUT/build/files/share/applications/$APP.desktop"
# Right-click support: the SACD image type (flatpak exports mime packages named after the app id) and a KDE
# service menu entry (Dolphin reads it when the file is also copied to ~/.local/share/kio/servicemenus).
install -Dm644 $APP.xml "$OUT/build/files/share/mime/packages/$APP.xml"
install -Dm644 $APP.servicemenu.desktop "$OUT/build/files/share/kio/servicemenus/$APP.desktop"
# Files are chosen through the portal file chooser; the default output folder is ~/Music/DSD Toolbox
# (xdg-music), which the app needs to write to.
flatpak build-finish "$OUT/build" --command=dsd-toolbox-tauri \
  --socket=wayland --socket=fallback-x11 --share=ipc --device=dri \
  --filesystem=xdg-music \
  --talk-name=org.freedesktop.Notifications \
  --talk-name=org.freedesktop.portal.Desktop
flatpak build-export "$OUT/repo" "$OUT/build"
flatpak build-bundle "$OUT/repo" "$OUT/$APP.flatpak" $APP
ls -l "$OUT/$APP.flatpak"
