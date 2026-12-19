//! Upsampling to DSD64 to DSD1024 with the `dsd-upsample` crate. DSD64 output needs PCM
//! input; DSD input goes to DSD128 and up.

use super::{ensure_dir, stem, Ctx, EngineError, EngineOutput};
use crate::model::UpsampleSpec;
use dsd2pcm::wav::{WavFormat, WavWriter};
use dsd_upsample::{convert_file_with, Options, Output};
use std::path::PathBuf;

pub const MULTS: [u32; 5] = [64, 128, 256, 512, 1024];

pub fn output_path(spec: &UpsampleSpec) -> PathBuf {
    spec.out_dir
        .join(format!("{}-DSD{}.{}", stem(&spec.input), spec.mult, spec.container.ext()))
}

/// Files dsd-upsample reads itself.
const NATIVE: [&str; 5] = ["dsf", "dff", "dsd", "wav", "flac"];
/// Files decoded here with symphonia first (DEDUP: dsd_measure::aiff reads AIFF too; a shared audio-reader crate
/// should own all PCM input).
pub const DECODED: [&str; 8] = ["aif", "aiff", "m4a", "mp4", "mp3", "aac", "ogg", "oga"];

fn decode_to_wav(input: &std::path::Path, tmp: &std::path::Path, ctx: &Ctx) -> Result<(), EngineError> {
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::errors::Error as SErr;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    let file = std::fs::File::open(input).map_err(EngineError::failed)?;
    let mut hint = Hint::new();
    if let Some(e) = input.extension().and_then(|e| e.to_str()) {
        hint.with_extension(e);
    }
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut fmt = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| EngineError::failed(format!("cannot read this audio file: {e}")))?;
    let track = fmt
        .default_track(TrackType::Audio)
        .ok_or_else(|| EngineError::failed("no audio track in this file"))?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| EngineError::failed("no audio track in this file"))?
        .clone();
    let (id, total) = (track.id, track.num_frames.unwrap_or(0));
    let mut dec = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|e| EngineError::failed(format!("this audio format cannot be decoded: {e}")))?;
    let mut writer: Option<WavWriter<std::io::BufWriter<std::fs::File>>> = None;
    let (mut frames, mut buf, mut bytes) = (0u64, Vec::<f32>::new(), Vec::<u8>::new());
    loop {
        if ctx.is_cancelled() {
            return Err(EngineError::Cancelled);
        }
        let p = match fmt.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SErr::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(EngineError::failed(e)),
        };
        if p.track_id != id {
            continue;
        }
        let b = match dec.decode(&p) {
            Ok(b) => b,
            Err(SErr::DecodeError(_)) => continue,
            Err(e) => return Err(EngineError::failed(e)),
        };
        let (ch, rate) = (b.spec().channels().count(), b.spec().rate());
        if writer.is_none() {
            let f = std::fs::File::create(tmp).map_err(EngineError::failed)?;
            writer = Some(WavWriter::new(std::io::BufWriter::new(f), WavFormat::I32, ch as u16, rate).map_err(EngineError::failed)?);
        }
        buf.resize(b.samples_interleaved(), 0.0);
        b.copy_to_slice_interleaved(&mut buf);
        bytes.clear();
        for x in &buf {
            bytes.extend_from_slice(&((f64::from(*x) * 2147483648.0).round().clamp(-2147483648.0, 2147483647.0) as i32).to_le_bytes());
        }
        writer.as_mut().unwrap().write_raw(&bytes).map_err(EngineError::failed)?;
        frames += (buf.len() / ch) as u64;
        if total > 0 {
            ctx.progress((frames as f64 / total as f64 * 30.0).min(30.0), "Decoding");
        }
    }
    writer
        .ok_or_else(|| EngineError::failed("the file has no audio"))?
        .finish()
        .map_err(EngineError::failed)?;
    Ok(())
}

pub fn run(spec: &UpsampleSpec, ctx: &Ctx) -> Result<EngineOutput, EngineError> {
    let ext = spec
        .input
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if DECODED.contains(&ext.as_str()) && !NATIVE.contains(&ext.as_str()) {
        ensure_dir(&spec.out_dir)?;
        let tmp = spec.out_dir.join(format!(".{}.dsdtb-tmp.wav", stem(&spec.input)));
        let r = decode_to_wav(&spec.input, &tmp, ctx);
        let r = r.and_then(|_| {
            let inner = UpsampleSpec {
                input: tmp.clone(),
                ..spec.clone()
            };
            let mut o = run_native(&inner, ctx, 30.0)?;
            // the output is named after the original file
            let want = output_path(spec);
            if o.outputs[0] != want {
                std::fs::rename(&o.outputs[0], &want).map_err(EngineError::failed)?;
                o.outputs[0] = want;
            }
            Ok(o)
        });
        let _ = std::fs::remove_file(&tmp);
        return r;
    }
    run_native(spec, ctx, 0.0)
}

fn run_native(spec: &UpsampleSpec, ctx: &Ctx, base: f64) -> Result<EngineOutput, EngineError> {
    if !MULTS.contains(&spec.mult) {
        return Err(EngineError::failed(format!("unsupported DSD rate DSD{}", spec.mult)));
    }
    ensure_dir(&spec.out_dir)?;
    let out = output_path(spec);
    let opts = Options::new(Output::Dsd { mult: spec.mult });
    opts.validate().map_err(EngineError::failed)?;
    let name = spec.input.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    ctx.message(0.0, &format!("Upsampling {name} to DSD{}", spec.mult));
    let mut hook = |done: u64, total: u64| {
        let pct = if total == 0 { 0.0 } else { done as f64 / total as f64 * 100.0 };
        ctx.progress(
            base + pct * (100.0 - base) / 100.0,
            &format!("Upsampling {name} to DSD{}", spec.mult),
        )
    };
    match convert_file_with(&spec.input, &out, &opts, Some(&mut hook)) {
        Ok(r) => {
            ctx.progress(100.0, "Done");
            Ok(EngineOutput {
                outputs: vec![out],
                detail: format!(
                    "{} Hz to {} Hz, {:.1} s, {} samples per channel",
                    r.in_rate, r.out_rate, r.seconds, r.out_samples
                ),
                ..Default::default()
            })
        }
        Err(dsd_upsample::Error::Cancelled) => Err(EngineError::Cancelled),
        Err(e) => Err(EngineError::failed(e)),
    }
}
