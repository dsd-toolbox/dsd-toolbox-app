# Packaging

Version 0.1.0-beta.1 (file `VERSION`). App id org.dsdtoolbox.DsdToolbox, licence GPL-3.0-or-later.
Every Linux target repackages two release binaries, `dsd-toolbox-tauri` (GUI) and `dsd-toolbox-tui` (terminal).
Artefacts land in `packaging/dist/`. Run every command from `/home/aclater/agents/work/dsd-toolbox-app/packaging`.

## 0. Stage the binaries

Build the release binaries, then copy them in:

    ./stage.sh /home/aclater/agents/work/dsd-toolbox-app/target/release

(`stage.sh` takes any folder holding both binaries.) The GUI binary must be built against the glibc of the oldest
target; build it in the container for the target distribution when releasing for Debian 13 / Ubuntu 24.04.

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

    podman run --rm -v /home/aclater/agents/work/dsd-toolbox-app/packaging/dist/rpm:/r:Z registry.fedoraproject.org/fedora:45 sh -c 'dnf -y install /r/*.rpm && dsd-toolbox-tui --version'

## 4. DEB (Debian 13, Ubuntu 24.04)

    deb/build.sh

Builds with dpkg-deb in a debian:13 container and writes `dist/deb/dsd-toolbox_0.1.0~beta.1-1_amd64.deb` and
`dist/deb/dsd-toolbox-tui_0.1.0~beta.1-1_amd64.deb`. Install test (the files are copied first because apt cannot read the mount):

    podman run --rm -v /home/aclater/agents/work/dsd-toolbox-app/packaging/dist/deb:/d:Z docker.io/library/ubuntu:24.04 sh -c 'mkdir /tmp/i && cp /d/*.deb /tmp/i && chmod -R a+rX /tmp/i && apt-get update -qq && apt-get install -y /tmp/i/*.deb && dsd-toolbox-tui --version'

## 5. macOS and Windows (untested)

`tauri.bundle.conf.json` overlays the app's `tauri.conf.json` and selects dmg and NSIS installers
(NSIS only: WiX msi rejects the `-beta.1` suffix). `github/release.yml` builds both on hosted runners, unsigned, and
uploads each installer with a SHA256SUMS file. Install it and lint it:

    mkdir -p ../.github/workflows && cp github/release.yml ../.github/workflows/release.yml
    podman run --rm -v /home/aclater/agents/work/dsd-toolbox-app:/w:Z -w /w docker.io/rhysd/actionlint:latest

Local equivalent on a Mac or Windows machine, from `apps/tauri/src-tauri`:

    cargo install tauri-cli --version "^2" --locked
    cargo tauri icon icons/icon.png
    cargo tauri build --config ../../../packaging/tauri.bundle.conf.json
