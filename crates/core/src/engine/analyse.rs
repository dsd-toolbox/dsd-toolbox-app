//! Analyse a DSD file with the `dsd-measure` crate: levels, dynamic range, bands and spectrum.
//! The result object is the one the library returns; it is written next to the other outputs
//! as `<name>.analysis.json` and also handed to the shell in `JobResult::data`.

use super::{ensure_dir, Ctx, EngineError, EngineOutput};
use crate::model::AnalyseSpec;
use dsd_measure::control::Control;

struct Bridge<'a>(&'a Ctx);

impl Control for Bridge<'_> {
    fn progress(&self, fraction: f64, text: &str) {
        self.0.progress(fraction * 100.0, text);
    }
    fn cancelled(&self) -> bool {
        self.0.is_cancelled()
    }
}

pub fn run(spec: &AnalyseSpec, ctx: &Ctx) -> Result<EngineOutput, EngineError> {
    ensure_dir(&spec.out_dir)?;
    let name = spec.input.file_name().map(|s| s.to_string_lossy().into_owned());
    ctx.message(0.0, "Reading");
    let v = dsd_measure::fileanalysis::analyse_file(&spec.input, &Bridge(ctx), spec.spectrum, name.as_deref()).map_err(|e| match e {
        dsd_measure::Error::Cancelled => EngineError::Cancelled,
        e => EngineError::failed(e),
    })?;
    let out = spec
        .out_dir
        .join(format!("{}.analysis.json", name.unwrap_or_else(|| "file".into())));
    let text = serde_json::to_string_pretty(&v).map_err(EngineError::failed)?;
    std::fs::write(&out, text).map_err(EngineError::failed)?;
    ctx.progress(100.0, "Done");
    let peak = v["level_overall"]["peak_dbfs"].as_f64();
    let detail = match peak {
        Some(p) => format!("peak {p:.2} dBFS"),
        None => "analysed".into(),
    };
    Ok(EngineOutput {
        outputs: vec![out],
        detail,
        data: Some(v),
    })
}
