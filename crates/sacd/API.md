# dsd-toolbox-sacd: API

Rust library `dsd_toolbox_sacd` and the CLI `dsd-toolbox-sacd`: copy an SACD from an ISO image or from a
PS3 running SACD Ripper to DSF or DSDIFF, with pysacd's names and tags. No Python anywhere. It reads the
disc and lays out the files with the `scarletbook` crate (1.3.4, DST decoding included); this crate adds
the naming, the tags, the PS3 client, salvage reporting and the progress stream.

## The one call

```rust
use dsd_toolbox_sacd::{copy, from_spec, CancelToken, Container, Options, Areas, Event};

let source = from_spec("/path/disc.iso");          // or "192.0.2.10:2002" for a PS3
let options = Options { output_dir: "/music".into(), container: Container::Dsf, ..Options::default() };
let cancel = CancelToken::new();                    // clone it into the UI thread; cancel() stops the copy
let report = copy(source.as_ref(), &options, &cancel, &mut |event: Event| { /* progress */ })?;
// report.files, report.gaps, report.failed, report.skipped, report.exit_code()
```

`copy` blocks the calling thread (run it on a worker thread). It is synchronous and uses rayon's global pool
for DST decoding (set `RAYON_NUM_THREADS` to cap it). Errors are `dsd_toolbox_sacd::Error`
(`Io`, `Disc`, `Ps3`, `Cancelled`, `Refused`); `Cancelled` leaves no partial file behind.

## Sources

`trait DiscSource { fn label(&self) -> String; fn open(&self, want: Want, ctx: &mut Ctx) -> Result<Opened>; }`

- `IsoSource(PathBuf)`: an ISO (plain 2048-byte sectors, or the raw 2054/2064-byte layouts).
- `Ps3Source::new(host, port)` / `Ps3Source::parse("host:port")`: the SACD Ripper server (default port 2002).
  `open` copies the TOCs and the audio of the wanted areas into a temporary sparse ISO inside
  `Options::workdir` (default: the output folder), with reconnects, a minimum-rate watchdog and cancel
  within a second; the temporary file is deleted when `Opened` is dropped. `Want::Toc` copies only the TOCs.
- `from_spec(&str) -> Box<dyn DiscSource>`: `host:port` is a PS3, anything else a path.
- `Opened { image: Arc<dyn ReadAt + Send + Sync>, name }`: the readable disc. `open_disc(&image)` gives the
  scarletbook `Disc`. Your own source implements `DiscSource` and builds `Opened::new(image, name)`.

## Listing

```rust
let opened = source.open(Want::Toc, &mut Ctx { cancel: &cancel, events: &mut |_| {}, workdir: &tmp })?;
let info: DiscInfo = read_info(&opened.image)?;   // serde::Serialize
```

`DiscInfo`: album/disc title and artist, publisher, copyright, catalogue number, barcode, date, hybrid,
version, set size/number, sectors, warnings and `areas: Vec<AreaInfo>`. `AreaInfo`: `area`
(`"stereo"`/`"multichannel"`), channels, layout (`Stereo`, `5.0`, `5.1`), coding (`DSD`/`DST`),
`tracks: Vec<TrackInfo>` (number, title, performer, composer, isrc, genre, start_frame,
duration_frames, seconds). Frames are 75 per second.

## Options (defaults are pysacd's)

| Field | Default | |
|---|---|---|
| `container` | `Dsf` | `Dsf`; `Dff` (DSDIFF, DST decoded to DSD); `DffDst` (DSDIFF keeping the DST frames; a plain-DSD area gives `Dff` with a warning) |
| `output_dir` | `.` | |
| `dir_template` | `{albumartist}/{album} [{edition}]` | `/` separates folders |
| `file_template` | `{disc_prefix}{tracknumber:02d} - {title}` | extension is added |
| `stereo_edition`, `multichannel_edition` | `SACD`, `SACD {layout}` | `{edition}` |
| `areas` | `Stereo` | `Stereo`, `Multichannel`, `Both` |
| `tracks` | all | track numbers |
| `disc` | `None` | `Some((n, m))`: disc n of m |
| `pauses` | false | include the pauses between tracks |
| `allow_silence`, `salvage` | false | see below |
| `overwrite` | false | else existing files are skipped |
| `portable_names` | false | also replace `<>:"\|?*` |
| `id3_version` | 3 | DSF tag: 3 or 4 |
| `dry_run` | false | fill `Report::planned`, write nothing |
| `encoder` | `dsd-toolbox-sacd X.Y.Z` | the ENCODER tag (and the DSDIFF machine comment) |
| `exact` | false | read the area up to a track far into it; by default such a track starts at a searched position (exact on a well-formed disc), verified in the background, a refuted start sets `Report::refuted_from` (exit 1) |
| `musicbrainz` | false (the CLI turns it on, as pysacd) | look the disc up by barcode, then catalogue number, and take names and tags from the matching release (`mb_release`: a named release; `mb_text_search`: title search as a last resort) |
| `cover`, `cover_size`, `cover_file` | true, `1200`, `cover.jpg` | embed the front cover (DSF ID3 and the DSDIFF ID3 chunk), its size (250, 500, 1200, full), and the file saved next to the tracks (empty: none) |
| `fetch` | live service | `FetchHandle` around a `musicbrainz::Fetch`: recorded answers for tests |

Template fields: albumartist album artist title composer date year originalyear label catalognumber barcode
tracknumber tracktotal discnumber disctotal disc disc_prefix edition layout channels format. Python
format specs work (`{tracknumber:02d}`); empty `[]` and `()` are removed; hostile text is neutralised;
two tracks that differ only in case get ` (2)`; a folder that holds another disc's files (by catalogue
number, barcode or set) is avoided with ` [<catalogue number>]`.

DSF tags: title, artist, album, album artist, composer, lyricist, arranger, comment, ISRC, track and
disc numbers and totals, date, genre, label, copyright, catalogue number, barcode, media (`SACD` or
`Hybrid SACD`), encoder; ID3v2.3 UTF-16 (or v2.4), byte for byte what pysacd writes. DSDIFF files get
the sacd_extract ID3 chunk, `DIAR`/`DITI`, markers and the two file-history comments, as `pysacd-extract -p`.
MusicBrainz (`musicbrainz.rs`, a port of pysacd's client with its validation of third-party JSON and
its choice of the best medium): needs a confident match (same track count and mean length difference of at
most 3 s, or ISRCs on half the tracks, or a named release); then album, artist, title, date, label,
catalogue number, MusicBrainz ids, disc and track numbers come from the release. The service gets at most one
request a second, a User-Agent that names the project (`dsd-toolbox-sacd/X (https://github.com/dsd-toolbox)`),
https only (rustls, no OpenSSL), responses capped in size and time, covers only from coverartarchive.org
and archive.org. Lookup failures are warnings; the disc's own text is used. Not done: FLAC and WAV.

## Events

`copy` calls the closure with `Event`, which serialises to one JSON object (`{"event": ...}`); the CLI
prints them with `--progress-json`, one per line on standard output.

| `event` | fields |
|---|---|
| `network` | `stage` (`connecting`, `copying`, `reconnecting`, `done`), `done_sectors`, `total_sectors` (PS3 only; before the files are written) |
| `plan` | `area`, `tracks`, `dirs` |
| `track_start` | `index`, `count`, `number`, `path` |
| `progress` | `done_bytes`, `total_bytes`, `percent` (0 to 100, over the whole run), `message` |
| `track_done` | `number`, `path`, `bytes`, `missing_frames`, `invalid_frames` |
| `skipped` | `number`, `path`, `reason` (exists, no audio, past the end of the image) |
| `gap` | `gap`: `area`, `track`, `first_frame`, `end_frame`, `kind` (`missing`, `invalid`, `unreadable`) (salvage) |
| `note` | `message` (the MusicBrainz release that matched, no match, no cover) |
| `warning` | `message` |
| `done` | `files`, `gaps`, `failed`, `skipped` |

A failure of the whole run is the `Err` of `copy`; the CLI prints `{"event":"error","message":...}`.

## Cancel

`CancelToken` (clone, `cancel()`, `is_cancelled()`). It is checked before each 4 MiB chunk written and
inside every network wait, so a cancel takes effect within a chunk or a second. A cancelled run returns
`Err(Error::Cancelled)`, removes its partial files (`.name.pid.part`) and the temporary PS3 copy. Files
already finished stay.

## Damaged discs and salvage

Audio the image lacks or that does not decode is written as filler (silence for missing frames, 0x55 for
DST that fails). Without `salvage`, `TrackDone` reports the counts and a run in which the filler would
exceed the audio by more than 750 frames stops with `Error::Refused` unless `allow_silence`. With
`salvage`, a read error of the source is taken as unreadable sectors instead of stopping the copy, tracks
that lie past the end of the image are skipped, every gap is reported as `Event::Gap` and in
`Report::gaps`, and `Report::exit_code()` is 3 (pysacd's "converted, with damage"; 1 when a file failed).

## CLI

```
dsd-toolbox-sacd toc [--json] IMAGE|HOST:PORT...
dsd-toolbox-sacd convert [-f dsf|dff|dff-dst] [-o DIR] [-a stereo|multichannel|both] [-t 1,4,5]
    [--dir-template T] [--file-template T] [--stereo-edition E] [--multichannel-edition E] [--disc N/M]
    [--pauses] [--salvage] [--allow-silence] [--overwrite] [--portable-names] [--id3-version 3|4]
    [--exact] [--no-musicbrainz] [--mb-release ID] [--mb-text-search] [--no-cover] [--cover-size 250|500|1200|full]
    [--cover-file NAME] [-n] [-j THREADS] [--progress-json] [--encoder TEXT] IMAGE|HOST:PORT...
dsd-toolbox-sacd ps3sim ISO [--listen ADDR:PORT] [--rate B/S] [--latency S]
```

Exit status: 0, 1 (a failure), 2 (usage), 3 (damaged but converted), 130 (cancelled). The MusicBrainz lookup is on unless `--no-musicbrainz`. Not in the CLI: `submit-isrcs`, `mb-login`, FLAC/WAV.
The hidden `--mb-replay DIR` and `--mb-record DIR` answer from, or record into, a folder of responses (one file
per URL), for comparing with pysacd without the live service.

## Tests

`cargo test -p dsd-toolbox-sacd` runs the unit tests, 35 PS3 protocol tests (golden transcripts recorded
from pysacd's client, plus a simulator), and copies of the synthetic CC0 disc `testdata/full-text.iso`
(ISO, PS3 through the simulator, cancel, salvage). With `DSDTB_PYSACD_SRC` set to a pysacd 0.6.1 source
tree whose engine is built (and `DSDTB_TESTDATA` when the test binary runs elsewhere than it was built),
three more tests compare (a MusicBrainz release with a cover included; pysacd is given the same responses) the output byte for byte with pysacd's (`pysacd convert` for DSF,
`pysacd-extract -p` for DSDIFF; the time in the DSDIFF comment is the only difference allowed).
`scripts/compare-with-pysacd.sh ISO` does the same for a real disc.
