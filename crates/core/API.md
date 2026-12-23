# dsd_toolbox_core API

Shell-independent. No UI types; every type is `serde` (JSON). Work runs on worker threads.

## Core
- `let (core, rx) = Core::new();` `Core` is `Clone + Send + Sync`; `rx: Receiver<Event>`.
- `core.submit(JobSpec) -> JobId` queues a job (one runs at a time; `set_max_parallel(n)`).
- `core.cancel(id)`, `cancel_all()`: queued jobs end at once; a running job stops at its next progress call and deletes its partial output.
- `core.retry(id)` (failed/cancelled only), `core.remove(id)` (finished only), `core.jobs()`, `core.job(id)`, `core.results()`, `core.clear_results()`, `core.wait(id, timeout)` (tests).
- `core.probe_iso(path) -> Result<DiscInfo, String>`: areas, tracks, titles, seconds of an SACD ISO.
- `core.ps3_status(host, port)`, `core.probe_ps3(host, port)`: whether the PS3 answers, and its disc (table of contents only). `host` is a plain name or IP address (`check_ps3_address`); a URL, a path or `host:port` is refused before any network use. The protocol has no authentication and no encryption; the app opens no listening port.
- `core.measure_status()`: reports "coming in a later beta" for now.
- `default_output_dir()`: `~/Music/DSD Toolbox`.

## Job specs (`JobSpec`, tagged by `kind`)
- `Convert(ConvertSpec{input, out_dir, rate_hz, format, bits})`: DSF/DFF (DSD64) to PCM, rate 88200/176400/352800 (dsd2pcm 0.2.1). `format` `wav|flac|aiff|alac` (default wav; ALAC `.m4a` is 16-bit only, title/artist/album are carried over from a DSF's ID3 tag), `bits` 16|24 (default 24; 16-bit is TPDF-dithered with a fixed seed). FLAC is written with flac-codec (streaming; title/artist/album as Vorbis comments and the cover as a PICTURE block, from a DSF's ID3 tag). Output `<out_dir>/<stem>-<rate>[-16bit].<ext>`.
- `Upsample(UpsampleSpec{input, out_dir, mult, container})`: DSF/DFF/WAV/FLAC in, `mult` 64 (PCM input only), 128, 256, 512, 1024; container Dsf or Dff. Output `<stem>-DSD<mult>.<ext>`.
- `DiscIso(IsoSpec{iso, out_dir, area, tracks, container})`: `area` `stereo|multichannel|both` (`both`: every area the disc has, each in its own album folder); extract tracks (empty = all) to `<out_dir>/<album>/NN Title.dsf|dff` (scarletbook 1.3.4).
- `DiscPs3(Ps3Spec{host, port, out_dir, area, tracks, container})`: the same from a disc in a PS3 running SACD Ripper (port 2002 by default). A cancelled copy leaves no partial file.
- `Measure(MeasureSpec)`: accepted, then fails with "... coming in a later beta".

## Progress and results
`Event` (tagged `type`/`data`): `Job(Job)` on every change (state `queued|running|done|failed|cancelled`, `pct` 0..100, `message`, `elapsed_ms`; about 10 per second at most), `Result(JobResult)` when finished (input, output, outputs, out_dir, duration_ms, outcome `done|failed(msg)|cancelled`, detail), `Removed(id)`.
Engines never write the final file name until complete (temporary file, then rename).

## Seams
`Ps3Backend` trait (`status`, `copy`) is where the Rust PS3 client plugs in: `Core::with_ps3_backend(Arc<dyn Ps3Backend>)`. Default `SacdPs3`.
