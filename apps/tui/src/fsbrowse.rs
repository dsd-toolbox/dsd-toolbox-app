//! Tiny file browser and Tab completion helpers (std only, no file dialog).

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    Dsd,
    DsdPcm,
    Iso,
    DirsOnly,
}

fn matches(name: &str, f: Filter) -> bool {
    let l = name.to_lowercase();
    match f {
        Filter::Dsd => l.ends_with(".dsf") || l.ends_with(".dff"),
        Filter::DsdPcm => l.ends_with(".dsf") || l.ends_with(".dff") || l.ends_with(".wav") || l.ends_with(".flac"),
        Filter::Iso => l.ends_with(".iso"),
        Filter::DirsOnly => false,
    }
}

pub fn list(dir: &Path, f: Filter) -> Vec<Entry> {
    let mut dirs = vec![];
    let mut files = vec![];
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let md = e.metadata();
            let is_dir = e.path().is_dir();
            let size = md.map(|m| m.len()).unwrap_or(0);
            if is_dir {
                dirs.push(Entry { name, is_dir, size });
            } else if matches(&name, f) {
                files.push(Entry { name, is_dir, size });
            }
        }
    }
    dirs.sort_by_key(|e| e.name.to_lowercase());
    files.sort_by_key(|e| e.name.to_lowercase());
    let mut out = vec![Entry {
        name: "..".into(),
        is_dir: true,
        size: 0,
    }];
    out.extend(dirs);
    out.extend(files);
    out
}

pub fn expand(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix('~') {
        if let Some(h) = dirs::home_dir() {
            return PathBuf::from(format!("{}{}", h.display(), rest));
        }
    }
    PathBuf::from(p)
}

/// Complete the last path component. Single match completes fully (dirs get a trailing slash),
/// several matches complete to the longest common prefix.
pub fn complete(input: &str, f: Filter) -> String {
    let (dir_part, prefix) = match input.rfind('/') {
        Some(i) => (&input[..=i], &input[i + 1..]),
        None => ("", input),
    };
    let dir = if dir_part.is_empty() {
        PathBuf::from(".")
    } else {
        expand(dir_part)
    };
    let cands: Vec<Entry> = list(&dir, f)
        .into_iter()
        .filter(|e| e.name != ".." && e.name.starts_with(prefix))
        .collect();
    match cands.len() {
        0 => input.to_string(),
        1 => format!("{}{}{}", dir_part, cands[0].name, if cands[0].is_dir { "/" } else { "" }),
        _ => {
            let mut common = cands[0].name.clone();
            for c in &cands[1..] {
                let n = common.chars().zip(c.name.chars()).take_while(|(a, b)| a == b).count();
                common = common.chars().take(n).collect();
            }
            format!("{}{}", dir_part, common)
        }
    }
}
