//! Property: whatever the bytes ask for (rate, bit depth, channels, samples), encoding with the app's FLAC
//! wrapper and decoding gives the same samples. Run: `cargo +nightly fuzz run flac_roundtrip`.
#![no_main]

#[path = "../../crates/core/tests/flac_roundtrip_common.rs"]
mod common;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let dir = tempfile::tempdir().unwrap();
    common::from_bytes(data, dir.path());
});
