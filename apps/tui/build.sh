#!/bin/sh
# Build in a Fedora 45 container limited to 3 CPUs and 6 GB. Run from anywhere.
#   ./build.sh        glibc build  -> ~/.cache/dsdtb-tui-target/release/dsd-toolbox-tui
#   ./build.sh musl   static build -> ~/.cache/dsdtb-tui-target/x86_64-unknown-linux-musl/release/dsd-toolbox-tui
#   ./build.sh test   cargo test in the container
# Images: see container/Containerfile (glibc) and container/Containerfile.musl (static).
set -e
cd "$(dirname "$0")/../.."
# The target directory lives outside the workspace so that other containers relabelling the source tree
# cannot take write access away from it.
T="${DSDTB_TUI_TARGET:-$HOME/.cache/dsdtb-tui-target}"
mkdir -p "$HOME/.cache/dsdtb-cargo" "$T"
run() {
  img=$1; shift
  # Another container relabelling the shared source tree (podman :Z) can make a run fail with
  # "Permission denied" for a moment; try again.
  for try in 1 2 3; do run1 "$img" "$@" && return 0; echo "build failed (try $try), retrying" >&2; sleep 3; done
  return 1
}
run1() {
  img=$1; shift
  podman run --rm --cpus 3 --memory 6g -e CARGO_TARGET_DIR=/target -v "$T":/target:z \
    -v "$PWD":/ws:z -v "$HOME/.cache/dsdtb-cargo":/root/.cargo/registry:z -w /ws "$img" "$@"
}
case "$1" in
  musl) run dsdtui-musl cargo build --release -p dsd-toolbox-tui --target x86_64-unknown-linux-musl ;;
  test) run dsdtui-build cargo test -p dsd-toolbox-tui ;;
  *) run dsdtui-build cargo build --release -p dsd-toolbox-tui ;;
esac
