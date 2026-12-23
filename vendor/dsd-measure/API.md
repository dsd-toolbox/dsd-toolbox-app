# dsd-measure library API (for the app's Measure page)

Crate `dsd-measure` (library) links `dsd-signal` (generic DSP). All entry points are blocking
functions meant to run on a worker thread. They take a `&dyn Control` for progress and
cancellation, read and write files in pieces, and never hold a whole file in memory (peak RSS is
about 190 MB for any length of DSD256 audio; see `tests/memory.rs`).

## Progress and cancel

```rust
pub trait Control: Sync {
    fn progress(&self, fraction: f64, text: &str) {}   // 0.0 to 1.0 for the whole run
    fn cancelled(&self) -> bool { false }              // polled every few MB of input
}
pub struct NoControl;                                  // no progress, never cancelled
pub struct Flag { pub cancel: AtomicBool, pub on_progress: Option<Box<dyn Fn(f64,&str)+Send+Sync>> }
```

A cancelled run returns `Err(Error::Cancelled)`. The app keeps an `Arc<Flag>` per run, sets
`flag.cancel()` from its UI thread and shows `on_progress`.

## Measure a file (available now)

```rust
dsd_measure::fileanalysis::analyse_file(
    path: &Path, ctl: &dyn Control, with_spectrum: bool, name: Option<&str>,
) -> Result<serde_json::Value>
```

Reads a DSF or DFF (DSD64 to DSD1024, 1 to 8 channels; compressed DST is refused with a message)
and returns the same JSON object as the Python `analyse_file` (what the web UI stored in
`results.json` for a file): `file` (format, rate, channels, seconds), `sha256`, `levels` per
channel and `level_overall` (peak, RMS, crest in dBFS and dB SACD), `dr` (Pleasurize Music
Foundation DR: `dr`, `dr_db`, per channel values; `null` with a reason in `not_run.dr` when the
file is shorter than one 3 s block), `bands` (bitstream power in four bands, dB re a 0 dB SACD
sine) and `spectrum` (about 270 log-spaced points, dB re the same reference, per channel).
Reported numbers agree with Python to the printed 0.01 dB (`tests/fileanalysis.rs`). Unreadable
or unsupported files return `Err(Error::Format(message))`; the message is fit to show.

Peak RSS 93 MB and 6 s for a 60 s DSD256 mono file (Python: 652 MB, 5 s).

## Produce a stimulus file (available now)

```rust
dsd_measure::encodefile::encode_to_file(
    source: &dyn Fn() -> Box<dyn Iterator<Item = Vec<f64>>>, n: usize, fs: u32, dsd_rate: u32,
    kind: dsd::Kind, path: &Path, ctl: &dyn Control,
) -> Result<modulator::EncodeInfo>
```

The reference modulator with its stability ladder, streaming PCM chunks to a DSF/DFF file.
`source` must be replayable (a failed ladder step restarts). `EncodeInfo` says which design was
used and how many samples overloaded.

## Building blocks

* `dsd::DsdFile::open(path)`, `.bits(channel, start, stop) -> Vec<i8>` (+1/-1), `.validate()`;
  `dsd::DsdWriter`, `dsd::write_file`, `dsd::convert` (DSF <-> DFF, bit exact).
* `decode::decode_stream` / `decode::decode`: DSD to PCM, streaming, bit-identical to
  `resample_poly` with the same taps.
* `wav::{read_wav, write_wav}`, `aiff::read_aiff`.
* `signals::*`: the test-signal generators of the Python tool.
* `modulator::{design_ntf, dsm_run, encode, encode_stream}`.

## Command line

`dsd-measure file PATH [--no-spectrum] [--out FILE]`, `dsd-measure stimulus --out FILE ...`,
`dsd-measure versions`; add `--stats` to print wall time and peak RSS.

## Not ported yet

Converter measurement (`run`, `quick`: the tone, noise, floor, linearity, modulation stages), the
null test, `modcheck`, `dr` for PCM files, reports and plots. They will return the same
`results.json` objects and use the same `Control` argument; the entry point will be
`measure::run(request, &dyn Control) -> Result<Value>`.
