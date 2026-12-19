//! SACD ISO: list areas and tracks, and extract tracks to DSF or DSDIFF, with the
//! `scarletbook` crate. Tracks are written one after another (exact, each audio sector
//! read once), to a `.part` file that is renamed when complete.

use super::{ensure_dir, sanitize, Ctx, EngineError, EngineOutput};
use crate::model::{AreaChoice, AreaInfo, DiscInfo, DsdContainer, IsoSpec, TrackInfo};
use scarletbook::audio::{AudioFrame, TrackAudio};
use scarletbook::output::{Format, OutputOptions, PositionSource};
use scarletbook::{CursorOptions, Disc, FrameSpan, Slot, TrackAudioCursor};
use std::borrow::Cow;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufReader, Read, Seek, Write};
use std::path::Path;

fn slot_of(c: AreaChoice) -> Slot {
    match c {
        AreaChoice::Stereo => Slot::TwoChannel,
        AreaChoice::Multichannel => Slot::Multichannel,
    }
}

fn choice_of(s: Slot) -> AreaChoice {
    match s {
        Slot::TwoChannel => AreaChoice::Stereo,
        _ => AreaChoice::Multichannel,
    }
}

/// Text from a disc can hold control characters: show it safely.
fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

fn open(path: &Path) -> Result<Disc<BufReader<File>>, EngineError> {
    let f = File::open(path).map_err(|e| EngineError::failed(format!("cannot open {}: {e}", path.display())))?;
    Disc::open(BufReader::with_capacity(1 << 20, f))
        .map_err(|e| EngineError::failed(format!("{} is not a readable SACD image: {e}", path.display())))
}

/// The areas and tracks of an ISO.
pub fn probe(path: &Path) -> Result<DiscInfo, EngineError> {
    let disc = open(path)?;
    let toc = disc.toc();
    let title = toc.master.text.album_title.as_deref().map(clean).unwrap_or_default();
    let areas = toc
        .areas
        .iter()
        .map(|a| AreaInfo {
            area: choice_of(a.slot),
            channels: u32::from(a.channel_count),
            tracks: a
                .tracks
                .iter()
                .map(|t| TrackInfo {
                    number: u32::from(t.number),
                    title: t.text.title.as_deref().map(clean).unwrap_or_default(),
                    seconds: f64::from(t.duration_frames) / 75.0,
                })
                .collect(),
        })
        .collect();
    Ok(DiscInfo { title, areas })
}

struct Window<'a, R> {
    frames: TrackAudio<'a, R>,
    kept: VecDeque<AudioFrame>,
}

impl<R: Read + Seek> PositionSource for Window<'_, R> {
    fn content(&mut self, t: u32) -> Result<Cow<'_, [u8]>, scarletbook::Error> {
        while self.kept.back().is_none_or(|f| f.number < t) {
            let frame = self.frames.next().ok_or(scarletbook::Error::InvalidArgument("past the range"))??;
            self.kept.push_back(frame);
        }
        while self.kept.front().is_some_and(|f| f.number.saturating_add(4) < t) {
            self.kept.pop_front();
        }
        let front = self.kept.front().map_or(t, |f| f.number);
        let i = t.checked_sub(front).ok_or(scarletbook::Error::InvalidArgument("no longer held"))?;
        let frame = self.kept.get(i as usize).ok_or(scarletbook::Error::InvalidArgument("not held"))?;
        Ok(Cow::Borrowed(&frame.data))
    }
}

const BUFFER: usize = 4 << 20;

pub fn run(spec: &IsoSpec, ctx: &Ctx) -> Result<EngineOutput, EngineError> {
    let mut disc = open(&spec.iso)?;
    let toc = disc.toc().clone();
    let slot = match spec.area {
        Some(a) => slot_of(a),
        None => toc
            .areas
            .iter()
            .map(|a| a.slot)
            .find(|s| *s == Slot::TwoChannel)
            .or_else(|| toc.areas.first().map(|a| a.slot))
            .ok_or_else(|| EngineError::failed("the disc has no audio area"))?,
    };
    let area = toc.area(slot).ok_or_else(|| EngineError::failed("the disc has no such area"))?;
    let numbers: Vec<u32> = if spec.tracks.is_empty() {
        area.tracks.iter().map(|t| u32::from(t.number)).collect()
    } else {
        spec.tracks.clone()
    };
    for n in &numbers {
        if !area.tracks.iter().any(|t| u32::from(t.number) == *n) {
            return Err(EngineError::failed(format!("track {n} is not on the disc")));
        }
    }
    let (format, ext) = match spec.container {
        DsdContainer::Dsf => (Format::DsdiffDsd, "dsf"),
        DsdContainer::Dff => (Format::DsdiffDsd, "dff"),
    };
    let format = if spec.container == DsdContainer::Dsf { Format::Dsf } else { format };
    let album = sanitize(&toc.master.text.album_title.as_deref().map(clean).unwrap_or_else(|| "SACD".into()));
    let dir = spec.out_dir.join(&album);
    ensure_dir(&dir)?;

    // Plan: layouts first, so the total size is known for the progress bar.
    let opts = OutputOptions::default();
    let mut plans = Vec::new();
    let mut total: u64 = 0;
    for &n in &numbers {
        let (first, end) = disc.track_range_with_pause(slot, n).map_err(EngineError::failed)?;
        let layout = disc
            .output_layout(slot, first, end, format, &opts)
            .map_err(|e| EngineError::failed(format!("track {n}: {e}")))?;
        total += layout.size();
        plans.push((n, first, end, layout));
    }
    let mut done_bytes: u64 = 0;
    let mut outputs = Vec::new();
    let mut buf = vec![0u8; BUFFER];
    let mut cursor: Option<TrackAudioCursor> = None;
    let count = plans.len();
    for (n, first, end, layout) in plans {
        let title = area
            .tracks
            .iter()
            .find(|t| u32::from(t.number) == n)
            .and_then(|t| t.text.title.as_deref().map(clean))
            .unwrap_or_default();
        let fname = if title.is_empty() {
            format!("{n:02}.{ext}")
        } else {
            format!("{n:02} {}.{ext}", sanitize(&title))
        };
        let path = dir.join(&fname);
        let part = dir.join(format!("{fname}.part"));
        let c = match cursor.take() {
            Some(prev) => disc.continue_range_audio(prev, slot, first, end),
            None => disc.audio_cursor(slot, FrameSpan::Range(first, end), CursorOptions::new()),
        }
        .map_err(EngineError::failed)?;
        let mut source = Window {
            frames: disc.read_track_audio(c),
            kept: VecDeque::new(),
        };
        let mut file = File::create(&part).map_err(EngineError::failed)?;
        let mut offset = 0u64;
        let msg = format!("Track {n} of {count}: {fname}");
        while offset < layout.size() {
            let pct = (done_bytes + offset) as f64 / total.max(1) as f64 * 100.0;
            if !ctx.progress(pct, &msg) {
                drop(file);
                let _ = std::fs::remove_file(&part);
                return Err(EngineError::Cancelled);
            }
            let filled = match layout.fill(offset, &mut buf, &mut source) {
                Ok(f) => f,
                Err(e) => {
                    drop(file);
                    let _ = std::fs::remove_file(&part);
                    return Err(EngineError::failed(format!("track {n}: {e}")));
                }
            };
            if filled == 0 {
                break;
            }
            if let Err(e) = file.write_all(&buf[..filled]) {
                drop(file);
                let _ = std::fs::remove_file(&part);
                return Err(EngineError::failed(format!("cannot write {}: {e}", part.display())));
            }
            offset += filled as u64;
        }
        file.flush().map_err(EngineError::failed)?;
        drop(file);
        cursor = Some(source.frames.into_cursor());
        std::fs::rename(&part, &path).map_err(EngineError::failed)?;
        done_bytes += layout.size();
        outputs.push(path);
    }
    ctx.progress(100.0, "Done");
    Ok(EngineOutput {
        detail: format!(
            "{} track(s) from {} area, {} MB",
            outputs.len(),
            if slot == Slot::TwoChannel { "stereo" } else { "multichannel" },
            done_bytes / 1_000_000
        ),
        outputs,
    })
}
