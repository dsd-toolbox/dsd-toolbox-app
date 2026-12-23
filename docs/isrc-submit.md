# `isrc-submit`: ISRCs from a disc to MusicBrainz

Port of pysacd's `isrcsubmit.py` (sunset item, parent #34). The command reads the ISRCs stored in
the disc's TOC, finds the matching MusicBrainz release (barcode, catalogue number, or
`--mb-release ID`; `--mb-text-search` as a last resort), and submits each ISRC that the matching
recording does not have yet.

    dsd-toolbox-sacd isrc-submit [-u USER] [-n] [--mb-release ID] [--mb-text-search] DISC.iso

- **Dry run** (`-n`): prints the release, the tracks, the ISRCs and the XML that would be posted.
  Nothing is sent and no password is asked for. The release lookup is still made (read only).
- **Credentials** are never stored. The user name is `--user` or the first line on standard input;
  the password is the next line on standard input. On a terminal it is prompted for with the echo
  switched off; the terminal gets its settings back afterwards, also after Ctrl-C. Where the echo
  cannot be switched off (always on Windows) a warning says so before the prompt. The credentials go
  to musicbrainz.org over https with digest authentication, and to no other host.
- **Rate limit and User-Agent**: the same client as the lookup: one MusicBrainz request a second,
  a User-Agent naming the project, a retry with back-off on 429/503. The submission carries
  `client=dsd-toolbox-sacd-VERSION`.
- **What is submitted**: the stereo area's tracks, matched in order to the medium's tracks (the
  medium must have the same track count). Tracks without a well-formed ISRC, without a recording,
  or whose recording already has the ISRC are left out and listed.
- **Tests**: `crates/sacd/tests/isrc.rs` runs the plan and the POST against canned responses, and
  `src/digest.rs` checks the digest against the RFC 2617 vector. The tests in `src/musicbrainz.rs`
  check that credentials are refused to any other host, and the login exchange (401, challenge,
  second request) against canned answers. CI never submits.
