# Provenance

This crate is GPL-3.0-or-later (the app's licence). What it adapts, and from where:

| Part | Adapted from | Licence of the origin |
|---|---|---|
| `src/ps3/` (SACD Ripper client, `fetch`, simulator `sim.rs`, `codec.rs` protobuf messages, the golden transcripts in `tests/ps3_golden/`, `src/bin/ps3sim.rs`) | `rust/pysacd-remote` of pysacd (internal repository `pysacd-work`, pull request !1464, branch `feat/rust-remote`), itself a port of pysacd's `remote.py`. The protobuf messages (`REQ_*`/`RESP_*` of the DISC_OPEN, DISC_SIZE, DISC_READ and DISC_CLOSE exchange) follow the wire format of the PS3 server of sacd-ripper. | GPL-2.0-or-later (pysacd and sacd-ripper), used under "or later" |
| `src/naming.rs`, `src/text.rs` | pysacd `convert.py` (templates, name rules, collision rules) and `safetext.py` | GPL-2.0-or-later |
| `src/tags.rs`, `src/id3.rs` | pysacd `tagging.py` (tags from the TOC, Picard's frame mapping) and the byte layout of mutagen's ID3 writer (observed by comparing output, no code copied) | GPL-2.0-or-later; mutagen is only observed |
| `src/musicbrainz.rs` | pysacd `musicbrainz.py` (candidate search, `clean_release` validation, medium scoring and ranking, via-stereo match, cover fetch with host-restricted redirects) and the overlay of `tagging.py` (`apply_musicbrainz`). The HTTP client is `ureq` (rustls) with the 1 request a second rule. | GPL-2.0-or-later |
| `src/sbcompat.rs` | pysacd `sbcompat.py` (`_render_id3`: the tag sacd_extract writes; the quirks are kept so the bytes match) | GPL-2.0-or-later |
| `src/extract.rs` (DSF and DSDIFF options) | pysacd `sbwriter.py` and `extract.py`: the options passed to the scarletbook output layer for DSF and DSDIFF, the markers and comments | GPL-2.0-or-later |

Used as a library, not copied: `scarletbook` 1.3.4 (MIT OR Apache-2.0) reads the image, decodes DST and
lays out the DSF and DSDIFF bytes.

pysacd itself is never shipped or called. It is the test oracle: `tests/oracle.rs` and
`scripts/compare-with-pysacd.sh` compare this crate's output with pysacd's, byte for byte.
