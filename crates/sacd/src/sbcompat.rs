//! The ID3 tag `sacd_extract` makes from the TOC (its `id3tag` setting, default mode 4), as
//! pysacd's `sbcompat._render_id3` renders it: the data of the `ID3 ` chunk of a DSDIFF file.
//! Quirks are kept (the TCON genre table, TYER/TDAT, the PERFORMER TXXX frame, frames of
//! empty text) because the bytes are compared with pysacd's.

use crate::text::strip_controls;
use scarletbook::toc::{Area, Toc};

const ID3_GENRES: [&str; 31] = [
    "Other",
    "Other",
    "Top 40",
    "AlternRock",
    "Other",
    "Classical",
    "Contemporary Christian",
    "Country",
    "Dance",
    "Easy Listening",
    "Porn Groove",
    "Folk",
    "Gospel",
    "Hip-Hop",
    "Jazz",
    "Latin",
    "Musical",
    "New Age",
    "Opera",
    "Chamber Music",
    "Pop",
    "Rap",
    "Reggae",
    "Rock",
    "R&B",
    "Sound Clip",
    "Soundtrack",
    "Speech",
    "Ethnic",
    "Blues",
    "Other",
];

/// A stored ISRC field as sacd_extract writes it: up to the first NUL, each byte a Latin-1
/// character, spaces kept (a blank field of 12 spaces stays 12 spaces).
pub fn isrc_text(raw: &[u8]) -> String {
    raw.iter().take_while(|&&b| b != 0).map(|&b| char::from(b)).collect()
}

/// The ISRC fields of an area as stored, from its TOC sectors: the 12 bytes of each track in the
/// `SACD_IGL` list, `None` for a track without one (the area has no such list, or the read
/// failed). `toc` is the area's TOC sectors, at most 256 of them.
pub fn stored_isrcs(toc: &[u8], tracks_with_list_entry: &[bool]) -> Vec<Option<Vec<u8>>> {
    const SECTOR: usize = 2048;
    let mut out = vec![None; tracks_with_list_entry.len()];
    if !tracks_with_list_entry.iter().any(|&b| b) {
        return out;
    }
    // the list's two sectors start with their signature
    let Some(at) = (1..(toc.len() / SECTOR).saturating_sub(1))
        .map(|k| k * SECTOR)
        .find(|&a| toc.get(a..a + 8) == Some(b"SACD_IGL"))
    else {
        return out;
    };
    for (i, has) in tracks_with_list_entry.iter().enumerate().take(255) {
        if *has {
            let (a, b) = (at + 8 + 12 * i, (at + 20 + 12 * i).min(toc.len()));
            out[i] = Some(toc.get(a..b).unwrap_or_default().to_vec());
        }
    }
    out
}

fn fit(mut data: Vec<u8>, size: usize) -> Vec<u8> {
    data.truncate(size);
    data.resize(size, 0);
    data
}

fn latin1(s: &str) -> Vec<u8> {
    s.chars().filter(|&c| (c as u32) < 256).map(|c| c as u8).collect()
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn text_data(text: &str, mode: u8, iso_only: bool) -> Vec<u8> {
    let n = text.len();
    if iso_only || mode == 3 {
        let mut v = vec![0];
        v.extend(fit(latin1(text), n + 1));
        v
    } else if mode == 1 || mode == 2 {
        let mut v = vec![1, 0xff, 0xfe];
        v.extend(fit(utf16(text), 2 * n + 2));
        v
    } else if mode == 4 || mode == 5 {
        let mut v = vec![3];
        v.extend_from_slice(text.as_bytes());
        v.push(0);
        v
    } else {
        Vec::new()
    }
}

fn performer_data(text: &str, mode: u8) -> Vec<u8> {
    let n = text.len();
    match mode {
        3 => {
            let mut v = b"\x00PERFORMER\x00".to_vec();
            v.extend(fit(latin1(text), n + 1));
            v
        }
        1 | 2 => {
            let mut v = vec![1, 0xff, 0xfe];
            v.extend(utf16("PERFORMER"));
            v.extend([0, 0, 0xff, 0xfe]);
            v.extend(fit(utf16(text), 2 * n + 2));
            v
        }
        4 | 5 => {
            let mut v = b"\x03PERFORMER\x00".to_vec();
            v.extend_from_slice(text.as_bytes());
            v.push(0);
            v
        }
        _ => Vec::new(),
    }
}

fn syncsafe(n: usize) -> [u8; 4] {
    [
        (n >> 21) as u8 & 0x7f,
        (n >> 14) as u8 & 0x7f,
        (n >> 7) as u8 & 0x7f,
        n as u8 & 0x7f,
    ]
}

/// The tag for track `track_idx` (0-based) of `area`. `mode` is sacd_extract's: 0 none, 1 v2.3
/// UTF-16, 2 v2.3 UTF-16 minimal, 3 v2.3 ISO-8859-1, 4 v2.4 UTF-8 (default), 5 v2.4 minimal.
/// With `dsdiff`, mode 0 still gives a tag (of empty frames), as sacd_extract writes it.
pub fn id3_tag(
    toc: &Toc,
    area: &Area,
    track_idx: usize,
    mode: u8,
    dsdiff: bool,
    cover: Option<&crate::id3::Picture>,
    isrc_stored: Option<&[u8]>,
) -> Vec<u8> {
    if mode == 0 && !dsdiff {
        return Vec::new();
    }
    let m = &toc.master;
    let d = &m.text;
    let tr = &area.tracks[track_idx];
    let tt = &tr.text;
    let first = |ks: [&Option<String>; 4]| -> Option<String> { ks.iter().find_map(|k| k.as_deref().map(strip_controls)) };
    let album_title = first([&d.album_title, &d.album_title_phonetic, &d.disc_title, &d.disc_title_phonetic]);
    let text = |frames: &mut Vec<(&'static [u8; 4], Vec<u8>)>, id: &'static [u8; 4], s: &str| frames.push((id, text_data(s, mode, false)));
    let mut frames2: Vec<(&'static [u8; 4], Vec<u8>)> = Vec::new();
    if let Some(t) = &tt.title {
        text(&mut frames2, b"TIT2", &strip_controls(t));
    } else if mode != 2 {
        if let Some(a) = &album_title {
            text(&mut frames2, b"TIT2", a);
        }
    }
    if let Some(a) = &album_title {
        text(&mut frames2, b"TALB", a);
    }
    if let Some(p) = &tt.performer {
        text(&mut frames2, b"TPE1", &strip_controls(p));
    } else if let Some(a) = first([&d.disc_artist, &d.disc_artist_phonetic, &d.album_artist, &d.album_artist_phonetic]) {
        text(&mut frames2, b"TPE1", &a);
    }
    if mode != 2 && mode != 5 {
        if let Some(a) = &d.album_artist {
            text(&mut frames2, b"TPE2", &strip_controls(a));
        }
        if let Some(p) = &tt.performer {
            frames2.push((b"TXXX", performer_data(&strip_controls(p), mode)));
        }
        if let Some(c) = &tt.composer {
            text(&mut frames2, b"TCOM", &strip_controls(c));
        }
        if tr.genre.is_some() || tr.isrc.is_some() {
            let isrc = match isrc_stored {
                Some(raw) => isrc_text(raw),
                None => tr.isrc.clone().unwrap_or_default(),
            };
            text(&mut frames2, b"TSRC", &strip_controls(&isrc));
        }
        if let Some(p) = &d.album_publisher {
            text(&mut frames2, b"TPUB", &strip_controls(p));
        }
        if let Some(c) = &d.album_copyright {
            text(&mut frames2, b"TCOP", &strip_controls(c));
        }
        text(&mut frames2, b"TPOS", &format!("{}/{}", m.album_sequence_number, m.album_set_size));
        let g = tr.genre.map_or(0, |g| usize::from(g.index & 0x1f));
        text(&mut frames2, b"TCON", ID3_GENRES.get(g).copied().unwrap_or("Other"));
        let dt = m.date;
        frames2.push((b"TYER", text_data(&format!("{:04}", dt.year), mode, true)));
        frames2.push((b"TDAT", text_data(&format!("{:02}{:02}", dt.month, dt.day), mode, true)));
    }
    text(&mut frames2, b"TRCK", &format!("{}/{}", track_idx + 1, area.tracks.len()));
    if let (Some(pic), true) = (cover, mode != 0) {
        // not sacd_extract's: the front cover, as the DSF files carry it
        let utf8 = mode == 4 || mode == 5;
        let mut d = vec![if utf8 { 3 } else { 0 }];
        d.extend_from_slice(pic.mime.as_bytes());
        d.extend_from_slice(&[0, 3]);
        d.extend_from_slice(b"Front\0");
        d.extend_from_slice(&pic.data);
        frames2.push((b"APIC", d));
    }
    let v24 = mode == 4 || mode == 5;
    let mut body = Vec::new();
    for (id, data) in &frames2 {
        body.extend_from_slice(*id);
        if v24 {
            body.extend_from_slice(&syncsafe(data.len()));
        } else {
            body.extend_from_slice(&(data.len() as u32).to_be_bytes());
        }
        body.extend_from_slice(&[0, 0]);
        body.extend_from_slice(data);
    }
    let mut out = b"ID3".to_vec();
    out.extend_from_slice(&[if v24 { 4 } else { 3 }, 0, 0]);
    out.extend_from_slice(&syncsafe(body.len()));
    out.extend_from_slice(&body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_isrc_keeps_its_spaces_up_to_the_first_nul() {
        assert_eq!(isrc_text(b"            "), "            ");
        assert_eq!(isrc_text(b"US ABC\0junk"), "US ABC");
        assert_eq!(isrc_text(b"JP\xe9"), "JP\u{e9}");
    }

    #[test]
    fn the_list_is_found_after_the_first_sector() {
        let mut toc = vec![0u8; 4 * 2048];
        toc[2048..2056].copy_from_slice(b"SACD_IGL");
        toc[2056..2068].copy_from_slice(b"USABC9900001");
        toc[2068..2080].copy_from_slice(b"            ");
        let got = stored_isrcs(&toc, &[true, true, false]);
        assert_eq!(got[0].as_deref(), Some(&b"USABC9900001"[..]));
        assert_eq!(got[1].as_deref(), Some(&b"            "[..]));
        assert_eq!(got[2], None);
        // no list in the sectors, or no track with an entry
        assert!(stored_isrcs(&vec![0u8; 4 * 2048], &[true]).iter().all(Option::is_none));
        assert!(stored_isrcs(&toc, &[false]).iter().all(Option::is_none));
    }
}
