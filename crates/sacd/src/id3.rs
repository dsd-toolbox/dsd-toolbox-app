//! ID3v2.3 and v2.4 tags written byte for byte as mutagen writes them (the library pysacd
//! uses), and a reader for the frames this module writes.
//!
//! mutagen's choices that matter for identical bytes: frames sorted by (priority list,
//! encoded length, hash key); no padding; in v2.3 every text is UTF-16 with a little-endian
//! BOM and several values are joined with "/"; in v2.4 text is UTF-8 and each value ends in
//! its own NUL; empty text frames are left out.

use crate::tags::Tags;

/// Text frame ids for the Vorbis-style keys (Picard's mapping, as pysacd).
const TEXT: &[(&str, &str)] = &[
    ("TITLE", "TIT2"),
    ("ARTIST", "TPE1"),
    ("ALBUM", "TALB"),
    ("ALBUMARTIST", "TPE2"),
    ("DATE", "TDRC"),
    ("ORIGINALDATE", "TDOR"),
    ("GENRE", "TCON"),
    ("COMPOSER", "TCOM"),
    ("LYRICIST", "TEXT"),
    ("LABEL", "TPUB"),
    ("ISRC", "TSRC"),
    ("COPYRIGHT", "TCOP"),
    ("MEDIA", "TMED"),
    ("ENCODER", "TSSE"),
    ("ARTISTSORT", "TSOP"),
    ("ALBUMARTISTSORT", "TSO2"),
];

/// Vorbis key to the TXXX description for the MusicBrainz keys; any other key is its own.
const TXXX: &[(&str, &str)] = &[
    ("MUSICBRAINZ_ALBUMID", "MusicBrainz Album Id"),
    ("MUSICBRAINZ_RELEASEGROUPID", "MusicBrainz Release Group Id"),
    ("MUSICBRAINZ_ARTISTID", "MusicBrainz Artist Id"),
    ("MUSICBRAINZ_ALBUMARTISTID", "MusicBrainz Album Artist Id"),
    ("MUSICBRAINZ_RELEASETRACKID", "MusicBrainz Release Track Id"),
    ("RELEASECOUNTRY", "MusicBrainz Album Release Country"),
    ("RELEASESTATUS", "MusicBrainz Album Status"),
    ("RELEASETYPE", "MusicBrainz Album Type"),
];

const PRIORITY: [&str; 7] = ["TIT2", "TPE1", "TRCK", "TALB", "TPOS", "TDRC", "TCON"];

/// A picture for the `APIC` frame (front cover).
#[derive(Clone, Debug)]
pub struct Picture {
    pub mime: String,
    pub data: Vec<u8>,
}

struct Frame {
    id: &'static str,
    hash: String,
    data: Vec<u8>,
}

fn utf16(s: &str) -> Vec<u8> {
    let mut o = vec![0xff, 0xfe];
    for u in s.encode_utf16() {
        o.extend_from_slice(&u.to_le_bytes());
    }
    o
}

/// One text value as the frame's encoding writes it, with its terminator.
fn enc_text(v4: bool, s: &str) -> Vec<u8> {
    if v4 {
        let mut o = s.as_bytes().to_vec();
        o.push(0);
        o
    } else {
        let mut o = utf16(s);
        o.extend_from_slice(&[0, 0]);
        o
    }
}

fn enc_values(v4: bool, values: &[String]) -> Vec<u8> {
    if v4 {
        values.iter().flat_map(|v| enc_text(true, v)).collect()
    } else {
        enc_text(false, &values.join("/"))
    }
}

fn frame(v4: bool, id: &'static str, hash: String, body: Vec<u8>) -> Frame {
    let mut data = Vec::with_capacity(10 + body.len());
    data.extend_from_slice(id.as_bytes());
    let n = body.len() as u32;
    if v4 {
        data.extend_from_slice(&[
            (n >> 21) as u8 & 0x7f,
            (n >> 14) as u8 & 0x7f,
            (n >> 7) as u8 & 0x7f,
            n as u8 & 0x7f,
        ]);
    } else {
        data.extend_from_slice(&n.to_be_bytes());
    }
    data.extend_from_slice(&[0, 0]);
    data.extend_from_slice(&body);
    Frame { id, hash, data }
}

fn text_frame(v4: bool, id: &'static str, hash: String, pre: &[u8], values: &[String]) -> Option<Frame> {
    if values.join("\0").is_empty() {
        return None;
    }
    let mut body = vec![if v4 { 3 } else { 1 }];
    body.extend_from_slice(pre);
    body.extend_from_slice(&enc_values(v4, values));
    Some(frame(v4, id, hash, body))
}

/// A complete ID3v2 tag for `tags` (and `cover`), as pysacd's `id3_bytes` makes it. `version`
/// is 3 or 4.
// DEDUP: an ID3v2 writer. crates/core writes no tags yet (FLAC has its own Vorbis block writer in
// flacenc); a tag writer for FLAC/AIFF/WAV output should reuse this module, not a second one.
pub fn id3_bytes(tags: &Tags, cover: Option<&Picture>, version: u8) -> Vec<u8> {
    let v4 = version == 4;
    let mut frames: Vec<Frame> = Vec::new();
    let enc = if v4 { 3u8 } else { 1u8 };
    for (k, v) in tags.iter() {
        if matches!(k.as_str(), "TRACKNUMBER" | "TRACKTOTAL" | "DISCNUMBER" | "DISCTOTAL") {
            continue;
        }
        if let Some((_, id)) = TEXT.iter().find(|(key, _)| key == k) {
            frames.extend(text_frame(v4, id, (*id).to_string(), &[], v));
        } else if k == "MUSICBRAINZ_TRACKID" {
            let mut body = b"http://musicbrainz.org".to_vec();
            body.push(0);
            body.extend_from_slice(v[0].as_bytes());
            frames.push(frame(v4, "UFID", "UFID:http://musicbrainz.org".into(), body));
        } else if k == "COMMENT" {
            let mut pre = b"eng".to_vec();
            pre.extend_from_slice(&enc_text(v4, ""));
            let hash = "COMM::eng".to_string();
            frames.extend(text_frame(v4, "COMM", hash, &pre, v));
        } else {
            let desc = TXXX.iter().find(|(key, _)| key == k).map_or(k.as_str(), |(_, d)| d);
            let pre = enc_text(v4, desc);
            frames.extend(text_frame(v4, "TXXX", format!("TXXX:{desc}"), &pre, v));
        }
    }
    for (id, num, tot) in [("TRCK", "TRACKNUMBER", "TRACKTOTAL"), ("TPOS", "DISCNUMBER", "DISCTOTAL")] {
        if let Some(n) = tags.get(num) {
            let mut s = n[0].clone();
            if let Some(t) = tags.get(tot) {
                s.push('/');
                s.push_str(&t[0]);
            }
            frames.extend(text_frame(v4, id, id.to_string(), &[], &[s]));
        }
    }
    if let Some(pic) = cover {
        let mut body = vec![enc];
        body.extend_from_slice(pic.mime.as_bytes());
        body.push(0);
        body.push(3);
        body.extend_from_slice(&enc_text(v4, "Front"));
        body.extend_from_slice(&pic.data);
        frames.push(frame(v4, "APIC", "APIC:Front".into(), body));
    }
    let n_apic = |f: &Frame| f.id == "APIC";
    let mut order: Vec<usize> = (0..frames.len()).collect();
    order.sort_by_key(|&i| {
        let f = &frames[i];
        let prio = PRIORITY
            .iter()
            .position(|p| *p == f.id)
            .unwrap_or(if n_apic(f) { PRIORITY.len() + 1 } else { PRIORITY.len() });
        // mutagen's secondary key is the encoded frame length (position for pictures); the
        // length it sorts on is that of the frame data without its 10-byte header
        let sec = if n_apic(f) { i } else { f.data.len() - 10 };
        (prio, sec, f.hash.clone())
    });
    let body: Vec<u8> = order.iter().flat_map(|&i| frames[i].data.iter().copied()).collect();
    let n = body.len() as u32;
    let mut out = b"ID3".to_vec();
    out.extend_from_slice(&[version, 0, 0]);
    out.extend_from_slice(&[
        (n >> 21) as u8 & 0x7f,
        (n >> 14) as u8 & 0x7f,
        (n >> 7) as u8 & 0x7f,
        n as u8 & 0x7f,
    ]);
    out.extend_from_slice(&body);
    out
}

fn decode_text(enc: u8, b: &[u8]) -> String {
    match enc {
        0 => b.iter().map(|&c| c as char).collect(),
        1 | 2 => {
            let (le, b) = match b {
                [0xff, 0xfe, r @ ..] => (true, r),
                [0xfe, 0xff, r @ ..] => (false, r),
                _ => (enc == 1, b),
            };
            let u: Vec<u16> = b
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| if le { u16::from_le_bytes(*c) } else { u16::from_be_bytes(*c) })
                .collect();
            String::from_utf16_lossy(&u)
        }
        _ => String::from_utf8_lossy(b).into_owned(),
    }
}

/// Splits a terminated string in encoding `enc` off the front of `b`.
fn split_term(enc: u8, b: &[u8]) -> (&[u8], &[u8]) {
    if enc == 0 || enc == 3 {
        match b.iter().position(|&c| c == 0) {
            Some(i) => (&b[..i], &b[i + 1..]),
            None => (b, &[]),
        }
    } else {
        let mut i = 0;
        while i + 1 < b.len() {
            if b[i] == 0 && b[i + 1] == 0 {
                return (&b[..i], &b[i + 2..]);
            }
            i += 2;
        }
        (b, &[])
    }
}

/// The tags of an ID3v2.3/2.4 tag (as [`id3_bytes`] writes them) as Vorbis-style keys; the
/// inverse of [`id3_bytes`] for the frames it writes.
pub fn read_id3(data: &[u8]) -> Tags {
    let mut out = Tags::default();
    if data.len() < 10 || &data[..3] != b"ID3" {
        return out;
    }
    let v4 = data[3] == 4;
    let size = ((data[6] as usize & 0x7f) << 21)
        | ((data[7] as usize & 0x7f) << 14)
        | ((data[8] as usize & 0x7f) << 7)
        | (data[9] as usize & 0x7f);
    let end = (10 + size).min(data.len());
    let mut o = 10;
    while o + 10 <= end {
        let id = &data[o..o + 4];
        if id[0] == 0 {
            break;
        }
        let n = if v4 {
            ((data[o + 4] as usize & 0x7f) << 21)
                | ((data[o + 5] as usize & 0x7f) << 14)
                | ((data[o + 6] as usize & 0x7f) << 7)
                | (data[o + 7] as usize & 0x7f)
        } else {
            u32::from_be_bytes([data[o + 4], data[o + 5], data[o + 6], data[o + 7]]) as usize
        };
        let body = &data[o + 10..(o + 10 + n).min(end)];
        o += 10 + n;
        let id = String::from_utf8_lossy(id).into_owned();
        if body.is_empty() {
            continue;
        }
        let enc = body[0];
        let values = |b: &[u8]| -> Vec<String> {
            let mut vs = Vec::new();
            let mut rest = b;
            while !rest.is_empty() {
                let (v, r) = split_term(enc, rest);
                vs.push(decode_text(enc, v));
                rest = r;
            }
            vs
        };
        if id == "TXXX" {
            let (desc, rest) = split_term(enc, &body[1..]);
            let desc = decode_text(enc, desc);
            let key = TXXX
                .iter()
                .find(|(_, d)| *d == desc)
                .map_or(desc.clone(), |(k, _)| (*k).to_string());
            if matches!(key.as_str(), "CATALOGNUMBER" | "BARCODE") || TXXX.iter().any(|(k, _)| *k == key) {
                out.set(&key, values(rest));
            }
        } else if let Some((k, _)) = TEXT.iter().find(|(_, f)| *f == id) {
            out.set(k, values(&body[1..]));
        } else if id == "TRCK" || id == "TPOS" {
            let s = values(&body[1..]).into_iter().next().unwrap_or_default();
            let (num, tot) = if id == "TRCK" {
                ("TRACKNUMBER", "TRACKTOTAL")
            } else {
                ("DISCNUMBER", "DISCTOTAL")
            };
            let (n, t) = match s.split_once('/') {
                Some((a, b)) => (a.to_string(), Some(b.to_string())),
                None => (s.clone(), None),
            };
            out.set(num, vec![n]);
            if let Some(t) = t {
                out.set(tot, vec![t]);
            }
        }
    }
    out
}

/// The ID3 tag of a DSF file, if it has one.
pub fn read_dsf_tag(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path)?;
    let mut head = [0u8; 28];
    f.read_exact(&mut head)?;
    if &head[..4] != b"DSD " {
        return Ok(Vec::new());
    }
    let ptr = u64::from_le_bytes(head[20..28].try_into().expect("8 bytes"));
    let len = f.metadata()?.len();
    if ptr == 0 || ptr >= len || len - ptr > (16 << 20) {
        return Ok(Vec::new());
    }
    f.seek(SeekFrom::Start(ptr))?;
    let mut v = Vec::new();
    f.read_to_end(&mut v)?;
    Ok(v)
}

/// The ID3 tag of a DSDIFF file (its `ID3 ` chunk, at the top level of the `FRM8` form), if it
/// has one.
pub fn read_dff_tag(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    let mut head = [0u8; 16];
    f.read_exact(&mut head)?;
    if &head[..4] != b"FRM8" || &head[12..16] != b"DSD " {
        return Ok(Vec::new());
    }
    let mut at = 16u64;
    while at + 12 <= len {
        f.seek(SeekFrom::Start(at))?;
        let mut h = [0u8; 12];
        f.read_exact(&mut h)?;
        let size = u64::from_be_bytes(h[4..12].try_into().expect("8 bytes"));
        let body = at + 12;
        if size > len.saturating_sub(body) {
            return Ok(Vec::new());
        }
        if &h[..4] == b"ID3 " {
            if size > (16 << 20) {
                return Ok(Vec::new());
            }
            let mut v = vec![0u8; size as usize];
            f.read_exact(&mut v)?;
            return Ok(v);
        }
        at = body + size + (size & 1);
    }
    Ok(Vec::new())
}
