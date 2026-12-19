#!/bin/bash
# Compares this crate's DSF output with pysacd's (the oracle), byte for byte, for one ISO.
#   compare-with-pysacd.sh ISO [extra convert arguments]
# Environment: PYSACD_SRC (a pysacd source tree with its engine built), SACD_BIN (the built
# dsd-toolbox-sacd), WORK (scratch directory on a disk, not tmpfs). Never writes to the ISO.
set -u
PYSACD_SRC=${PYSACD_SRC:?set PYSACD_SRC to a pysacd source tree (src/ with _sacdconv.so)}
B=${SACD_BIN:-target/release/dsd-toolbox-sacd}
w=${WORK:-$PWD/.compare}/run
iso="$1"; shift
rm -rf "$w"; mkdir -p "$w/h"
export PYTHONPATH=$PYSACD_SRC
HOME=$w/h python3 -m pysacd convert --no-musicbrainz --no-cover -j 3 -o "$w/o" "$@" "$iso" >"$w/o.log" 2>&1; orc=$?
RAYON_NUM_THREADS=3 "$B" convert --encoder "pysacd $(PYTHONPATH=$PYSACD_SRC python3 -c 'import pysacd;print(pysacd.__version__)')" -o "$w/r" "$@" "$iso" >"$w/r.log" 2>&1; rc=$?
echo "pysacd rc=$orc ours rc=$rc files: $(find "$w/o" -type f | wc -l) / $(find "$w/r" -type f | wc -l)"
if diff -r "$w/o" "$w/r" >/dev/null 2>&1; then echo "IDENTICAL: $(find "$w/o" -type f | wc -l) files"; st=0; else echo DIFFER; diff -rq "$w/o" "$w/r" | head -10; st=1; fi
rm -rf "$w"
exit $st
