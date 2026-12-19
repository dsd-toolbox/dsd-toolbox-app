//! File and directory names: pysacd's templates, name cleaning and collision rules.

use crate::tags::Tags;
use crate::text::{self, collapse_ws, name_component};
use scarletbook::toc::Area;
use scarletbook::Slot;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use unicode_normalization::UnicodeNormalization;

/// Longest name component in UTF-8 bytes, leaving room for " (2)" and the extension.
pub const NAME_MAX_BYTES: usize = 240;
/// Longest catalogue label in a disambiguated directory name.
pub const LABEL_MAX_BYTES: usize = 64;

/// A template value: text or a number (numbers take format specs like `02d`).
#[derive(Clone, Debug)]
pub enum Value {
    Str(String),
    Int(i64),
}

pub type Values = Vec<(&'static str, Value)>;

/// `s` cut to at most `limit` UTF-8 bytes on a grapheme boundary.
pub fn cut(s: &str, limit: usize) -> String {
    if s.len() <= limit {
        return s.to_string();
    }
    let mut out = String::new();
    let mut size = 0;
    for c in unicode_segmentation::UnicodeSegmentation::graphemes(s, true) {
        size += c.len();
        if size > limit {
            break;
        }
        out.push_str(c);
    }
    out
}

fn drop_empty_brackets(s: &str) -> String {
    // re.sub(r"\s*(\[\s*\]|\(\s*\))", "", s)
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        // try to match \s* ( [ \s* ] | ( \s* ) ) starting at i
        let mut j = i;
        while j < chars.len() && chars[j].is_whitespace() {
            j += 1;
        }
        let matched = if j < chars.len() && (chars[j] == '[' || chars[j] == '(') {
            let close = if chars[j] == '[' { ']' } else { ')' };
            let mut k = j + 1;
            while k < chars.len() && chars[k].is_whitespace() {
                k += 1;
            }
            (k < chars.len() && chars[k] == close).then_some(k + 1)
        } else {
            None
        };
        match matched {
            Some(end) => i = end,
            None => {
                out.push(chars[i]);
                i += 1;
            }
        }
    }
    out
}

pub(crate) fn clean_component(s: &str, portable: bool) -> String {
    let portable = portable || cfg!(windows);
    let mut s: String = name_component(s).nfc().collect();
    if portable {
        s = s
            .chars()
            .map(|c| if "<>:\"\\|?*".contains(c) || (c as u32) < 0x20 { '_' } else { c })
            .collect();
    }
    s = drop_empty_brackets(&s);
    s = collapse_ws(&s).trim().to_string();
    s = cut(s.trim_end_matches([' ', '.']), NAME_MAX_BYTES)
        .trim_end_matches([' ', '.'])
        .to_string();
    s = s.trim_start_matches(['.', ' ']).to_string();
    if s.starts_with('-') {
        s = format!("_{s}");
    }
    if s.is_empty() {
        s = "_".into();
    }
    if portable && text::is_windows_device(&s) {
        s = format!("_{s}");
    }
    s
}

/// Names that macOS, SMB and NTFS treat as the same file: NFC and case-folded.
pub fn name_key(p: &Path) -> String {
    let s: String = p.to_string_lossy().nfc().collect();
    s.to_lowercase().replace('ß', "ss")
}

/// `path`, or `stem (2).ext`, `stem (3).ext`... if its [`name_key`] is in `seen`, which it joins.
pub fn unique_path(path: &Path, seen: &mut HashSet<String>) -> PathBuf {
    let mut p = path.to_path_buf();
    let mut n = 2;
    while seen.contains(&name_key(&p)) {
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        p = path.with_file_name(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    seen.insert(name_key(&p));
    p
}

/// The first of `name (2).ext`, `name (3).ext`, ... that is neither planned nor on disk.
pub fn unique_on_disk(path: &Path, seen: &mut HashSet<String>) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut n = 2;
    loop {
        let p = path.with_file_name(format!("{stem} ({n}){ext}"));
        if !p.exists() && !seen.contains(&name_key(&p)) {
            seen.insert(name_key(&p));
            return p;
        }
        n += 1;
    }
}

/// Python `str.format_map` for the template syntax pysacd documents: `{name}`, `{name:02d}`,
/// `{name:>8}`, `{{` and `}}`. A missing field is blank.
pub fn format_template(tpl: &str, values: &Values) -> String {
    let c: Vec<char> = tpl.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '{' if c.get(i + 1) == Some(&'{') => {
                out.push('{');
                i += 2;
            }
            '}' if c.get(i + 1) == Some(&'}') => {
                out.push('}');
                i += 2;
            }
            '{' => {
                let Some(close) = c[i..].iter().position(|&x| x == '}') else {
                    out.extend(&c[i..]);
                    break;
                };
                let field: String = c[i + 1..i + close].iter().collect();
                i += close + 1;
                let (name, spec) = field.split_once(':').unwrap_or((field.as_str(), ""));
                let name = name.split(['!', '.', '[']).next().unwrap_or("");
                if let Some((_, v)) = values.iter().find(|(k, _)| *k == name) {
                    out.push_str(&format_value(v, spec));
                }
            }
            x => {
                out.push(x);
                i += 1;
            }
        }
    }
    out
}

fn format_value(v: &Value, spec: &str) -> String {
    let sc: Vec<char> = spec.chars().collect();
    let mut i = 0;
    let (mut fill, mut align) = (' ', None);
    if sc.len() >= 2 && "<>^=".contains(sc[1]) {
        fill = sc[0];
        align = Some(sc[1]);
        i = 2;
    } else if !sc.is_empty() && "<>^=".contains(sc[0]) {
        align = Some(sc[0]);
        i = 1;
    }
    let mut zero = false;
    if sc.get(i) == Some(&'0') {
        zero = true;
        i += 1;
    }
    let mut width = 0usize;
    while let Some(d) = sc.get(i).and_then(|c| c.to_digit(10)) {
        width = width * 10 + d as usize;
        i += 1;
    }
    let mut prec = None;
    if sc.get(i) == Some(&'.') {
        i += 1;
        let mut p = 0usize;
        while let Some(d) = sc.get(i).and_then(|c| c.to_digit(10)) {
            p = p * 10 + d as usize;
            i += 1;
        }
        prec = Some(p);
    }
    let (s, numeric) = match v {
        Value::Int(n) => (n.to_string(), true),
        Value::Str(s) => (prec.map_or_else(|| s.clone(), |p| s.chars().take(p).collect()), false),
    };
    let len = s.chars().count();
    if len >= width {
        return s;
    }
    let pad = width - len;
    if zero && align.is_none() && numeric {
        let (sign, digits) = s.strip_prefix('-').map_or(("", s.as_str()), |d| ("-", d));
        return format!("{sign}{}{digits}", "0".repeat(pad));
    }
    let align = align.unwrap_or(if numeric { '>' } else { '<' });
    let fill = if zero && fill == ' ' { '0' } else { fill };
    let f = |n: usize| fill.to_string().repeat(n);
    match align {
        '<' => format!("{s}{}", f(pad)),
        '^' => format!("{}{s}{}", f(pad / 2), f(pad - pad / 2)),
        _ => format!("{}{s}", f(pad)),
    }
}

/// A template rendered to a relative path: each `/`-separated part formatted, then cleaned.
pub fn render(template: &str, values: &Values, portable: bool) -> PathBuf {
    let parts: Vec<String> = template
        .split('/')
        .filter(|p| !p.trim().is_empty())
        .map(|p| clean_component(&format_template(p, values), portable))
        .collect();
    if parts.is_empty() {
        PathBuf::from("_")
    } else {
        parts.iter().collect()
    }
}

/// The layout name of an area for the `{layout}` field.
pub fn layout_name(area: &Area) -> String {
    let cfg = area.area_config & 7;
    match (area.channel_count, cfg) {
        (2, 0) => "Stereo".into(),
        (5, 3) => "5.0".into(),
        (6, 4) => "5.1".into(),
        (n, _) => format!("{n}ch"),
    }
}

fn tag_int(s: &str, default: i64) -> i64 {
    let t = s.trim_start();
    let digits: String = t.chars().take_while(char::is_ascii_digit).take(6).collect();
    digits.parse().unwrap_or(default)
}

/// What the file and directory templates may use.
pub struct NamingOptions<'a> {
    pub stereo_edition: &'a str,
    pub multichannel_edition: &'a str,
    pub format: &'a str,
}

pub fn naming_values(tags: &Tags, area: &Area, o: &NamingOptions) -> Values {
    let first = |k: &str| tags.first(k).to_string();
    let date = first("DATE");
    let discnumber = tag_int(&first("DISCNUMBER"), 1);
    let disctotal = tag_int(&first("DISCTOTAL"), 1);
    let layout = layout_name(area);
    let nz = |s: String, d: &str| if s.is_empty() { d.to_string() } else { s };
    let tracknumber = first("TRACKNUMBER");
    let mut v: Values = vec![
        ("album", Value::Str(nz(first("ALBUM"), "Unknown Album"))),
        (
            "albumartist",
            Value::Str(nz(nz(first("ALBUMARTIST"), &first("ARTIST")), "Unknown Artist")),
        ),
        ("artist", Value::Str(first("ARTIST"))),
        ("title", Value::Str(nz(first("TITLE"), &format!("Track {tracknumber}")))),
        ("composer", Value::Str(first("COMPOSER"))),
        ("date", Value::Str(date.clone())),
        ("year", Value::Str(date.chars().take(4).collect())),
        ("originalyear", Value::Str(first("ORIGINALDATE").chars().take(4).collect())),
        ("label", Value::Str(first("LABEL"))),
        ("catalognumber", Value::Str(first("CATALOGNUMBER"))),
        ("barcode", Value::Str(first("BARCODE"))),
        ("tracknumber", Value::Int(tag_int(&tracknumber, 0))),
        ("tracktotal", Value::Int(tag_int(&first("TRACKTOTAL"), 0))),
        ("discnumber", Value::Int(discnumber)),
        ("disctotal", Value::Int(disctotal)),
        (
            "disc_prefix",
            Value::Str(if disctotal > 1 { format!("{discnumber}-") } else { String::new() }),
        ),
        (
            "disc",
            Value::Str(if disctotal > 1 {
                format!("Disc {discnumber}")
            } else {
                String::new()
            }),
        ),
        ("layout", Value::Str(layout)),
        ("channels", Value::Int(i64::from(area.channel_count))),
        ("format", Value::Str(o.format.to_uppercase())),
    ];
    let edition_t = if area.slot == Slot::TwoChannel {
        o.stereo_edition
    } else {
        o.multichannel_edition
    };
    let edition = format_template(edition_t, &v);
    v.push(("edition", Value::Str(edition)));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vals() -> Values {
        vec![
            ("title", Value::Str("Intro".into())),
            ("tracknumber", Value::Int(3)),
            ("disc_prefix", Value::Str("2-".into())),
        ]
    }
    #[test]
    fn formats() {
        assert_eq!(format_template("{disc_prefix}{tracknumber:02d} - {title}", &vals()), "2-03 - Intro");
        assert_eq!(format_template("{nothing}x{{y}}", &vals()), "x{y}");
        assert_eq!(format_template("{title:>8}|{tracknumber:<4}|", &vals()), "   Intro|3   |");
    }
    #[test]
    fn renders_and_cleans() {
        assert_eq!(
            render("{title}/{nothing} [ ] ({tracknumber:02d})", &vals(), false),
            PathBuf::from("Intro/(03)")
        );
        assert_eq!(clean_component("a [] b ()", false), "a b");
        assert_eq!(clean_component("..hidden. ", false), "hidden");
    }
    #[test]
    fn cuts_on_boundaries() {
        assert_eq!(cut("abcdef", 3), "abc");
        assert_eq!(cut("é\u{301}é", 4), "é\u{301}");
        assert_eq!(cut("é\u{301}é", 3), "");
    }
    #[test]
    fn unique() {
        let mut seen = HashSet::new();
        let a = unique_path(Path::new("d/Intro.dsf"), &mut seen);
        let b = unique_path(Path::new("d/intro.dsf"), &mut seen);
        assert_eq!(a, PathBuf::from("d/Intro.dsf"));
        assert_eq!(b, PathBuf::from("d/intro (2).dsf"));
    }
}
