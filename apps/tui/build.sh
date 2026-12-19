#!/bin/sh
# Build in a Fedora 45 container limited to 3 CPUs and 6 GB. Run from anywhere.
#   ./build.sh        glibc build  -> apps/tui/target/release/dsd-toolbox-tui
#   ./build.sh musl   static build -> apps/tui/target/x86_64-unknown-linux-musl/release/dsd-toolbox-tui
#   ./build.sh test   cargo test in the container
# Images: see container/Containerfile (glibc) and container/Containerfile.musl (static).
set -e
cd "$(dirname "$0")/../.."
mkdir -p "$HOME/.cache/dsdtb-cargo"
run() {
  img=$1; shift
  podman run --rm --cpus 3 --memory 6g -e CARGO_TARGET_DIR=/ws/apps/tui/target \
    -v "$PWD":/ws:z -v "$HOME/.cache/dsdtb-cargo":/root/.cargo/registry:z -w /ws "$img" "$@"
}
case "$1" in
  musl) run dsdtui-musl cargo build --release -p dsd-toolbox-tui --target x86_64-unknown-linux-musl ;;
  test) run dsdtui-build cargo test -p dsd-toolbox-tui ;;
  *) run dsdtui-build cargo build --release -p dsd-toolbox-tui ;;
esac
