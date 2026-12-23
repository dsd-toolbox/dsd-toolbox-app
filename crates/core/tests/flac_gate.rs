//! The permanent FLAC quality gate. We do not maintain a FLAC library: every flac-codec update must pass
//! this before it is merged. Parts: (1) bit-exact round trips over a generated corpus, (2) conformance with
//! the reference `flac` and `metaflac` and with symphonia, (3) a seeded smoke run of the fuzz property,
//! (4) size and speed against `flac -5` and `flac -8` (baseline in tests/flac_baseline.txt).
//!
//! The reference tools come from the CI image (Fedora `flac`). When they are missing the tests that need them
//! fail if DSDTB_REQUIRE_FLAC=1 (set in CI) and are skipped with a message otherwise.

mod flac_roundtrip_common;

use dsd_toolbox_core::engine::flac::encode_pcm;
use dsd_toolbox_core::Tags;
use flac_roundtrip_common::{check, decode, reference_decode, roundtrip, RATES};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard};

/// The tests of this binary run one at a time. The size and speed test compares an in-process
/// encode with the reference encoder, so a parallel test taking the cores skews the ratio (CI saw
/// 5.3 to 7.6 against a baseline of 4.1 only when the other tests ran beside it).
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 32) as u32
    }
}

fn max(bits: u32) -> i32 {
    (1 << (bits - 1)) - 1
}

/// Edge signals, interleaved, `frames` frames of `ch` channels.
fn signals(bits: u32, ch: usize, frames: usize) -> Vec<(&'static str, Vec<i32>)> {
    let (hi, lo) = (max(bits), -max(bits) - 1);
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut v: Vec<(&'static str, Vec<i32>)> = Vec::new();
    v.push(("silence", vec![0; frames * ch]));
    v.push((
        "square",
        (0..frames * ch)
            .map(|i| if (i / ch / 37).is_multiple_of(2) { hi } else { lo })
            .collect(),
    ));
    v.push((
        "clipped sine",
        (0..frames * ch)
            .map(|i| ((((i / ch) as f64 * 0.05).sin() * hi as f64 * 3.0) as i64).clamp(lo as i64, hi as i64) as i32)
            .collect(),
    ));
    v.push((
        "white noise",
        (0..frames * ch)
            .map(|_| (rng.next() as i64 % (2 * hi as i64 + 2) + lo as i64) as i32)
            .collect(),
    ));
    v.push((
        "impulse",
        (0..frames * ch).map(|i| if i / ch == frames / 2 { hi } else { 0 }).collect(),
    ));
    v.push(("dc at full scale", vec![lo; frames * ch]));
    v
}

fn tmp() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

#[test]
fn round_trip_corpus() {
    let _serial = serial();
    let dir = tmp();
    let p = dir.path().join("t.flac");
    for rate in RATES {
        for bits in [16u32, 24] {
            for ch in [1usize, 2, 6] {
                for (name, s) in signals(bits, ch, 9_001) {
                    roundtrip(&p, rate, bits, ch as u8, &s).unwrap_or_else(|e| panic!("{rate} Hz {bits}-bit {ch} ch {name}: {e}"));
                }
            }
        }
    }
}

#[test]
fn round_trip_short_and_odd_lengths() {
    let _serial = serial();
    let dir = tmp();
    let p = dir.path().join("t.flac");
    // shorter than one block, one frame, exactly one block, one block plus one frame, an odd count past two blocks
    for frames in [1usize, 2, 15, 17, 100, 4095, 4096, 4097, 8192, 8193, 12_345] {
        for bits in [16u32, 24] {
            for ch in [1usize, 2, 6] {
                let mut rng = Rng(frames as u64 * 7919 + 1);
                let hi = max(bits) as i64;
                let s: Vec<i32> = (0..frames * ch)
                    .map(|_| (rng.next() as i64 % (2 * hi + 2) - hi - 1) as i32)
                    .collect();
                roundtrip(&p, 352_800, bits, ch as u8, &s).unwrap_or_else(|e| panic!("{frames} frames {bits}-bit {ch} ch: {e}"));
            }
        }
    }
}

/// The input the 60-second fuzz job found: 21 frames at 176.4 kHz. The encoded frame's payload
/// contains the bytes of a second frame header. Symphonia keeps the real frame because that
/// header's CRC8 does not match. The fuzz job must be run with `--no-cfg-fuzzing` (see ci.yml):
/// otherwise symphonia skips the CRC8 and reports no packets.
#[test]
fn twenty_one_frames_at_176k_round_trip() {
    let _serial = serial();
    let data = [
        10u8, 0, 0, 248, 3, 217, 95, 95, 95, 95, 0, 0, 216, 3, 204, 255, 255, 248, 255, 0, 64, 250, 0, 0, 0, 248, 3, 217, 95, 95, 95, 95,
        0, 0, 216, 3, 204, 255, 255, 248, 255, 0, 64, 250, 0, 207,
    ];
    let dir = tmp();
    flac_roundtrip_common::from_bytes(&data, dir.path());
}

/// The inputs the fuzz job found: a last block of 4 or 8 frames made flac-codec 1.3.3 write a broken stream.
#[test]
fn a_very_short_last_block_round_trips() {
    let _serial = serial();
    let d = tmp();
    let p = d.path().join("f.flac");
    roundtrip(&p, 44_100, 16, 1, &[-1, -1, -1, 0, 0, 0, 8, 12_288]).unwrap();
    roundtrip(&p, 96_000, 24, 2, &[0, 0, 0, 256, -256, 0, 0, 12_288 * 256]).unwrap();
    let long: Vec<i32> = (0..4096 + 8).map(|i| if i == 4100 { 12_288 } else { (i % 3) - 1 }).collect();
    roundtrip(&p, 88_200, 16, 1, &long).unwrap();
}

/// The fuzz input of issue 110.
fn issue_110_input() -> Vec<u8> {
    let hex = "0a0000f803d95f5f5f5f0000ccd803fffff8ff0040fa000000000003ccff0ff8ff00400c00ff0ff8ff00400c00cf";
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

/// Issue 110: the fuzz job found a 21-frame 176.4 kHz mono stream whose payload holds frame-header look-alikes. The file is
/// valid (libFLAC tests and decodes it to the input, ffmpeg agrees) but Symphonia 0.6.1 reports no packets. The round trip
/// is judged by libFLAC when Symphonia disagrees; this input must pass.
#[test]
fn false_frame_headers_in_the_payload_round_trip() {
    let _serial = serial();
    let dir = tmp();
    flac_roundtrip_common::from_bytes(&issue_110_input(), dir.path());
    // and the file itself is valid for the reference tool
    if have("flac") {
        let p = dir.path().join("f.flac");
        assert!(Command::new("flac").args(["-t", "-s"]).arg(&p).status().unwrap().success());
    }
}

/// Issue 130: libFLAC may overrule Symphonia on the samples, never on the stream parameters. The rate and channel
/// cases compare equal raw samples, so only the stream parameters can make them fail.
#[test]
fn wrong_stream_parameters_are_not_overruled() {
    let _serial = serial();
    if !have("flac") || !have("metaflac") {
        return;
    }
    let dir = tmp();
    let p = dir.path().join("t.flac");
    let s = signals(16, 2, 5_000).remove(2).1;
    encode_pcm(&p, 48_000, 16, 2, &s, &Tags::default()).unwrap();
    check(&p, 48_000, 16, 2, &s).unwrap();
    assert_eq!(reference_decode(&p, 16).as_deref(), Some(&s[..]));
    assert!(check(&p, 44_100, 16, 2, &s).is_err(), "wrong rate accepted");
    assert!(check(&p, 48_000, 24, 2, &s).is_err(), "wrong bit depth accepted");
    assert!(check(&p, 48_000, 16, 1, &s).is_err(), "wrong channel count accepted");

    // The issue 110 stream (176.4 kHz, 16-bit, mono), where Symphonia reports no packets and libFLAC decides.
    flac_roundtrip_common::from_bytes(&issue_110_input(), dir.path());
    let p = dir.path().join("f.flac");
    let s = reference_decode(&p, 16).unwrap();
    check(&p, 176_400, 16, 1, &s).unwrap();
    assert!(check(&p, 88_200, 16, 1, &s).is_err(), "wrong rate accepted");
    assert!(check(&p, 176_400, 16, 3, &s).is_err(), "wrong channel count accepted");
}

#[test]
fn fuzz_property_smoke() {
    let _serial = serial();
    // the property the cargo-fuzz target checks, on seeded random inputs
    let dir = tmp();
    let mut rng = Rng(42);
    for _ in 0..300 {
        let n = (rng.next() % 40_000) as usize;
        let data: Vec<u8> = (0..n).map(|_| rng.next() as u8).collect();
        flac_roundtrip_common::from_bytes(&data, dir.path());
    }
}

fn have(tool: &str) -> bool {
    let ok = Command::new(tool)
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !ok {
        assert!(
            std::env::var("DSDTB_REQUIRE_FLAC").map(|v| v != "1").unwrap_or(true),
            "{tool} is required (DSDTB_REQUIRE_FLAC=1) but not installed"
        );
        eprintln!("skipping: {tool} not installed");
    }
    ok
}

fn meta(path: &Path, flag: &str) -> String {
    let o = Command::new("metaflac")
        .env("LC_ALL", "C.UTF-8")
        .arg(flag)
        .arg(path)
        .output()
        .unwrap();
    assert!(o.status.success(), "metaflac {flag}");
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// MD5 of the PCM the way STREAMINFO defines it: signed little-endian, whole bytes per sample, interleaved.
fn pcm_md5(samples: &[i32], bits: u32) -> String {
    let w = bits.div_ceil(8) as usize;
    let mut bytes = Vec::with_capacity(samples.len() * w);
    for s in samples {
        bytes.extend_from_slice(&s.to_le_bytes()[..w]);
    }
    format!("{:x}", md5::compute(bytes))
}

fn is_subset(rate: u32, block: u32) -> bool {
    // FLAC subset: block size at most 16384 above 48 kHz, 4608 at or below; rate fits the frame header coding
    block <= if rate <= 48_000 { 4608 } else { 16_384 }
}

#[test]
fn conformance_with_reference_tools_and_symphonia() {
    let _serial = serial();
    if !have("flac") || !have("metaflac") {
        return;
    }
    let dir = tmp();
    let cover = b"\xFF\xD8\xFF\xE0cover\xFF\xD9".to_vec();
    let tags = Tags {
        title: Some("Title \u{e9}".into()),
        artist: Some("Artist".into()),
        album: Some("Album".into()),
        cover: Some(("image/jpeg".into(), cover)),
    };
    for rate in RATES {
        for bits in [16u32, 24] {
            for (ch, frames) in [(1usize, 20_000usize), (2, 20_000), (6, 9_000), (2, 100)] {
                let s = signals(bits, ch, frames).remove(3).1; // white noise: the hardest for the coder
                let p = dir.path().join(format!("c-{rate}-{bits}-{ch}-{frames}.flac"));
                encode_pcm(&p, rate, bits, ch as u8, &s, &tags).unwrap();
                let what = format!("{rate} Hz {bits}-bit {ch} ch {frames} frames");
                // the reference decoder
                let t = Command::new("flac").args(["-t", "-s"]).arg(&p).output().unwrap();
                assert!(
                    t.status.success(),
                    "flac -t failed for {what}: {}",
                    String::from_utf8_lossy(&t.stderr)
                );
                // symphonia
                let (sb, _, _, sd) = decode(&p).unwrap();
                assert_eq!(sb, bits, "{what}");
                assert!(sd == s, "symphonia samples differ for {what}");
                // STREAMINFO
                assert_eq!(meta(&p, "--show-md5sum"), pcm_md5(&s, bits), "MD5 for {what}");
                assert_eq!(meta(&p, "--show-total-samples"), frames.to_string(), "{what}");
                assert_eq!(meta(&p, "--show-sample-rate"), rate.to_string());
                assert_eq!(meta(&p, "--show-bps"), bits.to_string());
                assert_eq!(meta(&p, "--show-channels"), ch.to_string());
                let (minb, maxb): (u32, u32) = (
                    meta(&p, "--show-min-blocksize").parse().unwrap(),
                    meta(&p, "--show-max-blocksize").parse().unwrap(),
                );
                assert_eq!(maxb as usize, 4096.min(frames).max(minb as usize), "{what}");
                assert!(is_subset(rate, maxb), "{what}: block size {maxb} is outside the FLAC subset");
                // Vorbis comments and PICTURE
                let list = meta(&p, "--list");
                for want in [
                    "TITLE=Title \u{e9}",
                    "ARTIST=Artist",
                    "ALBUM=Album",
                    "type: 6 (PICTURE)",
                    "type: 3 (Cover (front))",
                    "MIME type: image/jpeg",
                ] {
                    assert!(list.contains(want), "{what}: metaflac --list lacks {want:?}");
                }
            }
        }
    }
}

// ---- compression and speed against the reference encoder ---------------------------------------

const BASELINE: &str = include_str!("flac_baseline.txt");

fn baseline(key: &str) -> Option<f64> {
    BASELINE
        .lines()
        .find_map(|l| l.strip_prefix(key)?.trim().strip_prefix('=')?.trim().parse().ok())
}

/// A few seconds of the test DSD files as 24-bit PCM (a real recording of tones, with the converter's noise floor),
/// repeated to about 30 s so the timing is steady.
fn music(rate: u32, file: &str) -> (Vec<i32>, PathBuf, tempfile::TempDir) {
    use dsd_toolbox_core::{ConvertSpec, Core, JobSpec, JobState, PcmFormat};
    let dir = tmp();
    let (core, _rx) = Core::new();
    let id = core.submit(JobSpec::Convert(ConvertSpec {
        existing: Default::default(),
        input: PathBuf::from("../../testdata").join(file),
        out_dir: dir.path().into(),
        rate_hz: rate,
        format: PcmFormat::Wav,
        bits: 24,
    }));
    let j = core.wait(id, std::time::Duration::from_secs(120)).unwrap();
    assert_eq!(j.state, JobState::Done, "{}", j.message);
    let wav = std::fs::read(&core.results()[0].output).unwrap();
    let mut i = 12;
    while &wav[i..i + 4] != b"data" {
        i += 8 + u32::from_le_bytes(wav[i + 4..i + 8].try_into().unwrap()) as usize;
    }
    let n = u32::from_le_bytes(wav[i + 4..i + 8].try_into().unwrap()) as usize;
    let one: Vec<i32> = wav[i + 8..i + 8 + n]
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8)
        .collect();
    let reps = (30 * rate as usize * 2).div_ceil(one.len());
    let mut all = Vec::with_capacity(one.len() * reps);
    for _ in 0..reps {
        all.extend_from_slice(&one);
    }
    let raw = dir.path().join("music.wav");
    std::fs::write(&raw, wav_bytes(&all, rate)).unwrap();
    (all, raw, dir)
}

fn wav_bytes(s: &[i32], rate: u32) -> Vec<u8> {
    let data = s.len() * 3;
    let mut b = Vec::with_capacity(44 + data);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 6).to_le_bytes());
    b.extend_from_slice(&6u16.to_le_bytes());
    b.extend_from_slice(&24u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data as u32).to_le_bytes());
    for x in s {
        b.extend_from_slice(&x.to_le_bytes()[..3]);
    }
    b
}

fn best_of<F: FnMut()>(n: usize, mut f: F) -> f64 {
    (0..n)
        .map(|_| {
            let t = std::time::Instant::now();
            f();
            t.elapsed().as_secs_f64()
        })
        .fold(f64::MAX, f64::min)
}

/// One pass over both test files. `rounds` is how many times each encode is timed (the best one counts);
/// `check_speed` adds the time limit to the size limit. Sizes do not depend on the host or the build profile,
/// so the size check runs on every pull request in the dev profile; the time ratio to `flac -5` is only
/// meaningful in a release build on a quiet host, so it runs in the perf lane.
fn against_the_reference_encoder(rounds: usize, check_speed: bool) {
    if !have("flac") {
        return;
    }
    let mut report = String::new();
    let mut failures = Vec::new();
    for (name, file) in [("a", "test-stereo-dsd64-440hz.dsf"), ("b", "test-stereo-dsd64-1khz.dsf")] {
        let (samples, wav, dir) = music(176_400, file);
        let ours = dir.path().join("ours.flac");
        let t_ours = best_of(rounds, || encode_pcm(&ours, 176_400, 24, 2, &samples, &Tags::default()).unwrap());
        let size = std::fs::metadata(&ours).unwrap().len() as f64;
        let mut refs = Vec::new();
        for level in ["-5", "-8"] {
            let out = dir.path().join(format!("ref{level}.flac"));
            let t = best_of(rounds, || {
                assert!(Command::new("flac")
                    .args([level, "-s", "-f", "--no-padding", "--no-seektable", "-o"])
                    .arg(&out)
                    .arg(&wav)
                    .status()
                    .unwrap()
                    .success());
            });
            refs.push((level, std::fs::metadata(&out).unwrap().len() as f64, t));
        }
        let (r5, r8) = (&refs[0], &refs[1]);
        report.push_str(&format!(
            "{name}_size = {size}\n{name}_flac5_size = {}\n{name}_flac8_size = {}\n",
            r5.1, r8.1
        ));
        let ratio = t_ours / r5.2;
        report.push_str(&format!("{name}_time_vs_flac5 = {ratio:.3}\n"));
        eprintln!(
            "{name}: ours {size} B in {t_ours:.3} s; flac -5 {} B in {:.3} s; flac -8 {} B in {:.3} s",
            r5.1, r5.2, r8.1, r8.2
        );
        if std::env::var("DSDTB_UPDATE_BASELINE").is_err() {
            if let Some(b) = baseline(&format!("{name}_size")) {
                if size > b * 1.01 {
                    failures.push(format!("{name}: size {size} is more than 1% above the baseline {b}"));
                }
            }
            if check_speed {
                if let Some(b) = baseline(&format!("{name}_time_vs_flac5")) {
                    if ratio > b * 1.25 {
                        failures.push(format!(
                            "{name}: encode time {ratio:.3} x flac -5 is more than 25% above the baseline {b}"
                        ));
                    }
                }
            }
        }
    }
    if std::env::var("DSDTB_UPDATE_BASELINE").is_ok() && check_speed {
        std::fs::write("tests/flac_baseline.txt", report).unwrap();
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Every pull request: our file sizes against the baseline (1% limit); one encode of each file is enough.
#[test]
fn size_against_the_reference_encoder() {
    let _serial = serial();
    against_the_reference_encoder(1, false);
}

/// Perf lane only (release build, quiet host): sizes and the encode time against `flac -5`, the same 25% limit as
/// before. Run with `cargo test --release -p dsd-toolbox-core --test flac_gate -- --ignored speed_against`.
#[test]
#[ignore = "perf lane: needs a release build on a quiet host"]
fn speed_against_the_reference_encoder() {
    let _serial = serial();
    against_the_reference_encoder(3, true);
}
