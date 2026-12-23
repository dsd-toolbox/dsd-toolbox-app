//! Neutralising untrusted text (disc text, network input) before it becomes a tag, a file
//! name or terminal output. A port of pysacd's `safetext.py`, so names and tags match.
//!
//! Invisible characters are those of Unicode categories Cc, Cf, Cs, Co, Cn, Zl and Zp.

use unicode_general_category::{get_general_category as cat, GeneralCategory as G};
use unicode_normalization::UnicodeNormalization;

fn invisible(c: char) -> bool {
    matches!(
        cat(c),
        G::Control | G::Format | G::Surrogate | G::PrivateUse | G::Unassigned | G::LineSeparator | G::ParagraphSeparator
    )
}

/// Controls and line/paragraph separators become a space (words stay apart); the other
/// invisible characters vanish.
fn drop_invisible(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        if invisible(c) {
            if matches!(cat(c), G::Control | G::LineSeparator | G::ParagraphSeparator) {
                o.push(' ');
            }
        } else {
            o.push(c);
        }
    }
    o
}

/// Collapses runs of two or more whitespace characters to one space (Python `\s{2,}`).
pub(crate) fn collapse_ws(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut run = Vec::<char>::new();
    let flush = |run: &mut Vec<char>, o: &mut String| {
        match run.len() {
            0 => {}
            1 => o.push(run[0]),
            _ => o.push(' '),
        }
        run.clear();
    };
    for c in s.chars() {
        if c.is_whitespace() {
            run.push(c);
        } else {
            flush(&mut run, &mut o);
            o.push(c);
        }
    }
    flush(&mut run, &mut o);
    o
}

/// Text for tags: no invisible characters, NFC, every space a plain one, whitespace
/// collapsed, trimmed.
// DEDUP: pysacd's safetext (Python) is the other copy; it goes with pysacd. Any text cleaning for
// names or tags in crates/core should use this module.
pub fn clean_text(s: &str) -> String {
    let s: String = drop_invisible(s).nfc().collect();
    let s: String = if s.is_ascii() {
        s
    } else {
        s.chars()
            .map(|c| if c != ' ' && cat(c) == G::SpaceSeparator { ' ' } else { c })
            .collect()
    };
    collapse_ws(&s).trim().to_string()
}

const NAME_UNSAFE: &str = "`$|;<>";

/// One path component that is safe to create and to handle in scripts. Never `""`, `.` or `..`.
pub fn name_component(s: &str) -> String {
    let s = clean_text(s).replace(['/', '\\'], "-");
    let s: String = s.chars().map(|c| if NAME_UNSAFE.contains(c) { '_' } else { c }).collect();
    let s = s.trim_start_matches(['.', ' ']).trim_end().to_string();
    let s = if s.starts_with('-') { format!("_{s}") } else { s };
    if s.is_empty() {
        "_".into()
    } else {
        s
    }
}

/// Text for the terminal: invisible characters become visible escapes.
pub fn for_terminal(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        if invisible(c) {
            let n = c as u32;
            if n < 0x100 {
                o.push_str(&format!("\\x{n:02x}"));
            } else if n < 0x10000 {
                o.push_str(&format!("\\u{n:04x}"));
            } else {
                o.push_str(&format!("\\U{n:08x}"));
            }
        } else {
            o.push(c);
        }
    }
    o
}

/// Windows device names, reserved with any extension: `CON`, `nul.txt`, `COM1`, `COM¹`.
pub(crate) fn is_windows_device(s: &str) -> bool {
    let stem = s.split('.').next().unwrap_or("").trim_end_matches([' ', '.']);
    let u = stem.to_uppercase();
    let rest = |p: &str| {
        u.strip_prefix(p)
            .map(|r| r.chars().count() == 1 && r.chars().all(|c| c.is_ascii_digit() || matches!(c, '¹' | '²' | '³')))
            .unwrap_or(false)
    };
    matches!(u.as_str(), "CON" | "PRN" | "AUX" | "NUL") || rest("COM") || rest("LPT")
}

/// Removes invisible characters (controls and line separators become a space) and changes
/// nothing else: pysacd's `strip_controls`, for the sacd_extract-compatible paths.
pub fn strip_controls(s: &str) -> String {
    drop_invisible(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans() {
        assert_eq!(clean_text("  a\u{0}b\u{200b}c\u{3000}\u{3000}d \n"), "a bc d");
        assert_eq!(name_component("../x"), "_-x");
        assert_eq!(name_component("-rf"), "_-rf");
        assert_eq!(name_component("a/b$"), "a-b_");
        assert_eq!(name_component(""), "_");
        assert_eq!(name_component("..."), "_");
    }
    #[test]
    fn devices() {
        assert!(is_windows_device("CON"));
        assert!(is_windows_device("nul.txt"));
        assert!(is_windows_device("COM1 ."));
        assert!(!is_windows_device("COM10"));
    }
}
