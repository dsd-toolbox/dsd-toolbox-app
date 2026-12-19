#!/bin/sh
# Build in a Fedora 45 container, limited to 3 CPUs and 6 GB. Usage: ./build.sh  -> target/release/dsd-toolbox-tui
# glibc build: ./build.sh   static musl build: ./build.sh musl  -> target/x86_64-unknown-linux-musl/release/dsd-toolbox-tui
set -e
cd "$(dirname "$0")"
mkdir -p "$HOME/.cache/dsdtb-cargo"
if [ "$1" = musl ]; then
  podman run --rm --cpus 3 --memory 6g -v "$PWD/../..":/ws:Z -v "$HOME/.cache/dsdtb-cargo":/root/.cargo/registry:Z -w /ws dsdtui-musl cargo build --release -p dsd-toolbox-tui --target x86_64-unknown-linux-musl
else
  podman run --rm --cpus 3 --memory 6g -v "$PWD/../..":/ws:Z -v "$HOME/.cache/dsdtb-cargo":/root/.cargo/registry:Z -w /ws dsdtui-build cargo build --release -p dsd-toolbox-tui
fi
