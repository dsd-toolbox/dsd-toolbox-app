#!/usr/bin/env python3
"""compare.py <out.png> <label=big.svg[,small.svg] | label=image.png>...

A sheet to judge icons at 16, 24, 32 and 48 px on a light and a dark background (each shown 1:1 and magnified 4x, nearest neighbour,
so the pixels are visible), with the 256 px render on the left. SVGs are rendered with resvg like make-icons.sh does (the small SVG for
16 to 32 px, when given); a PNG is scaled down with Lanczos. Needs Pillow and resvg.
"""

import io
import subprocess
import sys

from PIL import Image, ImageDraw

SIZES = (16, 24, 32, 48)
BACKGROUNDS = (("light", (246, 247, 249)), ("dark", (22, 24, 29)))
ZOOM = 4


def render(svg, size):
    png = subprocess.run(
        ["resvg", "-w", str(size), "-h", str(size), svg, "-c"],
        check=True,
        capture_output=True,
    ).stdout
    return Image.open(io.BytesIO(png)).convert("RGBA")


def sized(spec, size):
    if spec.endswith(".png"):
        return Image.open(spec).convert("RGBA").resize((size, size), Image.LANCZOS)
    big, _, small = spec.partition(",")
    return render(small if small and size <= 32 else big, size)


def main():
    out, entries = sys.argv[1], [a.split("=", 1) for a in sys.argv[2:]]
    pad, label_w, row_h = 12, 150, 48 * ZOOM + 2 * 12
    col_w = {s: s * ZOOM + pad for s in SIZES}
    block_w = sum(col_w.values()) + pad
    width = label_w + 256 + pad * 2 + 2 * block_w
    sheet = Image.new(
        "RGB", (width, 40 + max(row_h, 256 + 2 * pad) * len(entries)), (200, 200, 205)
    )
    d = ImageDraw.Draw(sheet)
    d.text(
        (label_w + 256 + pad * 2 + 4, 6),
        "light background (1:1 next to 4x)",
        fill=(0, 0, 0),
    )
    d.text(
        (label_w + 256 + pad * 2 + block_w + 4, 6), "dark background", fill=(0, 0, 0)
    )
    y = 40
    rh = max(row_h, 256 + 2 * pad)
    for label, spec in entries:
        d.text((8, y + rh // 2), label, fill=(0, 0, 0))
        sheet.paste(
            Image.alpha_composite(
                Image.new("RGBA", (256, 256), BACKGROUNDS[0][1] + (255,)),
                sized(spec, 256),
            ).convert("RGB"),
            (label_w, y + pad),
        )
        for bi, (_, bg) in enumerate(BACKGROUNDS):
            x = label_w + 256 + pad * 2 + bi * block_w
            d.rectangle([x, y, x + block_w - 1, y + rh - 2], fill=bg)
            x += pad
            for s in SIZES:
                tile = Image.alpha_composite(
                    Image.new("RGBA", (s, s), bg + (255,)), sized(spec, s)
                )
                sheet.paste(tile.convert("RGB"), (x, y + pad))  # 1:1
                sheet.paste(
                    tile.resize((s * ZOOM, s * ZOOM), Image.NEAREST).convert("RGB"),
                    (x, y + pad + 56),
                )
                x += col_w[s]
        y += rh
    sheet.crop((0, 0, width, y)).save(out)


if __name__ == "__main__":
    main()
