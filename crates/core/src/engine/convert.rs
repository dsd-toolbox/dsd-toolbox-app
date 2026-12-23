//! DSD to PCM with the `dsd2pcm` crate (DSF or DFF, DSD64, to 24-bit PCM), then, when the
//! output is not 24-bit WAV, a second pass that requantizes (16-bit: TPDF dither) and writes
//! FLAC (`flac-codec`, streaming, with Vorbis comments and the cover), AIFF or 16-bit WAV. The intermediate 24-bit WAV is a temporary file next to
//! the output, removed on every path.

use super::tags::Tags;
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
    if spec.format == PcmFormat::Alac && spec.bits != 16 {
        return Err(EngineError::failed(
            "ALAC output is 16-bit only (the encoder has no 24-bit path); use FLAC, WAV or AIFF for 24-bit",
        ));
    }
    ensure_dir(&spec.out_dir)?;
    let (out, replaces) = match super::resolve(output_path(spec), spec.existing) {
        super::Target::Write(p, r) => (p, r),
        super::Target::Skip => {
            ctx.progress(100.0, "Skipped: the file is already there");
            return Ok(super::one_file_output(None, false, &spec.out_dir, String::new()));
        }
    };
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
        let tags = super::tags::read_dsf_tags(&spec.input);
        encode(
            &wav24,
            &out,
            spec.format,
            spec.bits,
            &tags,
            ctx,
            &format!("Writing {}", spec.format.label()),
        )?;
        if spec.bits == 16 {
            detail.push_str(", TPDF dither");
        }
    }
    ctx.progress(100.0, "Done");
    Ok(super::one_file_output(Some(out), replaces, &spec.out_dir, detail))
}

// DEDUP: TPDF dither and requantizing also exist in dsd2pcm's `pysacd` filter and in dsd-signal / dsd-measure
// (encodefile, wav writer); move to one shared PCM-output module.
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
pub fn encode(wav: &Path, out: &Path, format: PcmFormat, bits: u32, tags: &Tags, ctx: &Ctx, label: &str) -> Result<(), EngineError> {
    let f = File::open(wav).map_err(EngineError::failed)?;
    let mut rd = WavReader::new(BufReader::with_capacity(1 << 20, f)).map_err(EngineError::failed)?;
    let info = rd.info();
    let part = out.with_extension(format!("{}.part", format.ext()));
    let res = (|| -> Result<(), EngineError> {
        match format {
            PcmFormat::Flac => write_flac(&mut rd, &part, bits, tags, ctx, label),
            PcmFormat::Aiff => write_aiff(&mut rd, &part, bits, ctx, label),
            PcmFormat::Wav => write_wav(&mut rd, &part, bits, ctx, label),
            PcmFormat::Alac => write_alac(&mut rd, &part, tags, ctx, label),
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

fn write_flac(rd: &mut WavReader<BufReader<File>>, part: &Path, bits: u32, tags: &Tags, ctx: &Ctx, label: &str) -> Result<(), EngineError> {
    let info = rd.info();
    let ch = usize::from(info.channels);
    let (mut q, mut bufs) = (Quantizer::new(bits), vec![Vec::new(); ch]);
    let mut done = 0u64;
    super::flac::encode(part, info.sample_rate, bits, info.channels as u8, info.frames, tags, |inter| {
        if !ctx.progress(80.0 + done as f64 / info.frames.max(1) as f64 * 20.0, label) {
            return Err(EngineError::Cancelled);
        }
        let n = next_block(rd, &mut q, BLOCK, &mut bufs, inter)?;
        done += n as u64;
        Ok(n)
    })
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

// AIFF is read with symphonia (Upsample) and, inside dsd-measure only, by its own reader; this is the only AIFF
// writer. It belongs in a shared audio-file crate (also WAV via dsd2pcm::wav and FLAC/ALAC output, which dsd-measure's encodefile will need too).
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

fn write_alac(rd: &mut WavReader<BufReader<File>>, part: &Path, tags: &Tags, ctx: &Ctx, label: &str) -> Result<(), EngineError> {
    use alac_encoder::{AlacEncoder, FormatDescription, DEFAULT_FRAME_SIZE};
    let info = rd.info();
    let ch = usize::from(info.channels);
    if ch > 8 {
        return Err(EngineError::failed("ALAC supports up to 8 channels"));
    }
    let input = FormatDescription::pcm::<i16>(f64::from(info.sample_rate), u32::from(info.channels));
    let output = FormatDescription::alac(f64::from(info.sample_rate), DEFAULT_FRAME_SIZE as u32, u32::from(info.channels));
    let mut enc = AlacEncoder::new(&output);
    let mut buf = vec![0u8; output.max_packet_size()];
    let (mut q, mut bufs, mut inter, mut bytes) = (Quantizer::new(16), vec![Vec::new(); ch], Vec::new(), Vec::new());
    let (mut data, mut sizes) = (Vec::new(), Vec::new());
    let mut done = 0u64;
    loop {
        if !ctx.progress(80.0 + done as f64 / info.frames.max(1) as f64 * 20.0, label) {
            return Err(EngineError::Cancelled);
        }
        let n = next_block(rd, &mut q, DEFAULT_FRAME_SIZE, &mut bufs, &mut inter)?;
        if n == 0 {
            break;
        }
        done += n as u64;
        bytes.clear();
        for &v in &inter {
            bytes.extend_from_slice(&(v as i16).to_le_bytes());
        }
        let len = enc.encode(&input, &bytes, &mut buf);
        data.extend_from_slice(&buf[..len]);
        sizes.push(len as u32);
    }
    let cookie = enc.magic_cookie();
    let m = super::m4a::M4a {
        sample_rate: info.sample_rate,
        channels: info.channels,
        bits: 16,
        packet_frames: DEFAULT_FRAME_SIZE as u32,
        total_frames: done,
        cookie: &cookie,
        sizes: &sizes,
        tags,
    };
    let mut w = BufWriter::new(File::create(part).map_err(EngineError::failed)?);
    w.write_all(&m.header(data.len() as u64)).map_err(EngineError::failed)?;
    w.write_all(&data).map_err(EngineError::failed)?;
    w.flush().map_err(EngineError::failed)
}
