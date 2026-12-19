//! Upsampling to DSD64 to DSD1024 with the `dsd-upsample` crate. DSD64 output needs PCM
//! input; DSD input goes to DSD128 and up.

use super::{ensure_dir, stem, Ctx, EngineError, EngineOutput};
use crate::model::UpsampleSpec;
use dsd_upsample::{convert_file_with, Options, Output};
use std::path::PathBuf;

pub const MULTS: [u32; 5] = [64, 128, 256, 512, 1024];

pub fn output_path(spec: &UpsampleSpec) -> PathBuf {
    spec.out_dir
        .join(format!("{}-DSD{}.{}", stem(&spec.input), spec.mult, spec.container.ext()))
}

pub fn run(spec: &UpsampleSpec, ctx: &Ctx) -> Result<EngineOutput, EngineError> {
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
        ctx.progress(pct, &format!("Upsampling {name} to DSD{}", spec.mult))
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
            })
        }
        Err(dsd_upsample::Error::Cancelled) => Err(EngineError::Cancelled),
        Err(e) => Err(EngineError::failed(e)),
    }
}
