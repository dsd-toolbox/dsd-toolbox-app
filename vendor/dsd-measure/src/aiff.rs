// DEDUP: aiff reader/writer: also in dsd2pcm's PCM writers and dsd-toolbox-app core engine/convert.rs; to be merged into one shared library after the audit.
//! Minimal AIFF / AIFF-C reader: 8 to 32-bit integer PCM (big endian, or little endian `sowt`) and float.

use crate::error::{Error, Result};
use std::path::Path;

fn ext80(b: &[u8]) -> Result<f64> {
    let se = u16::from_be_bytes([b[0], b[1]]);
    let mant = u64::from_be_bytes(b[2..10].try_into().unwrap());
    let exp = (se & 0x7FFF) as i32;
    if exp == 0 && mant == 0 {
        return Ok(0.0);
    }
    if exp == 0x7FFF {
        return Err(Error::Format("bad AIFF sample rate".into()));
    }
    let v = mant as f64 * 2f64.powi(exp - 16383 - 63);
    Ok(if se & 0x8000 != 0 { -v } else { v })
}

/// Read an AIFF file: `(data[channel][sample] in -1..1, rate)`.
pub fn read_aiff(path: &Path) -> Result<(Vec<Vec<f64>>, u32)> {
    parse_aiff(&std::fs::read(path)?)
}

/// [`read_aiff`] on bytes already in memory.
pub fn parse_aiff(buf: &[u8]) -> Result<(Vec<Vec<f64>>, u32)> {
    if buf.len() < 12 || &buf[..4] != b"FORM" || (&buf[8..12] != b"AIFF" && &buf[8..12] != b"AIFC") {
        return Err(Error::Format("not an AIFF file".into()));
    }
    let aifc = &buf[8..12] == b"AIFC";
    let (mut pos, mut comm, mut sound, mut comp) = (12usize, None, None, *b"NONE");
    while pos + 8 <= buf.len() {
        let cid = &buf[pos..pos + 4];
        let size = u32::from_be_bytes(buf[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let end = (pos + 8 + size).min(buf.len());
        let body = &buf[pos + 8..end];
        if cid == b"COMM" {
            if body.len() < 18 || (aifc && body.len() < 22) {
                return Err(Error::Format("truncated AIFF COMM chunk".into()));
            }
            let ch = u16::from_be_bytes([body[0], body[1]]) as usize;
            let frames = u32::from_be_bytes(body[2..6].try_into().unwrap()) as usize;
            let bits = u16::from_be_bytes([body[6], body[7]]) as usize;
            comm = Some((ch, frames, bits, ext80(&body[8..18])?));
            if aifc {
                comp = body[18..22].try_into().unwrap();
            }
        } else if cid == b"SSND" {
            if body.len() < 8 {
                return Err(Error::Format("truncated AIFF SSND chunk".into()));
            }
            let offset = u32::from_be_bytes(body[..4].try_into().unwrap()) as usize;
            sound = Some(&body[(8 + offset).min(body.len())..]);
        }
        pos += 8 + size + (size & 1);
    }
    let ((ch, frames, bits, fs), sound) = match (comm, sound) {
        (Some(c), Some(s)) => (c, s),
        _ => return Err(Error::Format("missing COMM or SSND chunk".into())),
    };
    if ch < 1 || fs < 1.0 || bits < 1 {
        return Err(Error::Format(format!(
            "not a usable AIFF header: {ch} channels, rate {fs}, {bits} bits"
        )));
    }
    let x: Vec<f64> = if (&comp == b"fl32" || &comp == b"FL32") && bits == 32 {
        sound
            .chunks_exact(4)
            .map(|b| f32::from_be_bytes(b.try_into().unwrap()) as f64)
            .collect()
    } else if (&comp == b"fl64" || &comp == b"FL64") && bits == 64 {
        sound.chunks_exact(8).map(|b| f64::from_be_bytes(b.try_into().unwrap())).collect()
    } else if (&comp == b"NONE" || &comp == b"sowt" || &comp == b"twos") && bits <= 32 {
        let width = (bits + 7) / 8;
        let little = &comp == b"sowt";
        let sign: i64 = 1 << (8 * width - 1);
        sound
            .chunks_exact(width)
            .map(|b| {
                let mut v: i64 = 0;
                for k in 0..width {
                    let i = if little { k } else { width - 1 - k };
                    v |= (b[i] as i64) << (8 * k);
                }
                if v & sign != 0 {
                    v -= sign << 1;
                }
                v as f64 / sign as f64
            })
            .collect()
    } else {
        return Err(Error::Format(format!(
            "unsupported AIFF format: compression {:?}, {bits} bits",
            String::from_utf8_lossy(&comp)
        )));
    };
    let mut n = x.len() / ch;
    if frames > 0 {
        n = n.min(frames);
    }
    let out = (0..ch).map(|c| (0..n).map(|i| x[i * ch + c]).collect()).collect();
    Ok((out, fs.round() as u32))
}
