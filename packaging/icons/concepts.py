#!/usr/bin/env python3
"""Icon concepts from FLUX.1 [schnell] through the ComfyUI API.

    concepts.py --out concepts/run1            # the built-in prompts, 4 seeds each
    concepts.py --out concepts/run1 --prompts my-prompts.txt --seeds 8 --host http://localhost:8188

Sends each (prompt, seed) to the workflow in workflows/flux1-schnell-icon.json, saves the PNGs as <out>/pNN-sSEED.png and a contact
sheet <out>/sheet.png (Pillow; ImageMagick `montage` when Pillow is missing). An on-demand ComfyUI service may take about a minute to answer the first call. Standard library only, apart from the optional Pillow for the sheet.
Without a reachable host it exits 2 and says so; nothing else in packaging/icons needs the GPU.
"""

import argparse
import json
import os
import pathlib
import shutil
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

HERE = pathlib.Path(__file__).resolve().parent
STYLE = (
    "flat vector app icon, one centred symbol on a rounded square, bold simple geometric shapes, thick lines, "
    "limited palette of deep blue and white with one bright accent, no text, no letters, no gradients, no shadows, plain background"
)
PROMPTS = [
    "a compact disc seen from above whose grooves turn into a square wave of one-bit pulses, "
    + STYLE,
    "an audio waveform made of a row of vertical bars inside a circular disc ring, "
    + STYLE,
    "a one-bit pulse stream, a stepped square wave, running across a record disc with a centre hole, "
    + STYLE,
    "a stylised toolbox or wrench combined with a sound wave and a disc, " + STYLE,
]


def call(host, path, data=None, timeout=60):
    req = urllib.request.Request(
        host + path,
        data=None if data is None else json.dumps(data).encode(),
        headers={"Content-Type": "application/json"},
    )
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return r.read()


def wait_up(host, limit):
    """The first connection starts ComfyUI on demand; poll until the API answers."""
    t0 = time.time()
    while time.time() - t0 < limit:
        try:
            call(host, "/system_stats", timeout=limit)
            return True
        except (urllib.error.URLError, OSError, TimeoutError):
            time.sleep(3)
    return False


def generate(host, workflow, prompt, seed, timeout):
    wf = json.loads(json.dumps(workflow).replace("@PROMPT@", json.dumps(prompt)[1:-1]))
    wf["5"]["inputs"]["seed"] = seed
    pid = json.loads(call(host, "/prompt", {"prompt": wf}))["prompt_id"]
    t0 = time.time()
    while time.time() - t0 < timeout:
        hist = json.loads(call(host, "/history/" + pid))
        if pid in hist:
            for out in hist[pid]["outputs"].values():
                for im in out.get("images", []):
                    q = urllib.parse.urlencode(
                        {
                            "filename": im["filename"],
                            "subfolder": im["subfolder"],
                            "type": im["type"],
                        }
                    )
                    return call(host, "/view?" + q)
            raise RuntimeError(
                "no image in the result: " + json.dumps(hist[pid].get("status"))
            )
        time.sleep(1)
    raise TimeoutError(f"no result in {timeout} s")


def contact_sheet(files, out, cols):
    try:
        from PIL import Image, ImageDraw
    except ImportError:
        if shutil.which("montage"):
            subprocess.run(
                [
                    "montage",
                    *map(str, files),
                    "-tile",
                    f"{cols}x",
                    "-geometry",
                    "256x256+4+4",
                    str(out),
                ],
                check=True,
            )
            return
        print("no Pillow and no ImageMagick: contact sheet skipped", file=sys.stderr)
        return
    cell = 256
    rows = (len(files) + cols - 1) // cols
    sheet = Image.new("RGB", (cols * cell, rows * cell), "white")
    for i, f in enumerate(files):
        im = Image.open(f).convert("RGB").resize((cell - 4, cell - 4))
        sheet.paste(im, ((i % cols) * cell + 2, (i // cols) * cell + 2))
        ImageDraw.Draw(sheet).text(
            ((i % cols) * cell + 6, (i // cols) * cell + 4), f.stem, fill="red"
        )
    sheet.save(out)


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--host", default=os.environ.get("DSDTB_COMFYUI_URL", "http://localhost:8188"))
    ap.add_argument("--out", required=True, type=pathlib.Path)
    ap.add_argument(
        "--prompts",
        type=pathlib.Path,
        help="one prompt per line (default: the built-in list)",
    )
    ap.add_argument("--seeds", type=int, default=4, help="images per prompt")
    ap.add_argument("--first-seed", type=int, default=1)
    ap.add_argument(
        "--workflow",
        type=pathlib.Path,
        default=HERE / "workflows" / "flux1-schnell-icon.json",
    )
    ap.add_argument(
        "--start-timeout",
        type=int,
        default=240,
        help="seconds to wait for ComfyUI to come up",
    )
    ap.add_argument("--timeout", type=int, default=300, help="seconds per image")
    ap.add_argument("--cols", type=int, default=4)
    a = ap.parse_args()
    prompts = (
        [p.strip() for p in a.prompts.read_text().splitlines() if p.strip()]
        if a.prompts
        else PROMPTS
    )
    workflow = json.loads(a.workflow.read_text())
    if not wait_up(a.host, a.start_timeout):
        print(
            f"concepts.py: {a.host} does not answer (set --host or DSDTB_COMFYUI_URL). The icon pipeline works without it: see README.md",
            file=sys.stderr,
        )
        return 2
    a.out.mkdir(parents=True, exist_ok=True)
    files = []
    for pi, prompt in enumerate(prompts, 1):
        for s in range(a.first_seed, a.first_seed + a.seeds):
            f = a.out / f"p{pi:02d}-s{s}.png"
            if not f.exists():
                t0 = time.time()
                f.write_bytes(generate(a.host, workflow, prompt, s, a.timeout))
                print(f"{f.name}  {time.time() - t0:.1f} s", flush=True)
            files.append(f)
    (a.out / "prompts.txt").write_text(
        "\n".join(f"p{i:02d}: {p}" for i, p in enumerate(prompts, 1)) + "\n"
    )
    contact_sheet(files, a.out / "sheet.png", a.cols)
    print("saved", len(files), "candidates and", a.out / "sheet.png")
    return 0


if __name__ == "__main__":
    sys.exit(main())
