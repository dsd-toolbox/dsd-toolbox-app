#!/usr/bin/env python3
"""cleanup_svg.py <in.svg> <out.svg>: round numbers in vtracer output to one decimal, drop tiny paths, set a viewBox. Standard library only."""

import re
import sys

with open(sys.argv[1], encoding="utf-8") as f:
    src = f.read()
w = int(re.search(r'width="(\d+)"', src).group(1))
h = int(re.search(r'height="(\d+)"', src).group(1))
limit = 0.001 * w * h


def num(m):
    v = round(float(m.group(0)), 1)
    return str(int(v)) if v == int(v) else str(v)


def keep(path_tag):
    d = re.search(r' d="([^"]*)"', path_tag).group(1)
    pts = [float(x) for x in re.findall(r"-?\d+(?:\.\d+)?", d)]
    xs, ys = pts[0::2], pts[1::2]
    return not xs or (max(xs) - min(xs)) * (max(ys) - min(ys)) >= limit


paths = [p for p in re.findall(r"<path\b[^>]*/>", src) if keep(p)]
paths = [re.sub(r'(?<=[ ,MLCZ"(])-?\d+\.\d+', num, p) for p in paths]
body = "\n".join("  " + p for p in paths)
with open(sys.argv[2], "w", encoding="utf-8") as f:
    f.write(
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}">\n{body}\n</svg>\n'
    )
print(f"{len(paths)} paths kept")
