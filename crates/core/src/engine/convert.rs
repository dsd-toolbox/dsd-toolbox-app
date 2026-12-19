//! DSD to PCM with the `dsd2pcm` crate: DSF or DFF (DSD64) in, 24-bit WAV out.
//! The crate writes WAV only; FLAC output is not offered.

use super::{ensure_dir, stem, Ctx, EngineError, EngineOutput};
use crate::model::ConvertSpec;
use dsd2pcm::{convert_file_with, PcmOptions, PcmRate};
use std::ops::ControlFlow;
use std::path::PathBuf;

pub const RATES: [u32; 3] = [88_200, 176_400, 352_800];

pub fn output_path(spec: &ConvertSpec) -> PathBuf {
    spec.out_dir.join(format!("{}-{}.wav", stem(&spec.input), spec.rate_hz))
}

pub fn run(spec: &ConvertSpec, ctx: &Ctx) -> Result<EngineOutput, EngineError> {
    let rate = PcmRate::from_hz(spec.rate_hz)
        .ok_or_else(|| EngineError::failed(format!("unsupported PCM rate {} Hz (use 88200, 176400 or 352800)", spec.rate_hz)))?;
    ensure_dir(&spec.out_dir)?;
    let out = output_path(spec);
    let opts = PcmOptions::new(rate);
    let name = spec.input.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    ctx.message(0.0, &format!("Converting {name}"));
    let mut hook = |p: dsd2pcm::Progress| {
        let pct = if p.total == 0 {
            0.0
        } else {
            p.done as f64 / p.total as f64 * 100.0
        };
        if ctx.progress(pct, &format!("Converting {name}")) {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(())
        }
    };
    match convert_file_with(&spec.input, &out, &opts, &mut hook) {
        Ok(r) => {
            ctx.progress(100.0, "Done");
            let clipped: u64 = r.clipped.iter().sum();
            Ok(EngineOutput {
                outputs: vec![out],
                detail: format!(
                    "{} Hz DSD to {} Hz 24-bit PCM, {:.1} s, {} samples per channel, {} clipped",
                    r.in_rate, r.out_rate, r.seconds, r.out_samples, clipped
                ),
            })
        }
        Err(dsd2pcm::Error::Cancelled) => Err(EngineError::Cancelled),
        Err(e) => Err(EngineError::failed(e)),
    }
}
