//! Shared by tests/flac_gate.rs and the cargo-fuzz target (fuzz/fuzz_targets/flac_roundtrip.rs):
//! encode with the app's FLAC wrapper, decode with an independent decoder (symphonia), and require the
//! samples to match bit for bit.

use dsd_toolbox_core::engine::flac::encode_pcm;
use dsd_toolbox_core::Tags;
use std::path::Path;

pub const RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 352_800];

/// Decodes with symphonia (an independent, complete FLAC decoder: claxon cannot read the escape-coded
/// Rice partitions that an impulse produces). Returns bits per sample and the interleaved samples.
pub fn decode(path: &Path) -> Result<(u32, u32, usize, Vec<i32>), String> {
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    let e = |x: &dyn std::fmt::Display| format!("decode: {x}");
    let mss = MediaSourceStream::new(Box::new(std::fs::File::open(path).map_err(|x| e(&x))?), Default::default());
    let mut fmt = symphonia::default::get_probe()
        .probe(&Hint::new(), mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|x| e(&x))?;
    let t = fmt.default_track(TrackType::Audio).ok_or("no track")?;
    let p = t.codec_params.as_ref().and_then(|p| p.audio()).ok_or("no audio")?.clone();
    let (id, bits) = (t.id, p.bits_per_sample.ok_or("no bits")?);
    let mut dec = symphonia::default::get_codecs()
        .make_audio_decoder(&p, &AudioDecoderOptions::default())
        .map_err(|x| e(&x))?;
    let (mut out, mut rate, mut ch) = (Vec::new(), 0, 0);
    while let Some(pk) = fmt.next_packet().map_err(|x| e(&x))? {
        if pk.track_id != id {
            continue;
        }
        let b = dec.decode(&pk).map_err(|x| e(&x))?;
        rate = b.spec().rate();
        ch = b.spec().channels().count();
        let mut v = vec![0f64; b.samples_interleaved()];
        b.copy_to_slice_interleaved(&mut v);
        let sc = (1u64 << (bits - 1)) as f64;
        out.extend(v.iter().map(|x| (x * sc).round() as i32));
    }
    Ok((bits, rate, ch, out))
}

/// Decodes with the reference decoder (`flac -d`, libFLAC) to raw interleaved samples. None when the tool is missing
/// or refuses the file.
pub fn reference_decode(path: &Path, bits: u32) -> Option<Vec<i32>> {
    let raw = path.with_extension("ref.raw");
    let ok = std::process::Command::new("flac")
        .args(["-d", "-s", "-f", "--force-raw-format", "--endian=little", "--sign=signed", "-o"])
        .arg(&raw)
        .arg(path)
        .status()
        .ok()?
        .success();
    let bytes = ok.then(|| std::fs::read(&raw).ok()).flatten()?;
    let _ = std::fs::remove_file(&raw);
    let per = if bits == 16 { 2 } else { 3 };
    Some(
        bytes
            .chunks_exact(per)
            .map(|c| {
                if per == 2 {
                    i32::from(i16::from_le_bytes([c[0], c[1]]))
                } else {
                    i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8
                }
            })
            .collect(),
    )
}

/// Sample rate, bits per sample and channels from STREAMINFO, read by `metaflac`. None when the tool is missing or refuses
/// the file. `flac -d` itself refuses a stream whose frame headers disagree with STREAMINFO.
fn reference_params(path: &Path) -> Option<(u32, u32, usize)> {
    let o = std::process::Command::new("metaflac")
        .args(["--show-sample-rate", "--show-bps", "--show-channels"])
        .arg(path)
        .output()
        .ok()?;
    if !o.status.success() {
        return None;
    }
    let text = String::from_utf8(o.stdout).ok()?;
    let mut lines = text.lines().map(str::trim);
    Some((
        lines.next()?.parse().ok()?,
        lines.next()?.parse().ok()?,
        lines.next()?.parse().ok()?,
    ))
}

pub static OVERRULED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Symphonia first (fast, in process). When it disagrees, libFLAC decides: Symphonia 0.6.1 resyncs on frame-header look-alikes
/// inside a frame's payload and then reports no packets for a stream that `flac -t`, `flac -d` and ffmpeg all read correctly
/// (issue 110). A file that the reference tools read as exactly our input, with our rate, bit depth and channel count, is right;
/// anything else is still a failure (issue 130: raw samples alone do not show a wrong rate or channel count).
pub fn roundtrip(path: &Path, rate: u32, bits: u32, ch: u8, samples: &[i32]) -> Result<(), String> {
    encode_pcm(path, rate, bits, ch, samples, &Tags::default()).map_err(|e| format!("encode: {e:?}"))?;
    check(path, rate, bits, ch, samples)
}

/// The judging half of `roundtrip`: does the file at `path` hold these samples with these parameters?
pub fn check(path: &Path, rate: u32, bits: u32, ch: u8, samples: &[i32]) -> Result<(), String> {
    let Err(e) = check_with_symphonia(path, rate, bits, ch, samples) else {
        return Ok(());
    };
    match reference_params(path) {
        Some(got) if got == (rate, bits, usize::from(ch)) => {}
        Some(got) => return Err(format!("{e}; metaflac reads {got:?}")),
        None => return Err(e),
    }
    match reference_decode(path, bits) {
        Some(got) if got == samples => {
            // Counted and printed so that a rise is noticed: each line is a stream Symphonia misread and libFLAC read right.
            let n = OVERRULED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            eprintln!("libFLAC overruled Symphonia ({e}); {n} so far in this process");
            Ok(())
        }
        Some(_) => Err(format!("{e}; libFLAC decodes other samples too")),
        None => Err(e),
    }
}

fn check_with_symphonia(path: &Path, rate: u32, bits: u32, ch: u8, samples: &[i32]) -> Result<(), String> {
    let (b, r, c, got) = decode(path)?;
    if (r, b, c) != (rate, bits, usize::from(ch)) {
        return Err(format!("stream parameters {:?}", (r, b, c)));
    }
    if got != samples {
        let i = got.iter().zip(samples).position(|(a, b)| a != b);
        return Err(format!("samples differ (len {} vs {}, first at {:?})", got.len(), samples.len(), i));
    }
    Ok(())
}

/// The fuzz and smoke-test entry: parameters and samples from raw bytes.
pub fn from_bytes(data: &[u8], dir: &Path) {
    if data.len() < 4 {
        return;
    }
    let rate = RATES[usize::from(data[0]) % RATES.len()];
    let bits = [16u32, 24][usize::from(data[1]) % 2];
    let ch = [1u8, 2, 6][usize::from(data[2]) % 3];
    let body = &data[3..];
    let per = if bits == 16 { 2 } else { 3 };
    let n = body.len() / per / usize::from(ch) * usize::from(ch);
    if n == 0 {
        return;
    }
    let samples: Vec<i32> = body
        .chunks_exact(per)
        .take(n)
        .map(|c| {
            if per == 2 {
                i32::from(i16::from_le_bytes([c[0], c[1]]))
            } else {
                i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8
            }
        })
        .collect();
    let path = dir.join("f.flac");
    let _ = std::fs::remove_file(&path);
    if let Err(e) = roundtrip(&path, rate, bits, ch, &samples) {
        panic!(
            "FLAC round trip failed at {rate} Hz {bits}-bit {ch} ch, {} frames: {e}",
            samples.len() / usize::from(ch)
        );
    }
}
