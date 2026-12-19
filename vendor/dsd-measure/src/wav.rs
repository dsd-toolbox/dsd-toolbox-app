// DEDUP: wav reader/writer: also in dsd2pcm's PCM writers and dsd-toolbox-app core engine/convert.rs; to be merged into one shared library after the audit.
//! Minimal WAV reader and writer: 16/24/32-bit integer and 32/64-bit float, any channel count.

use crate::error::{Error, Result};
use std::path::Path;

/// Sample format for [`write_wav`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Subtype {
    Pcm16,
    Pcm24,
    Pcm32,
    Float32,
    Float64,
}

impl Subtype {
    pub fn parse(s: &str) -> Result<Self> {
        Ok(match s {
            "pcm16" => Self::Pcm16,
            "pcm24" => Self::Pcm24,
            "pcm32" => Self::Pcm32,
            "float32" => Self::Float32,
            "float64" => Self::Float64,
            _ => return Err(Error::Invalid(format!("unknown subtype {s}"))),
        })
    }
}

/// Write `data[channel][sample]` as WAV, byte for byte what the Python writes.
pub fn write_wav(path: &Path, data: &[Vec<f64>], fs: u32, subtype: Subtype) -> Result<()> {
    let ch = data.len();
    let n = data[0].len();
    let (fmt, bits) = match subtype {
        Subtype::Float32 => (3u16, 32u16),
        Subtype::Float64 => (3, 64),
        Subtype::Pcm16 => (1, 16),
        Subtype::Pcm24 => (1, 24),
        Subtype::Pcm32 => (1, 32),
    };
    let mut raw = Vec::with_capacity(n * ch * bits as usize / 8);
    for i in 0..n {
        for c in data {
            let v = c[i];
            match subtype {
                Subtype::Float32 => raw.extend_from_slice(&(v as f32).to_le_bytes()),
                Subtype::Float64 => raw.extend_from_slice(&v.to_le_bytes()),
                _ => {
                    let scale = (1u64 << (bits - 1)) as f64;
                    let q = (v * scale).round_ties_even().clamp(-scale, scale - 1.0) as i64;
                    match bits {
                        16 => raw.extend_from_slice(&(q as i16).to_le_bytes()),
                        32 => raw.extend_from_slice(&(q as i32).to_le_bytes()),
                        _ => raw.extend_from_slice(&(q as i32).to_le_bytes()[..3]),
                    }
                }
            }
        }
    }
    let block = (ch as u32) * bits as u32 / 8;
    let ext = fmt == 3;
    let mut fmt_body = vec![];
    fmt_body.extend_from_slice(&fmt.to_le_bytes());
    fmt_body.extend_from_slice(&(ch as u16).to_le_bytes());
    fmt_body.extend_from_slice(&fs.to_le_bytes());
    fmt_body.extend_from_slice(&(fs * block).to_le_bytes());
    fmt_body.extend_from_slice(&(block as u16).to_le_bytes());
    fmt_body.extend_from_slice(&bits.to_le_bytes());
    if ext {
        fmt_body.extend_from_slice(&[0, 0]);
    }
    let mut hdr = b"fmt ".to_vec();
    hdr.extend_from_slice(&(fmt_body.len() as u32).to_le_bytes());
    hdr.extend(fmt_body);
    if ext {
        hdr.extend_from_slice(b"fact");
        hdr.extend_from_slice(&4u32.to_le_bytes());
        hdr.extend_from_slice(&(n as u32).to_le_bytes());
    }
    hdr.extend_from_slice(b"data");
    hdr.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&((4 + hdr.len() + raw.len()) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend(hdr);
    out.extend(raw);
    std::fs::write(path, out)?;
    Ok(())
}

/// Read a WAV file: `(data[channel][sample] in -1..1, rate)`.
pub fn read_wav(path: &Path) -> Result<(Vec<Vec<f64>>, u32)> {
    parse_wav(&std::fs::read(path)?)
}

/// [`read_wav`] on bytes already in memory.
pub fn parse_wav(buf: &[u8]) -> Result<(Vec<Vec<f64>>, u32)> {
    if buf.len() < 12 || &buf[..4] != b"RIFF" || &buf[8..12] != b"WAVE" {
        return Err(Error::Format("not a WAV file".into()));
    }
    let u16le = |b: &[u8]| u16::from_le_bytes([b[0], b[1]]);
    let u32le = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let (mut pos, mut fmt, mut data) = (12usize, None, None);
    while pos + 8 <= buf.len() {
        let cid = &buf[pos..pos + 4];
        let size = u32le(&buf[pos + 4..]) as usize;
        let end = (pos + 8 + size).min(buf.len());
        let body = &buf[pos + 8..end];
        if cid == b"fmt " {
            if body.len() < 16 {
                return Err(Error::Format(format!("truncated WAV fmt chunk: {} bytes, need 16", body.len())));
            }
            let mut tag = u16le(body);
            if tag == 0xFFFE && body.len() >= 26 {
                tag = u16le(&body[24..]);
            }
            fmt = Some((tag, u16le(&body[2..]) as usize, u32le(&body[4..]), u16le(&body[14..])));
        } else if cid == b"data" {
            data = Some(body);
        }
        pos += 8 + size + (size & 1);
    }
    let ((tag, ch, fs, bits), data) = match (fmt, data) {
        (Some(f), Some(d)) => (f, d),
        _ => return Err(Error::Format("missing fmt or data chunk".into())),
    };
    if ch < 1 || fs < 1 {
        return Err(Error::Format(format!("not a usable WAV header: {ch} channels, rate {fs}")));
    }
    let x: Vec<f64> = match (tag, bits) {
        (3, 32) => data
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64)
            .collect(),
        (3, 64) => data.chunks_exact(8).map(|b| f64::from_le_bytes(b.try_into().unwrap())).collect(),
        (1, 16) => data
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]) as f64 / 32768.0)
            .collect(),
        (1, 24) => data
            .chunks_exact(3)
            .map(|b| {
                let v = (b[0] as i32) | ((b[1] as i32) << 8) | ((b[2] as i32) << 16);
                let v = if v & 0x80_0000 != 0 { v - 0x100_0000 } else { v };
                v as f64 / 8388608.0
            })
            .collect(),
        (1, 32) => data
            .chunks_exact(4)
            .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64 / 2147483648.0)
            .collect(),
        _ => return Err(Error::Format(format!("unsupported WAV format tag={tag} bits={bits}"))),
    };
    let n = x.len() / ch;
    let out = (0..ch).map(|c| (0..n).map(|i| x[i * ch + c]).collect()).collect();
    Ok((out, fs))
}
