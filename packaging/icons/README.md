# App icons

`icon.svg` (512 grid, master) and `icon-small.svg` (16 grid, for 16 to 32 px) are the only hand-kept files. Everything else is generated:

    ./make-icons.sh            # writes every size; deterministic (resvg 0.51.0, pack/ with the ico and icns crates)
    ./make-icons.sh --check    # fails when a committed icon differs from what the SVGs render to

| output | for |
|---|---|
| `packaging/data/icons/hicolor/{16,24,32,48,64,128,256,512}x.../apps/org.dsdtoolbox.DsdToolbox.png` and `scalable/apps/...svg` | Flatpak, RPM, DEB, tarball and `install.sh` (all copy the `hicolor` tree) |
| `apps/tauri/src-tauri/icons/{32x32,128x128,128x128@2x,icon}.png`, `icon.ico` (16 to 256), `icon.icns` (16 to 1024) | the Tauri bundle (`tauri.conf.json`, `packaging/tauri.bundle.conf.json`): Windows and macOS |
| `apps/tauri/ui/favicon.svg`, `favicon.ico` | the web view |

Tools: `cargo install --locked resvg@0.51.0` (and `vtracer@0.6.5` for the FLUX route), Python 3 with Pillow for `compare.py` and the contact sheet.

## Concepts from FLUX.1 [schnell] (optional, needs the GPU service)

    ./concepts.py --out concepts/run1                 # 4 prompts x 4 seeds, contact sheet in concepts/run1/sheet.png
    ./vectorise.sh concepts/run1/p02-s3.png candidate.svg   # vtracer + clean-up; a start, not a master

`concepts.py` talks to a ComfyUI server (`--host`, or the `DSDTB_COMFYUI_URL` environment variable; default `http://localhost:8188`) with the workflow in `workflows/flux1-schnell-icon.json`. Without the service it exits 2 and nothing else here changes.
A vectorised concept is rough: redraw it as `icon.svg`, draw `icon-small.svg` by hand for 16 to 32 px, run `make-icons.sh`.

## Judge a change

    ./compare.py /tmp/sheet.png "new=icon.svg,icon-small.svg" "old=old.png"

draws 16, 24, 32 and 48 px on a light and a dark background, 1:1 and 4x. Choose the master by that sheet, not by the 512 px view.
