#!/bin/sh
# Build DEBs with dpkg-deb in a Debian 13 container. Output: packaging/dist/deb/. Needs packaging/stage.
# Installs dsd-toolbox (GUI) and dsd-toolbox-tui as two packages.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
ver=$(cat "$here/VERSION" | tr - "~")
mkdir -p "$here/dist/deb"
podman run --rm --cpus 3 --memory 6g -v "$here":/pkg:Z -w /pkg docker.io/library/debian:13 sh -ec "
apt-get update -qq && apt-get install -y -qq --no-install-recommends dpkg-dev desktop-file-utils appstream >/dev/null
arch=\$(dpkg --print-architecture)
b=/tmp/build
rm -rf \$b; mkdir -p \$b/tui/DEBIAN \$b/gui/DEBIAN
install -Dm755 stage/bin/dsd-toolbox-tui \$b/tui/usr/bin/dsd-toolbox-tui
install -Dm755 stage/bin/dsd-toolbox-tauri \$b/gui/usr/bin/dsd-toolbox-tauri
install -Dm644 data/org.dsdtoolbox.DsdToolbox.desktop \$b/gui/usr/share/applications/org.dsdtoolbox.DsdToolbox.desktop
install -Dm644 data/org.dsdtoolbox.DsdToolbox.png \$b/gui/usr/share/icons/hicolor/256x256/apps/org.dsdtoolbox.DsdToolbox.png
install -Dm644 data/org.dsdtoolbox.DsdToolbox.metainfo.xml \$b/gui/usr/share/metainfo/org.dsdtoolbox.DsdToolbox.metainfo.xml
desktop-file-validate \$b/gui/usr/share/applications/org.dsdtoolbox.DsdToolbox.desktop
mkdir -p \$b/tui/usr/share/doc/dsd-toolbox-tui \$b/gui/usr/share/doc/dsd-toolbox
printf 'Licence: GPL-3.0-or-later\nSee /usr/share/common-licenses/GPL-3\n' > \$b/tui/usr/share/doc/dsd-toolbox-tui/copyright
cp \$b/tui/usr/share/doc/dsd-toolbox-tui/copyright \$b/gui/usr/share/doc/dsd-toolbox/copyright
cat > \$b/tui/DEBIAN/control <<C
Package: dsd-toolbox-tui
Version: $ver-1
Architecture: \$arch
Maintainer: aclater <105859+aclater@users.noreply.github.com>
Section: sound
Priority: optional
Homepage: https://github.com/dsd-toolbox/dsd-toolbox-app
Description: Terminal version of DSD Toolbox
 Measure, convert and upsample DSD audio, extract SACD and PS3 images.
 Statically linked.
C
cat > \$b/gui/DEBIAN/control <<C
Package: dsd-toolbox
Version: $ver-1
Architecture: \$arch
Depends: dsd-toolbox-tui (= $ver-1), libwebkit2gtk-4.1-0, libgtk-3-0
Maintainer: aclater <105859+aclater@users.noreply.github.com>
Section: sound
Priority: optional
Homepage: https://github.com/dsd-toolbox/dsd-toolbox-app
Description: DSD Toolbox, graphical application
 Measure, convert and upsample DSD audio, extract SACD and PS3 images.
C
dpkg-deb --root-owner-group -Zxz --build \$b/tui /pkg/dist/deb/dsd-toolbox-tui_$ver-1_\$arch.deb
dpkg-deb --root-owner-group -Zxz --build \$b/gui /pkg/dist/deb/dsd-toolbox_$ver-1_\$arch.deb
"
ls -l "$here/dist/deb"
