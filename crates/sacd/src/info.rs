//! What is on a disc: areas, tracks and their text, for listing and for choosing tracks.

use crate::error::Result;
use crate::source::{open_disc, Image};
use crate::tags::{barcode_of, GENRES};
use scarletbook::toc::{Area, Toc};
use scarletbook::Slot;
use serde::Serialize;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct TrackInfo {
    pub number: u32,
    pub title: String,
    pub performer: String,
    pub composer: String,
    pub isrc: String,
    pub genre: String,
    pub start_frame: u32,
    pub duration_frames: u32,
    pub seconds: f64,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct AreaInfo {
    /// `stereo` or `multichannel`.
    pub area: &'static str,
    pub channels: u32,
    /// `Stereo`, `5.0`, `5.1` or `Nch`.
    pub layout: String,
    /// `DST` or `DSD`.
    pub coding: &'static str,
    pub playtime_frames: u32,
    pub tracks: Vec<TrackInfo>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct DiscInfo {
    pub album_title: String,
    pub album_artist: String,
    pub disc_title: String,
    pub disc_artist: String,
    pub publisher: String,
    pub copyright: String,
    pub catalog_number: String,
    pub barcode: String,
    pub date: String,
    pub hybrid: bool,
    pub version: String,
    pub set_size: u32,
    pub set_number: u32,
    pub sectors: u64,
    pub areas: Vec<AreaInfo>,
    pub warnings: Vec<String>,
}

pub fn area_name(slot: Slot) -> &'static str {
    if slot == Slot::TwoChannel {
        "stereo"
    } else {
        "multichannel"
    }
}

fn area_info(a: &Area) -> AreaInfo {
    AreaInfo {
        area: area_name(a.slot),
        channels: u32::from(a.channel_count),
        layout: crate::naming::layout_name(a),
        coding: if a.frame_format & 0x0f == 0 { "DST" } else { "DSD" },
        playtime_frames: a.playtime_frames(),
        tracks: a
            .tracks
            .iter()
            .map(|t| TrackInfo {
                number: u32::from(t.number),
                title: t.text.title.clone().unwrap_or_default(),
                performer: t.text.performer.clone().unwrap_or_default(),
                composer: t.text.composer.clone().unwrap_or_default(),
                isrc: t.isrc.clone().unwrap_or_default(),
                genre: t
                    .genre
                    .filter(|g| g.index > 1)
                    .map(|g| {
                        GENRES
                            .get(usize::from(g.index))
                            .map_or_else(|| format!("Unknown({})", g.index), |s| (*s).into())
                    })
                    .unwrap_or_default(),
                start_frame: t.start_frame,
                duration_frames: t.duration_frames,
                seconds: f64::from(t.duration_frames) / 75.0,
            })
            .collect(),
        warnings: Vec::new(),
    }
}

/// The disc's description from its TOC.
pub fn describe(toc: &Toc, warnings: Vec<String>) -> DiscInfo {
    let m = &toc.master;
    let t = &m.text;
    let s = |o: &Option<String>| o.clone().unwrap_or_default();
    let d = m.date;
    DiscInfo {
        album_title: s(&t.album_title),
        album_artist: s(&t.album_artist),
        disc_title: s(&t.disc_title),
        disc_artist: s(&t.disc_artist),
        publisher: t.album_publisher.clone().or_else(|| t.disc_publisher.clone()).unwrap_or_default(),
        copyright: t.album_copyright.clone().or_else(|| t.disc_copyright.clone()).unwrap_or_default(),
        catalog_number: m.disc_catalog_number.clone(),
        barcode: barcode_of(toc).unwrap_or_default(),
        date: if d.year == 0 {
            String::new()
        } else if d.month != 0 && d.day != 0 {
            format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
        } else {
            format!("{:04}", d.year)
        },
        hybrid: m.hybrid(),
        version: format!("{}.{:02}", m.version.major, m.version.minor),
        set_size: u32::from(m.album_set_size),
        set_number: u32::from(m.album_sequence_number),
        sectors: toc.sectors,
        areas: toc.areas.iter().map(area_info).collect(),
        warnings,
    }
}

/// Reads the TOC of an image.
pub fn read_info(image: &Image) -> Result<DiscInfo> {
    let disc = open_disc(image)?;
    let warnings = disc.warnings().iter().map(|w| format!("{w:?}")).collect();
    Ok(describe(disc.toc(), warnings))
}
