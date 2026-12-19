//! Copying a disc to files: plan the names and tags, lay out each file with scarletbook,
//! stream the audio into it, report progress, honour cancel, report gaps.
//!
//! What pysacd's `convert` does for DSF, plus DSDIFF (DSD, or the DST frames kept) as
//! `pysacd-extract -p` writes it.

use crate::error::{Error, Result};
use crate::event::{Event, Gap};
use crate::id3;
use crate::info::area_name;
use crate::musicbrainz::{self, Client, Fetch, Live};
use crate::naming::{self, NamingOptions};
use crate::ps3::CancelToken;
use crate::sbcompat;
use crate::source::{open_disc, Ctx, DiscSource, Image, Opened, Salvage, SbDisc, Want};
use crate::tags::{base_tags, Tags};
use crate::text::for_terminal;
use scarletbook::audio::{AudioFrame, FrameStatus, TrackAudio};
use scarletbook::output::{
    ArtistTitleSource, CallerChunk, Comment, CommentKind, DsdiffDeparture, DstIndexOffset, DstLengths, Format, InvalidDst, Layout,
    LocalChunk, Marker, MarkerKind, Markers, OutputOptions, PositionSource, SourceTrack,
};
use scarletbook::toc::{Area, Toc, Track};
use scarletbook::{CursorOptions, FrameSpan, IndexOptions, SeekPolicy, Slot, Speculation, SpeculativeOptions, TrackAudioCursor};
use std::borrow::Cow;
use std::collections::{HashSet, VecDeque};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The file format of the copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Container {
    /// Sony DSF with an ID3 tag; DST is decoded to DSD.
    #[default]
    Dsf,
    /// Philips DSDIFF holding DSD; DST is decoded to DSD.
    Dff,
    /// DSDIFF keeping the DST frames as stored (an area that is plain DSD gives `Dff`).
    DffDst,
}

impl Container {
    pub fn extension(self) -> &'static str {
        match self {
            Container::Dsf => "dsf",
            Container::Dff | Container::DffDst => "dff",
        }
    }
    pub fn parse(s: &str) -> Option<Container> {
        match s {
            "dsf" => Some(Container::Dsf),
            "dff" => Some(Container::Dff),
            "dff-dst" => Some(Container::DffDst),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Areas {
    #[default]
    Stereo,
    Multichannel,
    Both,
}

impl Areas {
    pub fn parse(s: &str) -> Option<Areas> {
        match s {
            "stereo" => Some(Areas::Stereo),
            "multichannel" => Some(Areas::Multichannel),
            "both" => Some(Areas::Both),
            _ => None,
        }
    }
    fn want(self) -> Want {
        match self {
            Areas::Stereo => Want::Stereo,
            Areas::Multichannel => Want::Multichannel,
            Areas::Both => Want::Both,
        }
    }
}

/// Everything a copy is asked to do. The defaults are pysacd's.
#[derive(Clone, Debug)]
pub struct Options {
    pub container: Container,
    pub output_dir: PathBuf,
    pub dir_template: String,
    pub file_template: String,
    pub stereo_edition: String,
    pub multichannel_edition: String,
    pub areas: Areas,
    /// Track numbers; empty means all.
    pub tracks: Vec<u32>,
    /// `Some((n, m))`: this is disc n of an m-disc set.
    pub disc: Option<(u32, u32)>,
    /// Include the pauses between tracks (default: trimmed).
    pub pauses: bool,
    /// Write tracks even when most of their audio is missing, as silence.
    pub allow_silence: bool,
    /// Write what a damaged image still holds, gaps as filler, and report each gap.
    pub salvage: bool,
    pub overwrite: bool,
    pub portable_names: bool,
    /// ID3 version for DSF: 3 or 4.
    pub id3_version: u8,
    /// Plan only: report the paths and write nothing.
    pub dry_run: bool,
    /// Value of the ENCODER tag.
    pub encoder: String,
    /// Where a network source keeps its temporary copy (default: the output directory).
    pub workdir: Option<PathBuf>,
    /// Read the area up to a track far into it, never start provisionally (pysacd's `--exact`).
    /// By default such a track starts at a position found by a search, which is exact on a
    /// well-formed disc and is checked in the background; a refuted start is reported.
    pub exact: bool,
    /// How far (in sectors) the exact start must lie before the track for a provisional start to
    /// be used. `None`: scarletbook's default, 2048 (4 MiB). Tests set 0.
    pub seek_min_gap: Option<u64>,
    /// Look the disc up on MusicBrainz (by barcode, then catalogue number) and take names and
    /// tags from the release it matches. Off by default in the library; the CLI turns it on, as
    /// pysacd does.
    pub musicbrainz: bool,
    /// Use this release (an MBID) instead of searching.
    pub mb_release: Option<String>,
    /// Search by title and artist when the barcode and catalogue number find nothing.
    pub mb_text_search: bool,
    /// Embed the front cover from the Cover Art Archive.
    pub cover: bool,
    /// Size of the cover: 250, 500, 1200 or full.
    pub cover_size: String,
    /// Name of the cover file saved next to the tracks; empty: none.
    pub cover_file: String,
    /// The network client for MusicBrainz and the Cover Art Archive (default: the live service).
    pub fetch: Option<FetchHandle>,
    /// A lookup made earlier (see [`lookup_areas`]): the copy uses it and asks the service nothing.
    pub prefetched: Option<Arc<Prefetched>>,
    /// A file that is already there is kept and the new one gets ` (2)` (with `overwrite`, the file is
    /// replaced; with neither, it is skipped).
    pub keep_both: bool,
}

/// What a MusicBrainz lookup found for one area.
#[derive(Clone, Debug)]
pub struct PrefetchedArea {
    pub slot: Slot,
    pub matched: Option<musicbrainz::Match>,
    pub cover: Option<musicbrainz::Picture>,
    /// The lookup failed (the service was busy, no network), as opposed to finding nothing.
    pub failed: bool,
    /// The lookup's notes and warnings (`true`: a warning), in order, for the copy to report.
    pub messages: Vec<(bool, String)>,
}

/// The lookups of a disc, one per area.
#[derive(Clone, Debug, Default)]
pub struct Prefetched {
    pub areas: Vec<PrefetchedArea>,
}

impl Prefetched {
    pub fn area(&self, slot: Slot) -> Option<&PrefetchedArea> {
        self.areas.iter().find(|a| a.slot == slot)
    }
}

/// A [`Fetch`] to use instead of the live service (tests, recordings).
#[derive(Clone)]
pub struct FetchHandle(pub Arc<dyn Fetch>);

impl std::fmt::Debug for FetchHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FetchHandle")
    }
}

impl Default for Options {
    fn default() -> Self {
        Options {
            container: Container::Dsf,
            output_dir: PathBuf::from("."),
            dir_template: "{albumartist}/{album} [{edition}]".into(),
            file_template: "{disc_prefix}{tracknumber:02d} - {title}".into(),
            stereo_edition: "SACD".into(),
            multichannel_edition: "SACD {layout}".into(),
            areas: Areas::Stereo,
            tracks: Vec::new(),
            disc: None,
            pauses: false,
            allow_silence: false,
            salvage: false,
            overwrite: false,
            portable_names: false,
            id3_version: 3,
            dry_run: false,
            encoder: format!("dsd-toolbox-sacd {}", env!("CARGO_PKG_VERSION")),
            workdir: None,
            exact: false,
            seek_min_gap: None,
            musicbrainz: false,
            mb_release: None,
            mb_text_search: false,
            cover: true,
            cover_size: "1200".into(),
            cover_file: "cover.jpg".into(),
            fetch: None,
            prefetched: None,
            keep_both: false,
        }
    }
}

/// One file of a plan.
#[derive(Clone, Debug)]
pub struct Planned {
    pub area: &'static str,
    pub number: u32,
    pub frames: u32,
    pub path: PathBuf,
}

/// The result of a copy.
#[derive(Debug, Default)]
pub struct Report {
    /// The files planned (also with `dry_run`).
    pub planned: Vec<Planned>,
    /// The files written.
    pub files: Vec<PathBuf>,
    pub gaps: Vec<Gap>,
    pub failed: usize,
    pub skipped: usize,
    /// Of `skipped`, the files that were already there.
    pub skipped_existing: usize,
    /// Of `files`, the ones that replaced a file that was there.
    pub replaced: usize,
    /// Tracks that started provisionally.
    pub provisional: bool,
    /// Set when a provisional start turned out wrong on this image: frames before this one may
    /// differ from an exact read (run again with `exact`).
    pub refuted_from: Option<u32>,
}

impl Report {
    /// pysacd's exit status: 0, 1 if any file failed, 3 if converted with damage.
    pub fn exit_code(&self) -> i32 {
        if self.failed > 0 || self.refuted_from.is_some() {
            1
        } else if !self.gaps.is_empty() {
            3
        } else {
            0
        }
    }
}

const SILENCE_FLOOR: u64 = 10 * 75;
const BUFFER: usize = 4 << 20;
const MAX_FRAMES_PER_SECTOR: u64 = 7;

fn slot_of(a: &Area) -> Slot {
    a.slot
}

fn dsf_channel_type(channels: u8) -> Option<u32> {
    match channels {
        1 => Some(1),
        2 => Some(2),
        3 => Some(3),
        4 => Some(5),
        5 => Some(6),
        6 => Some(7),
        _ => None,
    }
}

/// The frame range of a track: trimmed, or with its pauses (up to the next track).
pub fn track_range(area: &Area, i: usize, trimming: bool) -> (u32, u32) {
    let t = &area.tracks[i];
    let own = (t.start_frame, t.start_frame + t.duration_frames);
    if trimming {
        return own;
    }
    let start = if i > 0 { t.start_frame } else { 0 };
    let end = area.tracks.get(i + 1).map_or(area.playtime_frames(), |n| n.start_frame);
    (start, end.max(own.1))
}

struct Item {
    slot: Slot,
    area_name: &'static str,
    track: u32,
    index: usize,
    tags: Tags,
    path: PathBuf,
    first: u32,
    end: u32,
}

// ------------------------------------------------------------------ colliding discs (#4)

const AUDIO_SUFFIXES: [&str; 4] = [".dsf", ".dff", ".flac", ".wav"];

fn read_tags(path: &Path) -> Tags {
    let ext = path.extension().map(|e| e.to_ascii_lowercase());
    let tag = match ext.as_deref().and_then(|e| e.to_str()) {
        Some("dsf") => id3::read_dsf_tag(path),
        Some("dff") => id3::read_dff_tag(path),
        _ => return Tags::default(),
    };
    tag.map(|b| id3::read_id3(&b)).unwrap_or_default()
}

fn first_trim(t: &Tags, k: &str) -> String {
    t.first(k).trim().to_string()
}

/// True if two tag sets belong in one directory, false if they are different discs, `None`
/// if there is no way to tell.
fn same_disc_or_set(a: &Tags, b: &Tags) -> Option<bool> {
    let (ma, mb) = (first_trim(a, "MUSICBRAINZ_ALBUMID"), first_trim(b, "MUSICBRAINZ_ALBUMID"));
    if !ma.is_empty() && !mb.is_empty() {
        return Some(ma == mb);
    }
    let (ta, tb) = (first_trim(a, "DISCTOTAL"), first_trim(b, "DISCTOTAL"));
    let num = |s: &str| (!s.is_empty() && s.chars().all(|c| c.is_ascii_digit())).then(|| s.parse::<u64>().unwrap_or(0));
    if let (Some(na), Some(nb)) = (num(&ta), num(&tb)) {
        if na > 1
            && nb > 1
            && first_trim(a, "DISCNUMBER") != first_trim(b, "DISCNUMBER")
            && first_trim(a, "ALBUM") == first_trim(b, "ALBUM")
            && first_trim(a, "ALBUMARTIST") == first_trim(b, "ALBUMARTIST")
        {
            return Some(true);
        }
    }
    for k in ["CATALOGNUMBER", "BARCODE"] {
        let (x, y) = (first_trim(a, k), first_trim(b, k));
        if !x.is_empty() && !y.is_empty() {
            return Some(x == y);
        }
    }
    None
}

fn disc_label(t: &Tags) -> String {
    let c = first_trim(t, "CATALOGNUMBER");
    if c.is_empty() {
        first_trim(t, "BARCODE")
    } else {
        c
    }
}

fn labelled(name: &str, label: &str, portable: bool) -> String {
    let tail = format!(
        " [{}]",
        naming::cut(&naming::clean_component(label, portable), naming::LABEL_MAX_BYTES).trim()
    );
    let head = naming::cut(name, naming::NAME_MAX_BYTES - tail.len());
    format!("{}{tail}", naming::clean_component(head.trim_end_matches([' ', '.']), portable))
}

fn tags_in(dir: &Path) -> Vec<Tags> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            !n.starts_with('.') && AUDIO_SUFFIXES.iter().any(|s| n.ends_with(s))
        })
        .collect();
    files.sort();
    files.iter().map(|f| read_tags(f)).collect()
}

fn holds_other_disc(d: &Path, tags: &Tags) -> bool {
    d.is_dir() && tags_in(d).iter().any(|o| !o.is_empty() && same_disc_or_set(o, tags) == Some(false))
}

/// If a target directory already holds tracks of a different disc, the disc goes to
/// `<dir> [<catalogue number>]` instead (a warning says so).
fn avoid_other_discs(plan: &mut [Item], portable: bool, warn: &mut dyn FnMut(String)) -> Result<()> {
    let Some(tags) = plan.first().map(|i| i.tags.clone()) else {
        return Ok(());
    };
    let mut dirs: Vec<PathBuf> = plan.iter().filter_map(|i| i.path.parent().map(Path::to_path_buf)).collect();
    dirs.sort();
    dirs.dedup();
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    for d in dirs {
        if !d.is_dir() {
            continue;
        }
        let others = tags_in(&d);
        let verdicts: Vec<Option<bool>> = others
            .iter()
            .filter(|o| !o.is_empty())
            .map(|o| same_disc_or_set(o, &tags))
            .collect();
        if !verdicts.contains(&Some(false)) {
            if verdicts.contains(&None) {
                warn(format!(
                    "{} holds tracks without catalogue, barcode or MusicBrainz tags; can't tell whether they are this disc",
                    for_terminal(&d.display().to_string())
                ));
            }
            continue;
        }
        let label = disc_label(&tags);
        if label.is_empty() {
            return Err(Error::Refused(format!("{} already holds a different disc, and this disc has no catalogue number or barcode to tell them apart; use --dir-template or --disc", d.display())));
        }
        let name = d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let target = d.with_file_name(labelled(&name, &label, portable));
        if naming::name_key(&target) == naming::name_key(&d) || holds_other_disc(&target, &tags) {
            return Err(Error::Refused(format!("{} already holds a different disc, and no separate folder can be named for this one ({label}); use --dir-template or another output folder", d.display())));
        }
        let clash: Vec<String> = {
            let mut c: Vec<String> = others
                .iter()
                .filter(|o| !o.is_empty() && same_disc_or_set(o, &tags) == Some(false))
                .map(|o| Some(disc_label(o)).filter(|l| !l.is_empty()).unwrap_or_else(|| "?".into()))
                .collect();
            c.sort();
            c.dedup();
            c
        };
        warn(format!(
            "{} already holds a different disc ({}); writing this disc ({label}) to {}",
            for_terminal(&d.display().to_string()),
            for_terminal(&clash.join(", ")),
            for_terminal(&target.display().to_string())
        ));
        moved.push((d, target));
    }
    for item in plan.iter_mut() {
        if let Some((_, to)) = item.path.parent().and_then(|p| moved.iter().find(|(from, _)| from == p)) {
            let name = item.path.file_name().map(PathBuf::from).unwrap_or_default();
            item.path = to.join(name);
        }
    }
    Ok(())
}

fn inside(root: &Path, p: &Path) -> bool {
    p.starts_with(root) && !p.components().any(|c| matches!(c, std::path::Component::ParentDir))
}

// ------------------------------------------------------------------ the audio window

fn bad_kind(s: FrameStatus) -> Option<&'static str> {
    match s {
        FrameStatus::Missing => Some("missing"),
        FrameStatus::Invalid(_) => Some("invalid"),
        FrameStatus::Lost => Some("unreadable"),
        _ => None,
    }
}

#[derive(Default, Clone)]
struct Stats {
    audio: u64,
    missing: u32,
    invalid: u32,
    runs: Vec<(u32, u32, &'static str)>,
}

impl Stats {
    fn silence(&self) -> u64 {
        u64::from(self.missing) + u64::from(self.invalid)
    }
}

struct Window<'a, R> {
    frames: TrackAudio<'a, R>,
    kept: VecDeque<AudioFrame>,
    stats: Stats,
}

impl<R: Read + Seek> PositionSource for Window<'_, R> {
    fn content(&mut self, t: u32) -> std::result::Result<Cow<'_, [u8]>, scarletbook::Error> {
        while self.kept.back().is_none_or(|f| f.number < t) {
            let frame = self.frames.next().ok_or(scarletbook::Error::InvalidArgument("past the range"))??;
            match bad_kind(frame.status) {
                Some(kind) => {
                    if kind == "invalid" {
                        self.stats.invalid += 1;
                    } else {
                        self.stats.missing += 1;
                    }
                    match self.stats.runs.last_mut() {
                        Some(r) if r.1 == frame.number && r.2 == kind => r.1 = frame.number + 1,
                        _ => self.stats.runs.push((frame.number, frame.number + 1, kind)),
                    }
                }
                None => self.stats.audio += 1,
            }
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

// ------------------------------------------------------------------ layouts

fn dsf_layout(disc: &SbDisc, area: &Area, first: u32, end: u32, tag: Vec<u8>) -> std::result::Result<Layout, scarletbook::Error> {
    let mut o = OutputOptions::new().with_dsf_unspecified_channel_type(dsf_channel_type(area.channel_count));
    o = o.with_tags(scarletbook::output::Tags::Raw(tag));
    disc.output_layout(slot_of(area), first, end, Format::Dsf, &o)
}

fn now_parts() -> (u16, u8, u8, u8, u8) {
    use chrono::{Datelike, Local, Timelike};
    let n = Local::now();
    (n.year() as u16, n.month() as u8, n.day() as u8, n.hour() as u8, n.minute() as u8)
}

/// DSDIFF options as `pysacd-extract -p` sets them (sacd_extract's file).
#[allow(clippy::too_many_arguments)]
fn dsdiff_options(
    toc: &Toc,
    area: &Area,
    track_idx: usize,
    first: u32,
    end: u32,
    id3_tag: Vec<u8>,
    machine: &str,
    dst: bool,
) -> OutputOptions {
    let t = &area.tracks[track_idx];
    let title = toc
        .master
        .text
        .disc_title
        .as_deref()
        .or(toc.master.text.album_title.as_deref())
        .unwrap_or("Unknown");
    let d = toc.master.date;
    let mut c1 = Comment::new(CommentKind::FileHistory(0), &format!("Material ripped from SACD: {title}"));
    c1.year = d.year;
    c1.month = d.month;
    c1.day = d.day;
    let (y, mo, da, h, mi) = now_parts();
    let mut c2 = Comment::new(CommentKind::FileHistory(2), machine);
    // sacd_extract counts the month from 0
    (c2.year, c2.month, c2.day, c2.hour, c2.minutes) = (y, mo.saturating_sub(1), da, h, mi);
    let marker = Marker::new((first + t.duration_frames).min(end), MarkerKind::Index);
    let mut chunk = id3_tag;
    if chunk.len() & 1 == 1 {
        chunk.push(0);
    }
    let order = if dst {
        vec![
            LocalChunk::Property,
            LocalChunk::SoundData,
            LocalChunk::DstIndex,
            LocalChunk::EditedMasterInfo,
            LocalChunk::Comments,
        ]
    } else {
        vec![
            LocalChunk::Property,
            LocalChunk::SoundData,
            LocalChunk::EditedMasterInfo,
            LocalChunk::Comments,
        ]
    };
    OutputOptions::new()
        .with_dsdiff_edited_master_info(true)
        .with_dsdiff_artist_title(Some(true))
        .with_dsdiff_text_pad_counted(true)
        .with_dsdiff_unspecified_loudspeaker_configuration(true)
        .with_dsdiff_dst_index_offset(DstIndexOffset::FrameData)
        .with_dsdiff_departures([DsdiffDeparture::D1, DsdiffDeparture::D2])
        .with_source_track(SourceTrack::Track(u8::try_from(track_idx + 1).unwrap_or(0)))
        .with_dsdiff_edited_master_id_written(false)
        .with_dsdiff_artist_title_source(ArtistTitleSource::TrackThenAlbum)
        .with_dsdiff_local_order(order)
        .with_dsdiff_comments(vec![c1, c2])
        .with_dsdiff_markers(Markers::Custom(vec![marker]))
        .with_dsdiff_caller_chunks(vec![CallerChunk::new(*b"ID3 ", chunk).expect("ID3 is not a reserved chunk id")])
}

// ------------------------------------------------------------------ the run

/// The background check of provisional starts: clones of the disc build each area's seek index from
/// its first sector, which settles whether the start was exact. Stops when the run ends.
#[derive(Default)]
struct Verifier {
    stop: Arc<AtomicBool>,
    threads: std::sync::Mutex<Vec<std::thread::JoinHandle<()>>>,
}

const VERIFY_STEP: u64 = 8192;

impl Verifier {
    fn start(&self, mut clone: SbDisc, slot: Slot) {
        let stop = Arc::clone(&self.stop);
        let h = std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                match clone.verify_speculation(slot, VERIFY_STEP) {
                    Ok(false) => {}
                    _ => break,
                }
            }
        });
        self.threads.lock().unwrap().push(h);
    }

    fn finish(&self) {
        self.stop.store(true, Ordering::Relaxed);
        for h in self.threads.lock().unwrap().drain(..) {
            let _ = h.join();
        }
    }
}

impl Drop for Verifier {
    fn drop(&mut self) {
        self.finish();
    }
}

/// The ISRC fields of `area` as stored (see [`sbcompat::stored_isrcs`]); none when the area TOC
/// cannot be read.
fn read_stored_isrcs(image: &Image, area: &Area) -> Vec<Option<Vec<u8>>> {
    const SECTOR: u64 = 2048;
    let list: Vec<bool> = area.tracks.iter().map(|t| t.genre.is_some()).collect();
    if !list.iter().any(|&b| b) {
        return vec![None; list.len()];
    }
    let mut data = vec![0u8; usize::from(area.toc_sectors).min(256) * SECTOR as usize];
    let mut got = 0;
    while got < data.len() {
        match image.read_at(u64::from(area.toc_lsn) * SECTOR + got as u64, &mut data[got..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => got += n,
        }
    }
    data.truncate(got);
    sbcompat::stored_isrcs(&data, &list)
}

fn stored_isrc(stored: &[(Slot, Vec<Option<Vec<u8>>>)], slot: Slot, index: usize) -> Option<&[u8]> {
    stored.iter().find(|(s, _)| *s == slot)?.1.get(index)?.as_deref()
}

/// The cover of the area from `slot`, if the copy embeds it.
fn cover_of(covers: &[(Slot, musicbrainz::Picture)], slot: Slot, o: &Options) -> Option<id3::Picture> {
    if !o.cover {
        return None;
    }
    covers.iter().find(|(s, _)| *s == slot).map(|(_, p)| id3::Picture {
        mime: p.mime.to_string(),
        data: p.data.clone(),
    })
}

/// Writes the cover next to the tracks unless the file is there already.
fn write_cover(path: &Path, data: &[u8]) {
    if path.exists() {
        return;
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
        let _ = f.write_all(data);
    }
}

/// The MusicBrainz release for `area`, and its cover when asked for (not when only planning).
fn lookup(
    client: &Client<'_>,
    toc: &Toc,
    area: &Area,
    o: &Options,
    on: &mut dyn FnMut(Event),
    covers: &mut Vec<(Slot, musicbrainz::Picture)>,
    failed: &mut bool,
) -> Option<musicbrainz::Match> {
    let disc = musicbrainz::disc_view(toc);
    let view = musicbrainz::area_view(area);
    let found = match client.find_release(&disc, &view, o.mb_release.as_deref(), o.mb_text_search, 3.0) {
        Ok(m) => m,
        Err(e) => {
            *failed = true;
            on(Event::Warning {
                message: format!("MusicBrainz lookup failed: {}", for_terminal(&e.to_string())),
            });
            None
        }
    };
    let Some(m) = found else {
        on(Event::Note {
            message: "MusicBrainz: no confident match; using SACD text".into(),
        });
        return None;
    };
    on(Event::Note {
        message: for_terminal(&format!(
            "MusicBrainz: {} \u{2014} {} ({}, {}) https://musicbrainz.org/release/{}  [{}, mean \u{394} {:.2}s, ISRC {}/{}]",
            m.release.title.as_deref().unwrap_or("?"),
            musicbrainz::credit_name(&m.release.credits),
            m.release.date.as_deref().unwrap_or("?"),
            m.medium.format.as_deref().unwrap_or("None"),
            m.release.id,
            m.method,
            m.score,
            m.isrc_hits,
            area.tracks.len()
        )),
    });
    for w in &m.warnings {
        on(Event::Warning { message: for_terminal(w) });
    }
    if (o.cover || !o.cover_file.is_empty()) && !o.dry_run {
        match client.fetch_cover(&m.release, &o.cover_size) {
            Ok(Some((data, mime))) => covers.push((area.slot, musicbrainz::Picture { data, mime })),
            Ok(None) => on(Event::Note {
                message: "no cover art in the Cover Art Archive".into(),
            }),
            Err(e) => on(Event::Warning {
                message: format!("cover art: {}", for_terminal(&e.to_string())),
            }),
        }
    }
    Some(m)
}

fn emit(on: &mut dyn FnMut(Event), e: Event) {
    on(e)
}

/// Looks the disc up on MusicBrainz (and fetches the cover) for every area `o.areas` selects, from the
/// table of contents only. The result goes to `Options::prefetched`. `on` gets the notes and warnings.
pub fn lookup_areas(src: &dyn DiscSource, o: &Options, cancel: &CancelToken, on_event: &mut dyn FnMut(Event)) -> Result<Prefetched> {
    let workdir = o.workdir.clone().unwrap_or_else(std::env::temp_dir);
    let opened: Opened = {
        let mut ctx = Ctx {
            cancel,
            events: on_event,
            workdir: &workdir,
        };
        src.open(Want::Toc, &mut ctx)?
    };
    let disc = open_disc(&opened.image)?;
    let toc = disc.toc().clone();
    let live = Live::new();
    let handle: Option<Arc<dyn Fetch>> = o.fetch.as_ref().map(|h| Arc::clone(&h.0));
    let mut out = Prefetched::default();
    for area in toc.areas.iter().filter(|a| match o.areas {
        Areas::Stereo => a.slot == Slot::TwoChannel,
        Areas::Multichannel => a.slot != Slot::TwoChannel,
        Areas::Both => true,
    }) {
        let mut covers = Vec::new();
        let mut failed = false;
        let mut messages: Vec<(bool, String)> = Vec::new();
        let matched = lookup(
            &Client::new(handle.as_deref().unwrap_or(&live)),
            &toc,
            area,
            o,
            &mut |e| match e {
                Event::Warning { message } => messages.push((true, message)),
                Event::Note { message } => messages.push((false, message)),
                _ => {}
            },
            &mut covers,
            &mut failed,
        );
        out.areas.push(PrefetchedArea {
            slot: area.slot,
            matched,
            cover: covers.pop().map(|(_, p)| p),
            failed,
            messages,
        });
    }
    Ok(out)
}

/// Copies the disc `src` to files as `o` says. Events report progress; `cancel` stops it at the
/// next chunk of audio, removing the partial file.
// DEDUP: crates/core/src/engine/iso.rs also extracts SACD tracks to DSF and DSDIFF with
// scarletbook::output (layout, cursor, frame loop); this is the fuller copy (names, tags, DST kept,
// salvage, provisional start, PS3 source). The core's ISO extraction should call this crate.
pub fn copy(src: &dyn DiscSource, o: &Options, cancel: &CancelToken, on_event: &mut dyn FnMut(Event)) -> Result<Report> {
    if let Some((n, m)) = o.disc {
        if !(1 <= n && n <= m) {
            return Err(Error::Refused(format!("--disc must be N/M with 1 <= N <= M, got {n}/{m}")));
        }
    }
    if !matches!(o.id3_version, 3 | 4) {
        return Err(Error::Refused("the ID3 version is 3 or 4".into()));
    }
    let workdir = o.workdir.clone().unwrap_or_else(|| o.output_dir.clone());
    let want = if o.dry_run { Want::Toc } else { o.areas.want() };
    let opened: Opened = {
        let mut ctx = Ctx {
            cancel,
            events: on_event,
            workdir: &workdir,
        };
        src.open(want, &mut ctx)?
    };
    let image: Image = if o.salvage {
        Arc::new(Salvage(Arc::clone(&opened.image)))
    } else {
        Arc::clone(&opened.image)
    };
    let mut disc = open_disc(&image)?;
    let toc = disc.toc().clone();
    for w in disc.warnings() {
        emit(on_event, Event::Warning { message: format!("{w:?}") });
    }
    let mut report = Report::default();
    let areas: Vec<&Area> = toc
        .areas
        .iter()
        .filter(|a| match o.areas {
            Areas::Stereo => a.slot == Slot::TwoChannel,
            Areas::Multichannel => a.slot != Slot::TwoChannel,
            Areas::Both => true,
        })
        .collect();
    if areas.is_empty() {
        return Err(Error::Disc(format!(
            "disc has no {} area",
            match o.areas {
                Areas::Stereo => "stereo",
                Areas::Multichannel => "multichannel",
                Areas::Both => "audio",
            }
        )));
    }
    let nopt = NamingOptions {
        stereo_edition: &o.stereo_edition,
        multichannel_edition: &o.multichannel_edition,
        format: o.container.extension(),
    };
    let mut seen: HashSet<String> = HashSet::new();
    let mut work: Vec<(Vec<Item>, &Area)> = Vec::new();
    let live = Live::new();
    let handle: Option<Arc<dyn Fetch>> = o.fetch.as_ref().map(|h| Arc::clone(&h.0));
    let mut covers: Vec<(Slot, musicbrainz::Picture)> = Vec::new();
    for area in &areas {
        let aname = area_name(area.slot);
        let matched = if let Some(p) = o.prefetched.as_ref().and_then(|p| p.area(area.slot)) {
            for (warn, message) in &p.messages {
                let message = message.clone();
                emit(
                    on_event,
                    if *warn {
                        Event::Warning { message }
                    } else {
                        Event::Note { message }
                    },
                );
            }
            if let Some(c) = &p.cover {
                covers.push((area.slot, c.clone()));
            }
            p.matched.clone()
        } else if o.musicbrainz {
            lookup(
                &Client::new(handle.as_deref().unwrap_or(&live)),
                &toc,
                area,
                o,
                &mut |e| emit(on_event, e),
                &mut covers,
                &mut false,
            )
        } else {
            None
        };
        if matched.is_none() && crate::tags::album_and_artist(&toc, area).2 {
            emit(
                on_event,
                Event::Note {
                    message: "disc text has album and artist swapped; corrected".into(),
                },
            );
        }
        let wanted: Vec<usize> = (0..area.tracks.len())
            .filter(|&i| o.tracks.is_empty() || o.tracks.contains(&u32::from(area.tracks[i].number)))
            .collect();
        let mut plan: Vec<Item> = Vec::new();
        for i in wanted {
            let t: &Track = &area.tracks[i];
            if t.duration_frames == 0 {
                emit(
                    on_event,
                    Event::Skipped {
                        number: u32::from(t.number),
                        path: String::new(),
                        reason: "no audio (zero length in the TOC)".into(),
                    },
                );
                report.skipped += 1;
                continue;
            }
            let mut tags = base_tags(&toc, area, t, &o.encoder);
            if let Some(m) = &matched {
                let has_isrc = tags.get("ISRC").is_some();
                musicbrainz::apply_musicbrainz(&mut tags, m, u32::from(t.number), has_isrc);
            }
            if tags.get("ALBUM").is_none() {
                tags.set("ALBUM", vec![opened.name.clone()]);
            }
            if let Some((n, m)) = o.disc {
                tags.set("DISCNUMBER", vec![n.to_string()]);
                tags.set("DISCTOTAL", vec![m.to_string()]);
            }
            let vals = naming::naming_values(&tags, area, &nopt);
            let rel = naming::render(&o.dir_template, &vals, o.portable_names).join(format!(
                "{}.{}",
                naming::render(&o.file_template, &vals, o.portable_names).display(),
                o.container.extension()
            ));
            let (first, end) = track_range(area, i, !o.pauses);
            plan.push(Item {
                slot: area.slot,
                area_name: aname,
                track: u32::from(t.number),
                index: i,
                tags,
                path: o.output_dir.join(rel),
                first,
                end,
            });
        }
        avoid_other_discs(&mut plan, o.portable_names, &mut |m| emit(on_event, Event::Warning { message: m }))?;
        for it in &mut plan {
            it.path = naming::unique_path(&it.path, &mut seen);
            if o.keep_both && !o.overwrite && it.path.exists() {
                it.path = naming::unique_on_disk(&it.path, &mut seen);
            }
            if !inside(&o.output_dir, &it.path) {
                return Err(Error::Refused(format!(
                    "refusing to write outside the output folder: {}",
                    for_terminal(&it.path.display().to_string())
                )));
            }
        }
        let mut dirs: Vec<String> = plan
            .iter()
            .filter_map(|i| i.path.parent().map(|p| p.display().to_string()))
            .collect();
        dirs.sort();
        dirs.dedup();
        emit(
            on_event,
            Event::Plan {
                area: aname.into(),
                tracks: plan.len(),
                dirs,
            },
        );
        for it in &plan {
            report.planned.push(Planned {
                area: it.area_name,
                number: it.track,
                frames: it.end - it.first,
                path: it.path.clone(),
            });
        }
        work.push((plan, area));
    }
    if o.dry_run {
        return Ok(report);
    }

    // Layouts first: the sizes give the total for the progress bar.
    struct Job<'a> {
        item: Item,
        area: &'a Area,
        layout: Layout,
        tmp: PathBuf,
        dst: bool,
        /// A file is there already and this one replaces it.
        replaces: bool,
    }
    // sacd_extract writes each ISRC as stored (spaces kept): read the fields from the area TOCs
    let mut stored: Vec<(Slot, Vec<Option<Vec<u8>>>)> = Vec::new();
    if o.container != Container::Dsf {
        for (_, area) in &work {
            stored.push((area.slot, read_stored_isrcs(&image, area)));
        }
    }
    let mut jobs: Vec<Job> = Vec::new();
    for (plan, area) in work {
        let capacity = {
            let last = u64::from(area.audio_end_lsn).min(toc.sectors.saturating_sub(1));
            (last + 1).saturating_sub(u64::from(area.audio_start_lsn)) * MAX_FRAMES_PER_SECTOR
        };
        for it in plan {
            if o.salvage && u64::from(it.end) > capacity {
                emit(
                    on_event,
                    Event::Skipped {
                        number: it.track,
                        path: it.path.display().to_string(),
                        reason: format!("salvage: its audio lies past what the image holds (at most {capacity} frames)"),
                    },
                );
                report.skipped += 1;
                report.gaps.push(Gap {
                    area: it.area_name.into(),
                    track: it.track,
                    first_frame: it.first,
                    end_frame: it.end,
                    kind: "missing",
                });
                continue;
            }
            if it.path.exists() && !o.overwrite {
                emit(
                    on_event,
                    Event::Skipped {
                        number: it.track,
                        path: it.path.display().to_string(),
                        reason: "exists (--overwrite replaces it)".into(),
                    },
                );
                report.skipped += 1;
                report.skipped_existing += 1;
                continue;
            }
            let is_dst = area.frame_format & 0x0f == 0;
            let want_dst = o.container == Container::DffDst && is_dst;
            if o.container == Container::DffDst && !is_dst {
                emit(
                    on_event,
                    Event::Warning {
                        message: format!("{} area is plain DSD: track {} is written as DSD", it.area_name, it.track),
                    },
                );
            }
            let made = match o.container {
                Container::Dsf => dsf_layout(
                    &disc,
                    area,
                    it.first,
                    it.end,
                    id3::id3_bytes(&it.tags, cover_of(&covers, it.slot, o).as_ref(), o.id3_version),
                ),
                Container::Dff | Container::DffDst => Ok(sbcompat::id3_tag(
                    &toc,
                    area,
                    it.index,
                    4,
                    true,
                    cover_of(&covers, it.slot, o).as_ref(),
                    stored_isrc(&stored, it.slot, it.index),
                ))
                .and_then(|tag| {
                    let opts = dsdiff_options(&toc, area, it.index, it.first, it.end, tag, &o.encoder, want_dst);
                    if want_dst {
                        let lengths = DstLengths::scan(&mut disc, it.slot, it.first, it.end, InvalidDst::Stored)?;
                        disc.output_layout_dst(&lengths, &opts)
                    } else {
                        disc.output_layout(it.slot, it.first, it.end, Format::DsdiffDsd, &opts)
                    }
                }),
            };
            let layout = match made {
                Ok(l) => l,
                Err(e) => {
                    emit(
                        on_event,
                        Event::Warning {
                            message: format!(
                                "track {} not written: {}: {}",
                                it.track,
                                it.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                                for_terminal(&e.to_string())
                            ),
                        },
                    );
                    report.failed += 1;
                    continue;
                }
            };
            let name = it.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let tmp = it.path.with_file_name(format!(".{name}.{}.part", std::process::id()));
            let replaces = it.path.exists();
            jobs.push(Job {
                item: it,
                area,
                layout,
                tmp,
                dst: want_dst,
                replaces,
            });
        }
    }
    let total: u64 = jobs.iter().map(|j| j.layout.size()).sum();
    for j in &jobs {
        if let Some(d) = j.item.path.parent() {
            std::fs::create_dir_all(d)?;
            if let (Some((_, pic)), false) = (covers.iter().find(|(s, _)| *s == j.item.slot), o.cover_file.is_empty()) {
                write_cover(&d.join(&o.cover_file), &pic.data);
            }
        }
    }
    let count = jobs.len();
    // A track far into an area starts provisionally (scarletbook's speculative seek policy: exact
    // on a well-formed disc, without reading the area up to it) unless `exact`. A clone of the disc
    // checks the start in the background while the run reads.
    let mut speculated: Vec<Slot> = Vec::new();
    let verifier = Verifier::default();
    if !o.exact {
        for j in &jobs {
            if j.dst {
                continue;
            }
            let slot = j.item.slot;
            let lo = jobs.iter().filter(|k| k.item.slot == slot).map(|k| k.item.first).min().unwrap_or(0);
            if lo == 0 || speculated.contains(&slot) {
                continue;
            }
            let gap = o.seek_min_gap.unwrap_or_else(|| SpeculativeOptions::default().min_gap_sectors);
            let policy = SeekPolicy::Speculative(SpeculativeOptions::default().with_min_gap_sectors(gap));
            if disc.set_seek_policy(slot, policy).is_ok() {
                if disc.enable_seek_index(slot, IndexOptions::default()).is_ok() {
                    verifier.start(disc.clone(), slot);
                }
                speculated.push(slot);
            }
        }
    }
    let mut done: u64 = 0;
    let mut buf = vec![0u8; BUFFER];
    let mut cursor: Option<TrackAudioCursor> = None;
    let (mut run_audio, mut run_silence) = (0u64, 0u64);
    let tolerant = o.allow_silence || o.salvage;
    let cleanup = |tmps: &[&Path]| {
        for t in tmps {
            let _ = std::fs::remove_file(t);
        }
    };
    for (n, job) in jobs.iter().enumerate() {
        let Job {
            item,
            area,
            layout,
            tmp,
            dst,
            replaces,
        } = job;
        emit(
            on_event,
            Event::TrackStart {
                index: n + 1,
                count,
                number: item.track,
                path: item.path.display().to_string(),
            },
        );
        let fname = item.path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let mut file = std::fs::File::create(tmp)?;
        let mut offset = 0u64;
        let mut stats = Stats::default();
        let result: Result<()> = (|| {
            if *dst {
                while offset < layout.size() {
                    if cancel.is_cancelled() {
                        return Err(Error::Cancelled);
                    }
                    let got = layout.read_at(&mut disc, offset, &mut buf)?;
                    if got == 0 {
                        break;
                    }
                    file.write_all(&buf[..got])?;
                    offset += got as u64;
                    emit(
                        on_event,
                        Event::Progress {
                            done_bytes: done + offset,
                            total_bytes: total,
                            percent: (done + offset) as f64 / total.max(1) as f64 * 100.0,
                            message: format!("Track {} of {count}: {fname}", item.track),
                        },
                    );
                }
                return Ok(());
            }
            let c = match cursor.take() {
                Some(prev) => disc
                    .continue_range_audio(prev, item.slot, item.first, item.end)
                    .or_else(|_| disc.audio_cursor(item.slot, FrameSpan::Range(item.first, item.end), CursorOptions::new())),
                None => disc.audio_cursor(item.slot, FrameSpan::Range(item.first, item.end), CursorOptions::new()),
            }?;
            let mut source = Window {
                frames: disc.read_track_audio(c),
                kept: VecDeque::new(),
                stats: Stats::default(),
            };
            while offset < layout.size() {
                if cancel.is_cancelled() {
                    return Err(Error::Cancelled);
                }
                let filled = layout.fill(offset, &mut buf, &mut source)?;
                if filled == 0 {
                    break;
                }
                file.write_all(&buf[..filled])?;
                offset += filled as u64;
                if !tolerant && run_silence + source.stats.silence() > run_audio + source.stats.audio + SILENCE_FLOOR {
                    return Err(Error::Refused(format!(
                        "track {}: {} frames of silence or filler against {} with audio, more than the {SILENCE_FLOOR} frames allowed beyond the audio; refusing to write more (--salvage or --allow-silence writes them anyway)",
                        item.track,
                        run_silence + source.stats.silence(),
                        run_audio + source.stats.audio
                    )));
                }
                emit(
                    on_event,
                    Event::Progress {
                        done_bytes: done + offset,
                        total_bytes: total,
                        percent: (done + offset) as f64 / total.max(1) as f64 * 100.0,
                        message: format!("Track {} of {count}: {fname}", item.track),
                    },
                );
            }
            stats = source.stats.clone();
            cursor = Some(source.frames.into_cursor());
            Ok(())
        })();
        drop(file);
        match result {
            Ok(()) => {}
            Err(Error::Cancelled) => {
                cleanup(&jobs.iter().map(|j| j.tmp.as_path()).collect::<Vec<_>>());
                return Err(Error::Cancelled);
            }
            Err(e @ Error::Refused(_)) => {
                cleanup(&jobs.iter().map(|j| j.tmp.as_path()).collect::<Vec<_>>());
                return Err(e);
            }
            Err(e) => {
                cleanup(&[tmp.as_path()]);
                emit(
                    on_event,
                    Event::Warning {
                        message: format!("track {} FAILED: {}", item.track, for_terminal(&e.to_string())),
                    },
                );
                report.failed += 1;
                cursor = None;
                done += layout.size();
                continue;
            }
        }
        run_audio += stats.audio;
        run_silence += stats.silence();
        std::fs::rename(tmp, &item.path)?;
        done += layout.size();
        for (a, b, kind) in stats.runs.iter().filter(|_| o.salvage) {
            let gap = Gap {
                area: item.area_name.into(),
                track: item.track,
                first_frame: *a,
                end_frame: *b,
                kind,
            };
            emit(on_event, Event::Gap { gap: gap.clone() });
            report.gaps.push(gap);
        }
        let _ = area;
        emit(
            on_event,
            Event::TrackDone {
                number: item.track,
                path: item.path.display().to_string(),
                bytes: layout.size(),
                missing_frames: stats.missing,
                invalid_frames: stats.invalid,
            },
        );
        if *replaces {
            report.replaced += 1;
        }
        report.files.push(item.path.clone());
    }
    verifier.finish();
    for slot in &speculated {
        for ev in disc.take_seek_events(*slot) {
            if let Speculation::Refuted { exact_from, .. } = ev.speculation {
                report.refuted_from = Some(report.refuted_from.map_or(exact_from, |r| r.min(exact_from)));
            }
        }
    }
    report.provisional = !speculated.is_empty();
    if let Some(from) = report.refuted_from {
        emit(
            on_event,
            Event::Warning {
                message: format!(
                    "the start of these tracks was found provisionally, and on this image that turned out wrong: frames before {from} may differ from an exact read. Run again with --exact."
                ),
            },
        );
    }
    emit(
        on_event,
        Event::Progress {
            done_bytes: total,
            total_bytes: total,
            percent: 100.0,
            message: "Done".into(),
        },
    );
    emit(
        on_event,
        Event::Done {
            files: report.files.len(),
            gaps: report.gaps.len(),
            failed: report.failed,
            skipped: report.skipped,
        },
    );
    Ok(report)
}
