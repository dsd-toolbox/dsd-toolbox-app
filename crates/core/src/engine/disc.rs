//! The shared part of copying a disc: listing and copying through `dsd-toolbox-sacd`, for an
//! ISO file and for a PS3 alike. Maps the crate's events to the job's progress, and the job's
//! cancel flag to the crate's cancel token.

use super::{ensure_dir, Ctx, EngineError, EngineOutput};
use crate::model::{AreaChoice, AreaInfo, DiscInfo, DsdContainer, TrackInfo};
use dsd_toolbox_sacd::source::Ctx as SrcCtx;
use dsd_toolbox_sacd::{copy as sacd_copy, read_info, Areas, CancelToken, Container, DiscSource, Error, Event, Options, Want};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

fn map_err(e: Error) -> EngineError {
    match e {
        Error::Cancelled => EngineError::Cancelled,
        e => EngineError::Failed(e.to_string()),
    }
}

/// Runs `f` with a cancel token that follows the job's cancel flag (checked every 50 ms, so
/// a cancel reaches a network wait too).
fn with_token<T>(ctx: &Ctx, f: impl FnOnce(&CancelToken) -> T) -> T {
    let token = CancelToken::new();
    let done = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                if ctx.is_cancelled() {
                    token.cancel();
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        });
        let r = f(&token);
        done.store(true, Ordering::Relaxed);
        r
    })
}

/// Lists the disc: opens only the table of contents (a PS3 sends just those).
pub fn probe(source: &dyn DiscSource) -> Result<DiscInfo, EngineError> {
    let (ctx, _flag) = Ctx::detached();
    let tmp = std::env::temp_dir();
    let info = with_token(&ctx, |token| -> Result<_, Error> {
        let opened = source.open(
            Want::Toc,
            &mut SrcCtx {
                cancel: token,
                events: &mut |_| {},
                workdir: &tmp,
            },
        )?;
        read_info(&opened.image)
    })
    .map_err(map_err)?;
    let title = if info.album_title.is_empty() {
        info.disc_title.clone()
    } else {
        info.album_title.clone()
    };
    let artist = if info.album_artist.is_empty() {
        info.disc_artist.clone()
    } else {
        info.album_artist.clone()
    };
    let areas = info
        .areas
        .iter()
        .map(|a| AreaInfo {
            area: if a.area == "stereo" {
                AreaChoice::Stereo
            } else {
                AreaChoice::Multichannel
            },
            channels: a.channels,
            tracks: a
                .tracks
                .iter()
                .map(|t| TrackInfo {
                    number: t.number,
                    title: t.title.clone(),
                    seconds: t.seconds,
                })
                .collect(),
        })
        .collect();
    Ok(DiscInfo {
        title,
        artist,
        areas,
    })
}

/// Copies tracks to DSF or DSDIFF. `network` gives the first half of the progress bar to the
/// copy of the disc from the PS3.
pub struct CopyArgs<'a> {
    pub out_dir: &'a Path,
    pub area: Option<AreaChoice>,
    pub tracks: &'a [u32],
    pub container: DsdContainer,
    pub lookup: bool,
}

pub fn copy(source: &dyn DiscSource, a: &CopyArgs, network: bool, ctx: &Ctx) -> Result<EngineOutput, EngineError> {
    let CopyArgs {
        out_dir,
        area,
        tracks,
        container,
        lookup,
    } = *a;
    ensure_dir(out_dir)?;
    let options = Options {
        container: match container {
            DsdContainer::Dsf => Container::Dsf,
            DsdContainer::Dff => Container::Dff,
        },
        output_dir: out_dir.to_path_buf(),
        areas: match area {
            Some(AreaChoice::Multichannel) => Areas::Multichannel,
            _ => Areas::Stereo,
        },
        tracks: tracks.to_vec(),
        musicbrainz: lookup,
        cover: lookup,
        ..Options::default()
    };
    let base = if network { 50.0 } else { 0.0 };
    let mut handler = |e: Event| match e {
        Event::Network {
            stage,
            done_sectors,
            total_sectors,
        } => {
            let pct = if total_sectors == 0 {
                0.0
            } else {
                done_sectors as f64 / total_sectors as f64 * base
            };
            ctx.progress(pct, &format!("PS3: {stage}"));
        }
        Event::TrackStart { index, count, path, .. } => {
            let name = Path::new(&path)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or(path);
            ctx.message(base, &format!("Track {} of {}: {}", index + 1, count, name));
        }
        Event::Progress { percent, message, .. } => {
            ctx.progress(base + percent * (100.0 - base) / 100.0, &message);
        }
        Event::Warning { message } | Event::Note { message } => ctx.message(base, &message),
        _ => {}
    };
    if lookup && !network {
        // the lookup and the cover download come before the first track; say so, or the bar looks stuck
        ctx.message(base, "Looking up names and cover art on MusicBrainz…");
    }
    let report = with_token(ctx, |token| sacd_copy(source, &options, token, &mut handler)).map_err(|e| {
        // a cancel can surface as a broken connection; the job's own flag says what happened
        if ctx.is_cancelled() {
            EngineError::Cancelled
        } else {
            map_err(e)
        }
    })?;
    if report.failed > 0 {
        return Err(EngineError::failed(format!("{} track(s) could not be written", report.failed)));
    }
    ctx.progress(100.0, "Done");
    let mut detail = format!("{} file(s) from {}", report.files.len(), source.label());
    if report.skipped > 0 {
        detail.push_str(&format!(", {} skipped", report.skipped));
    }
    if !report.gaps.is_empty() {
        detail.push_str(&format!(", {} damaged span(s)", report.gaps.len()));
    }
    Ok(EngineOutput {
        outputs: report.files,
        detail,
        ..Default::default()
    })
}
