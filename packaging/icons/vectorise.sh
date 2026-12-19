#!/bin/sh
# Vectorise a chosen FLUX concept: vectorise.sh <concept.png> <out.svg>
# vtracer (Rust, `cargo install --locked vtracer@0.6.5`) in colour mode with a flat-icon preset, then a clean-up: coordinates to one decimal,
# paths whose box is under 0.1 % of the canvas dropped. The result is a starting point for icon.svg, NOT the master: redraw the details
# by hand, check it at 16 to 48 px, and make icon-small.svg yourself (that is the point of the small variant).
set -eu
[ $# -eq 2 ] || { echo "usage: vectorise.sh <concept.png> <out.svg>" >&2; exit 2; }
command -v vtracer >/dev/null || { echo "vtracer missing: cargo install --locked vtracer@0.6.5" >&2; exit 1; }
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
vtracer --input "$1" --output "$tmp/raw.svg" --colormode color --hierarchical stacked --filter_speckle 8 --color_precision 5 \
        --gradient_step 16 --corner_threshold 60 --segment_length 6 --path_precision 1
python3 -I "$(dirname "$0")/cleanup_svg.py" "$tmp/raw.svg" "$2"
ls -l "$2"
