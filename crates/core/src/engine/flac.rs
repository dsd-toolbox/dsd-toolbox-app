//! FLAC output with `flac-codec`: streaming, with Vorbis comments and the cover picture.
//! The encode wrapper is public so the quality gate (tests/flac_gate.rs) and the fuzz target
//! exercise exactly what Convert uses.

use super::tags::Tags;
use super::EngineError;
use flac_codec::encode::{FlacSampleWriter, Options};
use flac_codec::metadata::{Picture, PictureType};
use std::path::Path;

/// Frames per FLAC block (inside the FLAC subset at every sample rate).
pub const BLOCK_FRAMES: usize = 4096;

fn fail(e: flac_codec::Error) -> EngineError {
    EngineError::failed(format!("FLAC encoding failed: {e}"))
}

/// Streams PCM into `path`. `next` fills the buffer with interleaved samples (cleared first by
/// the callee) and returns the number of frames, 0 at the end; it may stop the job by returning
/// an error. `total_frames` is the exact length.
pub fn encode(
    path: &Path,
    rate: u32,
    bits: u32,
    channels: u8,
    total_frames: u64,
    tags: &Tags,
    mut next: impl FnMut(&mut Vec<i32>) -> Result<usize, EngineError>,
) -> Result<(), EngineError> {
    let mut options = Options::default().overwrite().no_padding().no_seektable();
    for (k, v) in [("TITLE", &tags.title), ("ARTIST", &tags.artist), ("ALBUM", &tags.album)] {
        if let Some(v) = v {
            options = options.tag(k, v);
        }
    }
    if let Some((mime, data)) = &tags.cover {
        options = options.picture(Picture {
            picture_type: PictureType::FrontCover,
            media_type: mime.clone(),
            description: String::new(),
            width: 0,
            height: 0,
            color_depth: 0,
            colors_used: None,
            data: data.clone(),
        });
    }
    // flac-codec 1.3.3 writes an invalid stream (the reference decoder loses sync, symphonia reads wrong
    // samples) for some very short blocks (4 or 8 frames) that use a Rice partition order above 0; the fuzz
    // job found it. Only a stream whose last block is that short is affected, so only it gives up the higher
    // orders (the cost is nil: such a block is a few bytes).
    let tail = total_frames % BLOCK_FRAMES as u64;
    if (1..16).contains(&tail) {
        options = options
            .max_partition_order(0)
            .map_err(|e| EngineError::failed(format!("FLAC encoding failed: {e}")))?;
    }
    let total = total_frames.checked_mul(u64::from(channels)).filter(|t| *t > 0);
    let mut w = FlacSampleWriter::create(path, options, rate, bits, channels, total).map_err(fail)?;
    let mut buf = Vec::new();
    loop {
        let n = next(&mut buf)?;
        if n == 0 {
            break;
        }
        w.write(&buf).map_err(fail)?;
    }
    w.finalize().map_err(fail)
}

/// Encodes interleaved samples held in memory (tests, fuzzing, tools).
pub fn encode_pcm(path: &Path, rate: u32, bits: u32, channels: u8, samples: &[i32], tags: &Tags) -> Result<(), EngineError> {
    let frame = usize::from(channels);
    let mut pos = 0;
    encode(path, rate, bits, channels, (samples.len() / frame) as u64, tags, |buf| {
        buf.clear();
        let end = (pos + BLOCK_FRAMES * frame).min(samples.len() / frame * frame);
        buf.extend_from_slice(&samples[pos..end]);
        let n = (end - pos) / frame;
        pos = end;
        Ok(n)
    })
}
