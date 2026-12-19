//! DSD to PCM with the `dsd2pcm` crate (DSF or DFF, DSD64, to 24-bit PCM), then, when the
//! output is not 24-bit WAV, a second pass that requantizes (16-bit: TPDF dither) and writes
//! FLAC (`flacenc`), AIFF or 16-bit WAV. The intermediate 24-bit WAV is a temporary file next to
//! the output, removed on every path.

use super::{ensure_dir, stem, Ctx, EngineError, EngineOutput};
use crate::model::{ConvertSpec, PcmFormat};
use dsd2pcm::io::PcmRead;
use dsd2pcm::wav::{WavFormat, WavReader, WavWriter};
use dsd2pcm::{convert_file_with, PcmOptions, PcmRate};
use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

pub const RATES: [u32; 3] = [88_200, 176_400, 352_800];
const BLOCK: usize = 4096;

pub fn output_path(spec: &ConvertSpec) -> PathBuf {
    let bits = if spec.bits == 16 { "-16bit" } else { "" };
    spec.out_dir
        .join(format!("{}-{}{}.{}", stem(&spec.input), spec.rate_hz, bits, spec.format.ext()))
}

struct TempFile(PathBuf);
impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub fn run(spec: &ConvertSpec, ctx: &Ctx) -> Result<EngineOutput, EngineError> {
    let rate = PcmRate::from_hz(spec.rate_hz)
        .ok_or_else(|| EngineError::failed(format!("unsupported PCM rate {} Hz (use 88200, 176400 or 352800)", spec.rate_hz)))?;
    if spec.bits != 16 && spec.bits != 24 {
        return Err(EngineError::failed(format!("unsupported bit depth {} (use 16 or 24)", spec.bits)));
    }
    if spec.format == PcmFormat::Flac && spec.rate_hz > 96_000 {
        return Err(EngineError::failed(
            "FLAC output is limited to 88.2 kHz (the encoder stops at 96 kHz); use WAV or AIFF for higher rates",
        ));
    }
    ensure_dir(&spec.out_dir)?;
    let out = output_path(spec);
    let direct = spec.format == PcmFormat::Wav && spec.bits == 24;
    let wav24 = if direct {
        out.clone()
    } else {
        spec.out_dir.join(format!(".{}.dsdtb-tmp.wav", stem(&spec.input)))
    };
    let _tmp = (!direct).then(|| TempFile(wav24.clone()));
    // The 24-bit pass owns 0..80 % when a second pass follows.
    let span = if direct { 100.0 } else { 80.0 };
    let opts = PcmOptions::new(rate);
    let name = spec.input.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    ctx.message(0.0, &format!("Converting {name}"));
    let mut hook = |p: dsd2pcm::Progress| {
        let pct = if p.total == 0 { 0.0 } else { p.done as f64 / p.total as f64 * span };
        if ctx.progress(pct, &format!("Converting {name}")) {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(())
        }
    };
    let r = match convert_file_with(&spec.input, &wav24, &opts, &mut hook) {
        Ok(r) => r,
        Err(dsd2pcm::Error::Cancelled) => return Err(EngineError::Cancelled),
        Err(e) => return Err(EngineError::failed(e)),
    };
    let clipped: u64 = r.clipped.iter().sum();
    let mut detail = format!(
        "{} Hz DSD to {} Hz {}-bit {}, {:.1} s, {} samples per channel, {} clipped",
        r.in_rate,
        r.out_rate,
        spec.bits,
        spec.format.label(),
        r.seconds,
        r.out_samples,
        clipped
    );
    if !direct {
        encode(
            &wav24,
            &out,
            spec.format,
            spec.bits,
            ctx,
            &format!("Writing {}", spec.format.label()),
        )?;
        if spec.bits == 16 {
            detail.push_str(", TPDF dither");
        }
    }
    ctx.progress(100.0, "Done");
    Ok(EngineOutput {
        outputs: vec![out],
        detail,
    })
}

/// Deterministic TPDF dither and requantizer.
pub struct Quantizer {
    bits: u32,
    state: u64,
}

impl Quantizer {
    pub fn new(bits: u32) -> Self {
        Quantizer {
            bits,
            state: 0x9E37_79B9_7F4A_7C15,
        }
    }
    fn uniform(&mut self) -> f64 {
        // xorshift64*
        self.state ^= self.state >> 12;
        self.state ^= self.state << 25;
        self.state ^= self.state >> 27;
        (self.state.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn sample(&mut self, x: f64) -> i32 {
        if self.bits == 24 {
            (x * 8_388_608.0).round().clamp(-8_388_608.0, 8_388_607.0) as i32
        } else {
            let dither = self.uniform() - self.uniform(); // triangular, +-1 LSB
            (x * 32_768.0 + dither).round().clamp(-32_768.0, 32_767.0) as i32
        }
    }
}

/// Reads a 24-bit WAV and writes it quantized to `bits`, in `format`.
pub fn encode(wav: &Path, out: &Path, format: PcmFormat, bits: u32, ctx: &Ctx, label: &str) -> Result<(), EngineError> {
    let f = File::open(wav).map_err(EngineError::failed)?;
    let mut rd = WavReader::new(BufReader::with_capacity(1 << 20, f)).map_err(EngineError::failed)?;
    let info = rd.info();
    let part = out.with_extension(format!("{}.part", format.ext()));
    let res = (|| -> Result<(), EngineError> {
        match format {
            PcmFormat::Flac => write_flac(&mut rd, &part, bits, ctx, label),
            PcmFormat::Aiff => write_aiff(&mut rd, &part, bits, ctx, label),
            PcmFormat::Wav => write_wav(&mut rd, &part, bits, ctx, label),
        }?;
        std::fs::rename(&part, out).map_err(EngineError::failed)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    let _ = info;
    res
}

/// Reads up to `n` frames (fewer only at the end of the file), quantizes them and appends
/// them interleaved to `out`. Returns the frames read.
fn next_block(
    rd: &mut WavReader<BufReader<File>>,
    q: &mut Quantizer,
    n: usize,
    bufs: &mut [Vec<f64>],
    out: &mut Vec<i32>,
) -> Result<usize, EngineError> {
    for b in bufs.iter_mut() {
        b.clear();
    }
    let mut got = 0;
    while got < n {
        let k = rd.read_frames(n - got, bufs).map_err(EngineError::failed)?;
        if k == 0 {
            break;
        }
        got += k;
    }
    out.clear();
    for i in 0..got {
        for b in bufs.iter() {
            out.push(q.sample(b[i]));
        }
    }
    Ok(got)
}

fn write_flac(rd: &mut WavReader<BufReader<File>>, part: &Path, bits: u32, ctx: &Ctx, label: &str) -> Result<(), EngineError> {
    use flacenc::bitsink::ByteSink;
    use flacenc::component::BitRepr;
    use flacenc::error::{SourceError, SourceErrorReason, Verify};
    use flacenc::source::{Fill, Source};

    struct Src<'a> {
        rd: &'a mut WavReader<BufReader<File>>,
        q: Quantizer,
        bits: usize,
        ch: usize,
        rate: usize,
        total: u64,
        done: u64,
        bufs: Vec<Vec<f64>>,
        inter: Vec<i32>,
        ctx: &'a Ctx,
        label: &'a str,
        stop: Option<EngineError>,
    }
    impl Source for Src<'_> {
        fn channels(&self) -> usize {
            self.ch
        }
        fn bits_per_sample(&self) -> usize {
            self.bits
        }
        fn sample_rate(&self) -> usize {
            self.rate
        }
        fn len_hint(&self) -> Option<usize> {
            Some(self.total as usize)
        }
        fn read_samples<F: Fill>(&mut self, block_size: usize, dest: &mut F) -> Result<usize, SourceError> {
            let pct = 80.0 + self.done as f64 / self.total.max(1) as f64 * 20.0;
            if !self.ctx.progress(pct, self.label) {
                self.stop = Some(EngineError::Cancelled);
                return Err(SourceError::by_reason(SourceErrorReason::IO(None)));
            }
            match next_block(self.rd, &mut self.q, block_size, &mut self.bufs, &mut self.inter) {
                Ok(0) => Ok(0),
                Ok(n) => {
                    self.done += n as u64;
                    dest.fill_interleaved(&self.inter)?;
                    Ok(n)
                }
                Err(e) => {
                    self.stop = Some(e);
                    Err(SourceError::by_reason(SourceErrorReason::IO(None)))
                }
            }
        }
    }

    let info = rd.info();
    let ch = usize::from(info.channels);
    let mut src = Src {
        rd,
        q: Quantizer::new(bits),
        bits: bits as usize,
        ch,
        rate: info.sample_rate as usize,
        total: info.frames,
        done: 0,
        bufs: vec![Vec::new(); ch],
        inter: Vec::new(),
        ctx,
        label,
        stop: None,
    };
    let config = flacenc::config::Encoder::default()
        .into_verified()
        .map_err(|e| EngineError::failed(format!("flac config: {e:?}")))?;
    let stream = flacenc::encode_with_fixed_block_size(&config, &mut src, BLOCK);
    if let Some(e) = src.stop.take() {
        return Err(e);
    }
    let stream = stream.map_err(|e| EngineError::failed(format!("FLAC encoding failed: {e}")))?;
    let mut sink = ByteSink::new();
    stream
        .write(&mut sink)
        .map_err(|e| EngineError::failed(format!("FLAC write failed: {e:?}")))?;
    std::fs::write(part, sink.as_slice()).map_err(EngineError::failed)
}

fn write_wav(rd: &mut WavReader<BufReader<File>>, part: &Path, bits: u32, ctx: &Ctx, label: &str) -> Result<(), EngineError> {
    let info = rd.info();
    let ch = usize::from(info.channels);
    let fmt = if bits == 16 { WavFormat::I16 } else { WavFormat::I24 };
    let f = File::create(part).map_err(EngineError::failed)?;
    let mut w = WavWriter::new(BufWriter::new(f), fmt, info.channels, info.sample_rate).map_err(EngineError::failed)?;
    let (mut q, mut bufs, mut inter, mut bytes) = (Quantizer::new(bits), vec![Vec::new(); ch], Vec::new(), Vec::new());
    let mut done = 0u64;
    loop {
        if !ctx.progress(80.0 + done as f64 / info.frames.max(1) as f64 * 20.0, label) {
            return Err(EngineError::Cancelled);
        }
        let n = next_block(rd, &mut q, BLOCK * 4, &mut bufs, &mut inter)?;
        if n == 0 {
            break;
        }
        done += n as u64;
        bytes.clear();
        for &v in &inter {
            let b = v.to_le_bytes();
            bytes.extend_from_slice(&b[..(bits / 8) as usize]);
        }
        w.write_raw(&bytes).map_err(EngineError::failed)?;
    }
    w.finish().map_err(EngineError::failed)?;
    w.into_inner().flush().map_err(EngineError::failed)
}

/// 80-bit IEEE extended, as AIFF stores the sample rate.
fn extended(rate: u32) -> [u8; 10] {
    let e = 31 - rate.leading_zeros();
    let exp = (16383 + e) as u16;
    let mant = (rate as u64) << (63 - e);
    let mut b = [0u8; 10];
    b[..2].copy_from_slice(&exp.to_be_bytes());
    b[2..].copy_from_slice(&mant.to_be_bytes());
    b
}

fn write_aiff(rd: &mut WavReader<BufReader<File>>, part: &Path, bits: u32, ctx: &Ctx, label: &str) -> Result<(), EngineError> {
    let info = rd.info();
    let ch = usize::from(info.channels);
    let bps = (bits / 8) as u64;
    let data = info.frames * ch as u64 * bps;
    let pad = data & 1;
    let ssnd = 8 + data;
    let form = 4 + (8 + 18) + (8 + ssnd) + pad;
    if form > u64::from(u32::MAX) {
        return Err(EngineError::failed("the file is too large for AIFF (4 GB limit)"));
    }
    let mut w = BufWriter::new(File::create(part).map_err(EngineError::failed)?);
    let mut h = Vec::new();
    h.extend_from_slice(b"FORM");
    h.extend_from_slice(&(form as u32).to_be_bytes());
    h.extend_from_slice(b"AIFF");
    h.extend_from_slice(b"COMM");
    h.extend_from_slice(&18u32.to_be_bytes());
    h.extend_from_slice(&info.channels.to_be_bytes());
    h.extend_from_slice(&(info.frames as u32).to_be_bytes());
    h.extend_from_slice(&(bits as u16).to_be_bytes());
    h.extend_from_slice(&extended(info.sample_rate));
    h.extend_from_slice(b"SSND");
    h.extend_from_slice(&(ssnd as u32).to_be_bytes());
    h.extend_from_slice(&[0u8; 8]); // offset, block size
    w.write_all(&h).map_err(EngineError::failed)?;
    let (mut q, mut bufs, mut inter, mut bytes) = (Quantizer::new(bits), vec![Vec::new(); ch], Vec::new(), Vec::new());
    let mut done = 0u64;
    loop {
        if !ctx.progress(80.0 + done as f64 / info.frames.max(1) as f64 * 20.0, label) {
            return Err(EngineError::Cancelled);
        }
        let n = next_block(rd, &mut q, BLOCK * 4, &mut bufs, &mut inter)?;
        if n == 0 {
            break;
        }
        done += n as u64;
        bytes.clear();
        for &v in &inter {
            let b = v.to_be_bytes();
            bytes.extend_from_slice(&b[(4 - bps as usize)..]);
        }
        w.write_all(&bytes).map_err(EngineError::failed)?;
    }
    if pad == 1 {
        w.write_all(&[0]).map_err(EngineError::failed)?;
    }
    w.flush().map_err(EngineError::failed)
}
