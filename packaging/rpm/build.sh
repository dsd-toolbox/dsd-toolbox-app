#!/bin/sh
# Build RPMs in a Fedora 45 container. Output: packaging/dist/rpm/. Needs packaging/stage.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
ver=$(cat "$here/VERSION" | tr - "~")
mkdir -p "$here/dist/rpm"
podman run --rm --cpus 3 --memory 6g -v "$here":/pkg:Z -w /pkg registry.fedoraproject.org/fedora:45 sh -ec "
dnf -y install rpm-build desktop-file-utils libappstream-glib
rpmbuild -bb rpm/dsd-toolbox.spec --define '_topdir /tmp/rpmbuild' \
  --define 'pkgversion $ver' --define 'stagedir /pkg/stage' --define 'datadir_src /pkg/data'
cp /tmp/rpmbuild/RPMS/*/*.rpm /pkg/dist/rpm/
"
ls -l "$here/dist/rpm"
