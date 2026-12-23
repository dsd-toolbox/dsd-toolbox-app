# Packaging

Version 0.1.0-beta.1 (file `VERSION`). App id org.dsdtoolbox.DsdToolbox, licence GPL-3.0-or-later.
Every Linux target repackages two release binaries, `dsd-toolbox-tauri` (GUI) and `dsd-toolbox-tui` (terminal).
Artefacts land in `packaging/dist/`. Run every command from the `packaging` folder.

## 0. Build and stage the binaries

    ./build-binaries.sh

It builds both release binaries in an Ubuntu 24.04 container (the oldest glibc of the Linux targets, so one build
serves every package: Debian 13, Ubuntu 24.04, Fedora 45 and the GNOME 51 Flatpak runtime) and stages them in
`packaging/stage/bin`. To stage binaries built some other way: `./stage.sh <folder holding both binaries>`.

## 1. Flatpak

Needs `org.gnome.Platform//51` installed.

    flatpak/build.sh
    flatpak install --user -y dist/org.dsdtoolbox.DsdToolbox-0.1.0-beta.1.flatpak
    flatpak run org.dsdtoolbox.DsdToolbox
    flatpak run --command=dsd-toolbox-tui org.dsdtoolbox.DsdToolbox --version

`flatpak/org.dsdtoolbox.DsdToolbox.yml` is the same layout as a flatpak-builder manifest (not built here).
Files are opened through the portal; the app also gets `xdg-music` for its default output folder.

## 2. Linux tarball and curl installer

    tarball.sh x86_64-linux

writes `dist/dsd-toolbox-0.1.0-beta.1-x86_64-linux.tar.gz` and appends to `dist/SHA256SUMS`. Upload both, plus `install.sh`,
to the GitHub release of dsd-toolbox/dsd-toolbox-app. Users then run:

    curl -fsSL https://github.com/dsd-toolbox/dsd-toolbox-app/releases/download/v0.1.0-beta.1/install.sh | sh
    curl -fsSL https://github.com/dsd-toolbox/dsd-toolbox-app/releases/download/v0.1.0-beta.1/install.sh | sh -s -- --system
    curl -fsSL https://github.com/dsd-toolbox/dsd-toolbox-app/releases/download/v0.1.0-beta.1/install.sh | sh -s -- --uninstall

The default installs to `~/.local`; `--system` installs to `/usr/local` with sudo. The installer verifies the tarball against
`SHA256SUMS` and installs nothing on a mismatch. Test against a local server:

    cd dist && python3 -m http.server 8765 --bind 127.0.0.1
    DSDTB_BASE_URL=http://127.0.0.1:8765 ./install.sh

Check the scripts with `shellcheck install.sh stage.sh tarball.sh rpm/build.sh deb/build.sh flatpak/build.sh`.

## 3. RPM (Fedora 45)

    rpm/build.sh

Builds in a fedora:45 container (3 CPUs, 6 GB) and writes `dist/rpm/dsd-toolbox-0.1.0~beta.1-1.fc45.x86_64.rpm` and
`dist/rpm/dsd-toolbox-tui-0.1.0~beta.1-1.fc45.x86_64.rpm`. Install test:

    podman run --rm -v packaging/dist/rpm:/r:Z registry.fedoraproject.org/fedora:45 sh -c 'dnf -y install /r/*.rpm && dsd-toolbox-tui --version'

## 4. DEB (Debian 13, Ubuntu 24.04)

    deb/build.sh

Builds with dpkg-deb in a debian:13 container and writes `dist/deb/dsd-toolbox_0.1.0~beta.1-1_amd64.deb` and
`dist/deb/dsd-toolbox-tui_0.1.0~beta.1-1_amd64.deb`. Install test. The `.deb` is copied into the container before `apt install` because apt cannot read the mount:

    podman run --rm -v packaging/dist/deb:/d:Z docker.io/library/ubuntu:24.04 sh -c 'mkdir /tmp/i && cp /d/*.deb /tmp/i && chmod -R a+rX /tmp/i && apt-get update -qq && apt-get install -y /tmp/i/*.deb && dsd-toolbox-tui --version'

## 5. macOS and Windows (untested)

`tauri.bundle.conf.json` overlays the app's `tauri.conf.json` and selects dmg and NSIS installers
(NSIS only: WiX msi rejects the `-beta.1` suffix). `github/release.yml` builds both on hosted runners, unsigned, and
uploads each installer with a SHA256SUMS file. Install it and lint it:

    mkdir -p ../.github/workflows && cp github/release.yml ../.github/workflows/release.yml
    podman run --rm -v ..:/w:Z -w /w docker.io/rhysd/actionlint:latest

Local equivalent on a Mac or Windows machine, from `apps/tauri/src-tauri`:

    cargo install tauri-cli --version "^2" --locked
    cargo tauri icon icons/icon.png
    cargo tauri build --config ../../../packaging/tauri.bundle.conf.json

## Size budget

`size-budget.json` records the size of each artifact; `check-size-budget.sh KEY FILE` fails when the file is more than 10% larger.
CI checks the terminal binary on every PR. After a packaging build run it for the others:

    ./check-size-budget.sh desktop_linux_binary stage/bin/dsd-toolbox-tauri
    ./check-size-budget.sh flatpak_bundle dist/org.dsdtoolbox.DsdToolbox-0.1.0-beta.1.flatpak

To accept growth, change the recorded `bytes` in the same PR and give the new one-line `reason`.
