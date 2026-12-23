//! The shared part of copying a disc: listing and copying through `dsd-toolbox-sacd`, for an
//! ISO file and for a PS3 alike. Maps the crate's events to the job's progress, and the job's
//! cancel flag to the crate's cancel token.

use super::lookup::{self, Cached};
use super::{ensure_dir, Ctx, EngineError, EngineOutput};
use crate::model::{AreaChoice, AreaInfo, DiscInfo, DsdContainer, Existing, Summary, TrackInfo};
use dsd_toolbox_sacd::source::Ctx as SrcCtx;
use dsd_toolbox_sacd::{copy as sacd_copy, read_info, Areas, CancelToken, Container, DiscSource, Error, Event, Options, Want};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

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
    // the same correction the copy makes to the tags when MusicBrainz knows nothing better
    let performers: Vec<Option<String>> = info
        .areas
        .first()
        .map(|a| a.tracks.iter().map(|t| Some(t.performer.clone())).collect())
        .unwrap_or_default();
    let (title, artist, swapped) = dsd_toolbox_sacd::tags::unswap(Some(title), Some(artist), &performers);
    let (title, artist) = (title.unwrap_or_default(), artist.unwrap_or_default());
    let note = if swapped {
        "The disc's own text has the album and the artist swapped; corrected.".to_string()
    } else {
        String::new()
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
        note,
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
    pub existing: Existing,
    /// The disc's key in the lookup cache (see [`lookup::key_iso`]).
    pub key: &'a str,
}

/// How long a copy waits for the lookup that was started when the disc was loaded.
const LOOKUP_DEADLINE: Duration = Duration::from_secs(150);

/// The options of a copy; with `lookup`, the lookup started at load time is waited for and used.
fn options_for(a: &CopyArgs, ctx: &Ctx, dry_run: bool) -> Options {
    let mut options = Options {
        container: match a.container {
            DsdContainer::Dsf => Container::Dsf,
            DsdContainer::Dff => Container::Dff,
        },
        output_dir: a.out_dir.to_path_buf(),
        areas: match a.area {
            Some(AreaChoice::Multichannel) => Areas::Multichannel,
            Some(AreaChoice::Both) => Areas::Both,
            _ => Areas::Stereo,
        },
        tracks: a.tracks.to_vec(),
        musicbrainz: a.lookup,
        cover: a.lookup,
        overwrite: a.existing == Existing::Replace,
        keep_both: a.existing == Existing::KeepBoth,
        dry_run,
        ..Options::default()
    };
    if a.lookup {
        // these come before anything is copied, also before the network copy of a PS3 disc: always 0
        match lookup::wait(a.key, ctx, LOOKUP_DEADLINE, || {
            ctx.message(0.0, "Waiting for the MusicBrainz lookup that started when the disc was loaded…")
        }) {
            Cached::Ready(p) => {
                options.prefetched = Some(p);
                options.musicbrainz = false;
                if !dry_run {
                    // replaces the wait message: the lookup is over
                    ctx.message(0.0, "Copying…");
                }
            }
            Cached::None => {
                if !dry_run {
                    ctx.message(0.0, "Looking up names and cover art on MusicBrainz…");
                }
            }
            Cached::Failed => {
                options.musicbrainz = false;
                ctx.message(0.0, "MusicBrainz was busy or unreachable; using the disc's own text");
            }
            Cached::TimedOut => {
                options.musicbrainz = false;
                ctx.message(0.0, "The MusicBrainz lookup took too long; using the disc's own text");
            }
        }
    }
    options
}

/// The deepest folder that holds all the files: the album folder, or the one above it when both
/// areas were copied.
pub fn common_folder<'a>(mut files: impl Iterator<Item = &'a Path>) -> Option<PathBuf> {
    let mut folder = files.next()?.parent()?.to_path_buf();
    for f in files {
        while !f.starts_with(&folder) {
            if !folder.pop() {
                return None;
            }
        }
    }
    Some(folder)
}

/// The files a copy would write, with the same names (and the same lookup) as the copy.
pub fn plan(source: &dyn DiscSource, a: &CopyArgs, ctx: &Ctx) -> Result<Vec<PathBuf>, EngineError> {
    let options = options_for(a, ctx, true);
    let report = with_token(ctx, |token| sacd_copy(source, &options, token, &mut |_| {})).map_err(map_err)?;
    Ok(report.planned.into_iter().map(|p| p.path).collect())
}

pub fn copy(source: &dyn DiscSource, a: &CopyArgs, network: bool, ctx: &Ctx) -> Result<EngineOutput, EngineError> {
    ensure_dir(a.out_dir)?;
    let options = options_for(a, ctx, false);
    let lookup = options.musicbrainz;
    let base = if network { 50.0 } else { 0.0 };
    // where the bar is: a status message keeps it there
    let mut at = 0.0_f64;
    let mut handler = |e: Event| match e {
        Event::Network {
            stage,
            done_sectors,
            total_sectors,
        } => {
            at = if total_sectors == 0 {
                0.0
            } else {
                done_sectors as f64 / total_sectors as f64 * base
            };
            ctx.progress(at, &format!("PS3: {stage}"));
        }
        Event::TrackStart { index, count, path, .. } => {
            let name = Path::new(&path)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or(path);
            at = at.max(base); // the network copy is over
            ctx.message(at, &format!("Track {} of {}: {}", index, count, name));
        }
        Event::Progress { percent, message, .. } => {
            at = base + percent * (100.0 - base) / 100.0;
            ctx.progress(at, &message);
        }
        Event::Warning { message } | Event::Note { message } => ctx.message(at, &message),
        _ => {}
    };
    if lookup && !network {
        // no lookup was started at load time: it comes before the first track, so say so
        ctx.message(0.0, "Looking up names and cover art on MusicBrainz…");
    }
    let report = with_token(ctx, |token| sacd_copy(source, &options, token, &mut handler)).map_err(|e| {
        // a cancel can surface as a broken connection; the job's own flag says what happened
        if ctx.is_cancelled() {
            EngineError::Cancelled
        } else {
            map_err(e)
        }
    })?;
    let folder = common_folder(report.planned.iter().map(|p| p.path.as_path()))
        .unwrap_or_else(|| a.out_dir.to_path_buf())
        .display()
        .to_string();
    let summary = Summary {
        written: report.files.len().saturating_sub(report.replaced),
        skipped: report.skipped,
        replaced: report.replaced,
        failed: report.failed,
        folder,
    };
    if report.failed > 0 {
        return Err(EngineError::failed(format!(
            "{}; see the folder for what was written",
            summary.text()
        )));
    }
    ctx.progress(100.0, &summary.text());
    let mut detail = format!("{} file(s) from {}: {}", report.files.len(), source.label(), summary.text());
    if !report.gaps.is_empty() {
        detail.push_str(&format!(", {} damaged span(s)", report.gaps.len()));
    }
    Ok(EngineOutput {
        outputs: report.files,
        detail,
        data: serde_json::to_value(&summary).ok(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dsd_toolbox_sacd::ps3::sim::{SimOptions, Simulator};
    use dsd_toolbox_sacd::source::open_disc;
    use dsd_toolbox_sacd::{IsoSource, Prefetched, PrefetchedArea, Ps3Source};
    use std::sync::{Arc, Mutex};

    #[test]
    fn ps3_copy_with_a_finished_lookup_never_moves_the_bar_back() {
        let iso = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/full-text.iso");
        let opened = IsoSource(iso.clone())
            .open(
                Want::Toc,
                &mut SrcCtx {
                    cancel: &CancelToken::new(),
                    events: &mut |_| {},
                    workdir: &std::env::temp_dir(),
                },
            )
            .unwrap();
        let disc = open_disc(&opened.image).unwrap();
        let areas = &disc.toc().areas;
        let mut o = SimOptions::new(iso);
        o.bind = "127.0.0.1:0".parse().unwrap();
        o.areas = areas
            .iter()
            .map(|a| (i64::from(a.audio_start_lsn), i64::from(a.audio_end_lsn)))
            .collect();
        let mut sim = Simulator::start(o).unwrap();
        let (host, port) = (sim.address.ip().to_string(), sim.address.port());

        let key = lookup::key_ps3(&host, port);
        lookup::put_finished(
            &key,
            Prefetched {
                areas: areas
                    .iter()
                    .map(|a| PrefetchedArea {
                        slot: a.slot,
                        matched: None,
                        cover: None,
                        failed: false,
                        messages: vec![(false, "a note of the lookup".into())],
                    })
                    .collect(),
            },
        );
        let seen = Arc::new(Mutex::new(Vec::<(f64, String)>::new()));
        let sink = Arc::clone(&seen);
        let ctx = Ctx::new(Arc::new(AtomicBool::new(false)), move |pct, msg| {
            sink.lock().unwrap().push((pct, msg.to_string()));
        });
        let dir = tempfile::tempdir().unwrap();
        let args = CopyArgs {
            out_dir: dir.path(),
            area: None,
            tracks: &[],
            container: DsdContainer::Dsf,
            lookup: true,
            existing: Existing::default(),
            key: &key,
        };
        let out = copy(&Ps3Source::new(&host, port), &args, true, &ctx).unwrap();
        sim.stop();
        lookup::cancel(&key);
        assert_eq!(out.outputs.len(), 3);

        let seen = seen.lock().unwrap();
        assert_eq!(seen[0], (0.0, "Copying…".to_string()), "{seen:?}");
        assert!(seen.windows(2).all(|w| w[0].0 <= w[1].0), "the bar went back: {seen:?}");
        // the message of a later track keeps what the tracks before it reached
        let tracks: Vec<f64> = seen.iter().filter(|(_, m)| m.starts_with("Track ")).map(|(p, _)| *p).collect();
        assert!(tracks[0] >= 50.0 && tracks.iter().any(|p| *p > 50.0), "{seen:?}");
        // `TrackStart` counts from 1
        assert!(!seen.iter().any(|(_, m)| m.starts_with("Track 4 of 3")), "{seen:?}");
        assert_eq!(seen.last().unwrap().0, 100.0);
    }

    #[test]
    fn the_folder_of_two_areas_is_the_one_above_both() {
        let of = |v: &[&str]| common_folder(v.iter().map(Path::new)).map(|p| p.display().to_string());
        assert_eq!(of(&["o/A/X [SACD]/01.dsf", "o/A/X [SACD]/02.dsf"]).as_deref(), Some("o/A/X [SACD]"));
        assert_eq!(of(&["o/A/X [SACD]/01.dsf", "o/A/X [SACD 5.1]/01.dsf"]).as_deref(), Some("o/A"));
        assert_eq!(of(&[]), None);
    }
}
