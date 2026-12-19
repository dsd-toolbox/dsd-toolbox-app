//! The few tags the app carries over: title, artist and album. Read from the ID3v2 tag of a
//! DSF file; other inputs carry none.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// Front cover: MIME type and image bytes.
    pub cover: Option<(String, Vec<u8>)>,
}

impl Tags {
    pub fn is_empty(&self) -> bool {
        self.title.is_none() && self.artist.is_none() && self.album.is_none() && self.cover.is_none()
    }
}

// DEDUP: ID3v2 reading also lives in dsd_toolbox_sacd::id3 (writer and vectors) and dsd-upsample's id3 (writer);
// a shared ID3 crate should own read and write.
/// Reads the ID3v2 tag that a DSF file points to (offset 20 of the header). Any problem
/// gives empty tags: tags are never a reason to fail a conversion.
pub fn read_dsf_tags(path: &Path) -> Tags {
    read(path).unwrap_or_default()
}

fn read(path: &Path) -> Option<Tags> {
    let mut f = File::open(path).ok()?;
    let mut h = [0u8; 28];
    f.read_exact(&mut h).ok()?;
    if &h[..4] != b"DSD " {
        return None;
    }
    let ptr = u64::from_le_bytes(h[20..28].try_into().ok()?);
    if ptr == 0 {
        return None;
    }
    f.seek(SeekFrom::Start(ptr)).ok()?;
    let mut hd = [0u8; 10];
    f.read_exact(&mut hd).ok()?;
    if &hd[..3] != b"ID3" {
        return None;
    }
    let ver = hd[3];
    let size = ((hd[6] as usize) << 21) | ((hd[7] as usize) << 14) | ((hd[8] as usize) << 7) | hd[9] as usize;
    if size > 4 << 20 {
        return None;
    }
    let mut body = vec![0u8; size];
    f.read_exact(&mut body).ok()?;
    let mut t = Tags::default();
    let mut o = 0;
    while o + 10 <= body.len() {
        let id = &body[o..o + 4];
        if id[0] == 0 {
            break;
        }
        let fs = if ver == 4 {
            ((body[o + 4] as usize) << 21) | ((body[o + 5] as usize) << 14) | ((body[o + 6] as usize) << 7) | body[o + 7] as usize
        } else {
            u32::from_be_bytes(body[o + 4..o + 8].try_into().ok()?) as usize
        };
        let data = body.get(o + 10..o + 10 + fs)?;
        let text = || decode(data);
        match id {
            b"TIT2" => t.title = text(),
            b"TPE1" => t.artist = text(),
            b"TALB" => t.album = text(),
            b"APIC" => t.cover = t.cover.take().or_else(|| apic(data)),
            _ => {}
        }
        o += 10 + fs;
    }
    Some(t)
}

/// An ID3 attached picture: encoding, MIME (latin-1, NUL), type, description, image.
fn apic(d: &[u8]) -> Option<(String, Vec<u8>)> {
    let enc = *d.first()?;
    let rest = &d[1..];
    let n = rest.iter().position(|&b| b == 0)?;
    let mime = String::from_utf8_lossy(&rest[..n]).into_owned();
    let rest = rest.get(n + 2..)?; // NUL and the picture type
    let skip = if enc == 1 || enc == 2 {
        rest.as_chunks::<2>().0.iter().position(|c| c == &[0, 0]).map(|i| i * 2 + 2)?
    } else {
        rest.iter().position(|&b| b == 0)? + 1
    };
    let img = rest.get(skip..)?;
    let mime = if mime.is_empty() || mime == "image/jpg" {
        "image/jpeg".to_string()
    } else {
        mime
    };
    (!img.is_empty()).then(|| (mime, img.to_vec()))
}

fn decode(d: &[u8]) -> Option<String> {
    let (enc, b) = d.split_first()?;
    let s = match enc {
        0 => b.iter().map(|&c| c as char).collect::<String>(),
        1 | 2 => {
            let (be, b) = match (enc, b) {
                (1, [0xFF, 0xFE, r @ ..]) => (false, r),
                (1, [0xFE, 0xFF, r @ ..]) => (true, r),
                (1, r) => (false, r),
                (_, r) => (true, r),
            };
            let u: Vec<u16> = b
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| {
                    if be {
                        u16::from_be_bytes([c[0], c[1]])
                    } else {
                        u16::from_le_bytes([c[0], c[1]])
                    }
                })
                .collect();
            String::from_utf16_lossy(&u)
        }
        _ => String::from_utf8_lossy(b).into_owned(),
    };
    let s = s.trim_matches('\0').trim().to_string();
    (!s.is_empty()).then_some(s)
}
