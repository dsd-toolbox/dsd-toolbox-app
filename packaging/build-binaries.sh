#!/bin/sh
# Build both release binaries in an Ubuntu 24.04 container (oldest glibc of the Linux targets, so the result also runs
# on Debian 13, Fedora 45 and the GNOME 51 Flatpak runtime), then stage them. Output: packaging/stage/bin.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)
cache=${HOME}/.cache/dsdtb-build
mkdir -p "$cache/cargo" "$cache/rustup" "$cache/target"
podman run --rm --cpus 3 --memory 6g --security-opt label=disable \
    -v "$root":/src -v "$cache/cargo":/root/.cargo -v "$cache/rustup":/root/.rustup -v "$cache/target":/target \
    -w /src -e CARGO_TARGET_DIR=/target docker.io/library/ubuntu:24.04 sh -ec '
export DEBIAN_FRONTEND=noninteractive PATH=/root/.cargo/bin:$PATH
apt-get update -qq
apt-get install -y -qq --no-install-recommends build-essential pkg-config curl ca-certificates \
  libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev librsvg2-dev libssl-dev >/dev/null
command -v cargo >/dev/null || curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal >/dev/null
cargo build --release --locked -p dsd-toolbox-tauri -p dsd-toolbox-tui
'
"$here/stage.sh" "$cache/target/release"
