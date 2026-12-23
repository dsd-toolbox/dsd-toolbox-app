//! Encode a PCM source straight to a DSF or DFF file, a piece at a time.

use crate::control::Control;
use crate::dsd::{DsdWriter, Kind};
use crate::error::{Error, Result};
use crate::modulator::{encode_stream, BitSink, ChunkSource, EncodeInfo};
use std::path::{Path, PathBuf};

struct FileSink<'a> {
    path: PathBuf,
    kind: Kind,
    rate: u32,
    total: usize,
    w: Option<DsdWriter>,
    ctl: &'a dyn Control,
    done: usize,
}

impl BitSink for FileSink<'_> {
    fn push(&mut self, bits: &[i8]) -> Result<()> {
        if self.ctl.cancelled() {
            return Err(Error::Cancelled);
        }
        // pieces are whole multiples of 8 except the last, as DsdWriter needs
        self.w.as_mut().unwrap().write(&[bits])?;
        self.done += bits.len();
        self.ctl.progress(self.done as f64 / self.total as f64, "Modulating");
        Ok(())
    }
    fn reset(&mut self) -> Result<()> {
        self.done = 0;
        self.w = Some(DsdWriter::create(&self.path, self.kind, 1, self.rate, self.total)?);
        Ok(())
    }
}

/// Mono PCM (`n` samples at `fs` from `source`) to a DSD file at `dsd_rate`.
pub fn encode_to_file(
    source: ChunkSource,
    n: usize,
    fs: u32,
    dsd_rate: u32,
    kind: Kind,
    path: &Path,
    ctl: &dyn Control,
) -> Result<EncodeInfo> {
    encode_to_file_with(source, n, fs, dsd_rate, None, 1.0, kind, path, ctl)
}

/// [`encode_to_file`] with a fixed design (`Some((order, hinf))`) and an input headroom factor.
#[allow(clippy::too_many_arguments)]
pub fn encode_to_file_with(
    source: ChunkSource,
    n: usize,
    fs: u32,
    dsd_rate: u32,
    design: Option<(usize, f64)>,
    headroom: f64,
    kind: Kind,
    path: &Path,
    ctl: &dyn Control,
) -> Result<EncodeInfo> {
    let total = n * (dsd_rate / fs) as usize;
    let mut sink = FileSink {
        path: path.to_path_buf(),
        kind,
        rate: dsd_rate,
        total,
        w: None,
        ctl,
        done: 0,
    };
    let info = encode_stream(source, n, fs, dsd_rate, design, headroom, &mut sink)?;
    sink.w.take().unwrap().finish()?;
    Ok(info)
}
