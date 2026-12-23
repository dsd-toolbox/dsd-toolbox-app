# WavPack: design note and provenance

Status: design only, nothing is implemented. Parent: #13. Depends on the first beta (#18).
Vector commands below were run with `wavpack`/`wvunpack` 5.8.1 (libwavpack 5.8.1) on 23 Dec 2026.

## Goal

A pure-Rust crate, `MIT OR Apache-2.0` (like the other libraries, not the app's GPL), that
**reads** WavPack first (PCM, DSD, hybrid with `.wvc`) and **writes** second (lossless PCM and
DSD, tags carried over). Convert, Upsample and the other tools then accept `.wv`.

## Crate boundary

Working name `wavpack-rs`; it lives with the shared DSF/DFF format code once that consolidation
happens (until then in its own directory of this workspace, no dependency on `dsd-toolbox-core`).

In the crate:
- block and sub-block parsing (32-byte block header, metadata sub-blocks, `.wvc` block pairing);
- the PCM decoder (decorrelation passes, entropy decoder, joint stereo, 8 to 32-bit integer and
  float), the hybrid decoder (lossy `.wv` alone, lossless with `.wvc`);
- the DSD decoder (WavPack 5 packed or fast/high DSD modes, 1-bit samples out as DSD bytes);
- APEv2 tags, the stored file wrapper (original WAV/DSF/DFF header) and MD5 block;
- later: the matching encoders.

Outside the crate (stay in the app crates): DSF/DSDIFF writing and PCM conversion, resampling,
file naming, the CLI. The crate's interface is sample-oriented: a reader that yields
`Stream { format, channels, rate, mode }` and frames, `std::io::Read + Seek` in, no I/O policy.
Its DSD output is plain interleaved 1-bit bytes, so the existing DSD code consumes it unchanged.
A `.wvc` is passed as a second reader; the crate never guesses file names.

Second opinion on this boundary: requested from the Reviewer on the pull request that adds this
note; their answer is recorded there and changes here if it differs.

## Specification and reference files

- WavPack file format description (`doc/WavPack5FileFormat.pdf`, and the technical notes in the
  `doc/` directory of the reference repository): block header, flags, sub-block ids.
- Reference implementation `dbry/WavPack` (BSD 3-clause): `src/unpack.c`, `unpack_floats.c`,
  `unpack_dsd.c`, `read_words.c`, `open_utils.c` (read side); `pack.c`, `pack_utils.c`,
  `pack_dsd.c`, `write_words.c` (write side, later).
- Reference tools `wavpack` and `wvunpack` 5.x as black boxes: vector generator and oracle.

## Provenance rules

- Algorithms are ported from the reference code, which is BSD 3-clause: keep its copyright notice
  and licence text in `PROVENANCE.md` of the crate and the `NOTICE` of the app, and name the
  upstream file and version of every ported function in a comment or in `PROVENANCE.md` (as
  `crates/sacd/PROVENANCE.md` does for pysacd).
- Ported means re-expressed in safe Rust, not translated line by line with `unsafe`; no C is linked.
- GPL code (for example other WavPack decoders such as ffmpeg's) is never read for porting.
- The clean-room wall (scarletbook-rs SACD and DST source) is not touched by this work.

## Test vectors

Vectors are made by the reference encoder from small generated inputs, so no third-party audio is
committed. Generated sources (a seeded 1 s stereo 16-bit signal, a seeded random-bit 2-channel
DSD64 DSF) are produced by a short script kept in `scripts/wavpack-vectors.sh` (to be added with
the crate); the commands it runs:

```sh
# PCM, lossless
wavpack -y pcm.wav -o lossless.wv
# PCM, hybrid with correction file (-b = bits/sample target, -c = also write .wvc)
wavpack -y -b256 -c pcm.wav -o hybrid.wv          # makes hybrid.wv and hybrid.wvc
# more PCM coverage: -f fast, -h high, -x6 extra, --cross-decorr, 24-bit and float inputs,
# mono, 8-channel, and 32-bit via sox-made WAV
# DSD
wavpack -y syn.dsf -o dsd.wv                      # DSF in; DSDIFF input likewise
```

Expected outputs from the reference decoder, which become the golden files:

```sh
wvunpack -y -w lossless.wv -o -                    # PCM as WAV on stdout
wvunpack -y -cc hybrid.wv -o hybrid.wav            # uses hybrid.wvc; must equal pcm.wav
wvunpack -y --dsf dsd.wv -o back.dsf               # must equal syn.dsf byte for byte
wvunpack -ss dsd.wv                                # block summary: mode, rate, wrapper, MD5
```

Checked on 23 Dec 2026: the hybrid round trip equals the source WAV and the DSD round trip equals
the source DSF. Corruption and truncation vectors are made by cutting or flipping bytes of these
files; the decoder must return an error, never panic (also under `cargo fuzz`).

## Oracle rule

For every vector the crate's decoder must return samples identical to the reference decoder's:
PCM compared as raw samples (`wvunpack --raw`), DSD as bytes, hybrid with and without `.wvc`
(without it, the lossy output must match `wvunpack` of the `.wv` alone, bit for bit). A test
runs both and compares; the reference tools are only a test dependency, never shipped or linked.
A mismatch is a bug in our decoder unless the reference is shown wrong, and then the case is
reported upstream. Writing (later) is gated the same way: our encoder's `.wv` must decode to the
source with `wvunpack`, and `wvunpack -m` must verify the stored MD5.

## Order of work

1. Reader, PCM lossless; 2. hybrid and `.wvc`; 3. DSD; 4. tags and wrapper; 5. app integration
(Convert, Upsample accept `.wv`); 6. writer, PCM then DSD. Each step is its own pull request
with its vectors.
