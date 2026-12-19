# DSD Toolbox

A desktop and terminal app for DSD audio, written in Rust. One shared engine (`crates/core`) does the work; two
shells sit on top of it: a Tauri desktop app (`apps/tauri`) and a terminal UI (`apps/tui`).

## What it does (0.1.0-beta.1)

| Page | Status |
|---|---|
| Convert | DSD64 (DSF, DFF) to 24-bit WAV at 88.2, 176.4 or 352.8 kHz (`dsd2pcm`) |
| Upsample | DSD or PCM to DSD64 (PCM input only), DSD128, DSD256 and up (`dsd-upsample`) |
| Copy a disc | List and extract tracks of an SACD ISO to DSF or DFF (`scarletbook`) |
| Results | Every finished job: input, output, time, outcome |
| PS3 copy, Measure | Not yet: shown as "coming in a later beta" |

This is a beta. Windows and macOS builds are described in `packaging/README.md`.

## Build

    cargo build --release -p dsd-toolbox-tui
    cargo test --workspace --release --exclude dsd-toolbox-tauri

The desktop app also needs the webkit2gtk-4.1 and gtk3 development packages; `apps/tauri/NOTES.md` has the
container build and the Flatpak. Packages (Flatpak, RPM, DEB, tarball) are built from `packaging/`.

`crates/core/API.md` describes the engine's API for anyone writing another shell. Test files and their origin:
`testdata/README.md`.

## Licence

GPL-3.0-or-later (see `LICENSE`). The libraries it links (`dsd2pcm`, `dsd-upsample`, `scarletbook`) are
MIT OR Apache-2.0.
