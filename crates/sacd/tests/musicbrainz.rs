//! MusicBrainz lookup and cover art on the synthetic disc `testdata/full-text.iso`, with recorded
//! (here: built) responses instead of the live service. With `DSDTB_PYSACD_SRC` the files are also
//! compared byte for byte with pysacd's, which gets the same responses.

use dsd_toolbox_sacd::event::Event;
use dsd_toolbox_sacd::extract::FetchHandle;
use dsd_toolbox_sacd::id3;
use dsd_toolbox_sacd::musicbrainz::{self as mb, Replay};
use dsd_toolbox_sacd::source::{open_disc, Ctx, DiscSource};
use dsd_toolbox_sacd::{copy, CancelToken, Container, IsoSource, Options, Want};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn iso() -> PathBuf {
    let root = std::env::var_os("DSDTB_TESTDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata"));
    root.join("full-text.iso")
}

const RELEASE: &str = "0a1b2c3d-0000-4000-8000-000000000001";
const GROUP: &str = "0a1b2c3d-0000-4000-8000-000000000002";
const ARTIST: &str = "0a1b2c3d-0000-4000-8000-000000000003";
const JPEG: &[u8] = b"\xff\xd8\xff\xe0 a tiny front cover, not a real picture";

fn disc() -> (mb::DiscView, mb::AreaView) {
    let o = IsoSource(iso())
        .open(
            Want::Toc,
            &mut Ctx {
                cancel: &CancelToken::new(),
                events: &mut |_| {},
                workdir: &std::env::temp_dir(),
            },
        )
        .unwrap();
    let d = open_disc(&o.image).unwrap();
    (mb::disc_view(d.toc()), mb::area_view(&d.toc().areas[0]))
}

fn search_url(query: &str, limit: &str) -> String {
    format!(
        "{}/release?{}",
        mb::API,
        mb::urlencode(&[("query", query), ("limit", limit), ("fmt", "json")])
    )
}

/// The service's answers for the disc: a search by catalogue number finds one release, whose
/// medium has the disc's track count and lengths and the tracks' ISRCs; the Cover Art Archive has
/// the front cover (250 px) of the release.
fn service() -> Replay {
    let (d, a) = disc();
    let mut r = Replay::default();
    let found = json!({"releases": [{"id": RELEASE}]}).to_string().into_bytes();
    let none = json!({"releases": []}).to_string().into_bytes();
    for c in [&d.disc_catno, &d.album_catno] {
        let url = search_url(&format!("catno:\"{c}\""), "25");
        r.responses
            .insert(url, if *c == d.disc_catno { found.clone() } else { none.clone() });
    }
    if let Some(b) = &d.barcode {
        r.responses.insert(search_url(&format!("barcode:{b}"), "25"), none.clone());
    }
    let tracks: Vec<_> = a
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            json!({
                "id": format!("0a1b2c3d-0000-4000-8000-0000000001{:02}", i),
                "position": i + 1, "number": (i + 1).to_string(),
                "title": format!("MB Title {}", i + 1),
                "length": (t.seconds * 1000.0).round(),
                "artist-credit": [{"name": format!("MB Artist {}", i + 1), "joinphrase": "", "artist": {"id": ARTIST, "name": "x"}}],
                "recording": {"id": format!("0a1b2c3d-0000-4000-8000-0000000002{:02}", i), "title": "rec",
                              "length": (t.seconds * 1000.0).round(), "isrcs": t.isrc.iter().collect::<Vec<_>>()}
            })
        })
        .collect();
    let release = json!({
        "id": RELEASE, "title": "MB Album", "date": "2001-02-03", "country": "JP", "status": "Official",
        "barcode": "4988000000000",
        "artist-credit": [{"name": "MB Album Artist", "joinphrase": " & ", "artist": {"id": ARTIST, "name": "MB Album Artist"}},
                          {"name": "Guest", "joinphrase": "", "artist": {"id": GROUP, "name": "Guest"}}],
        "release-group": {"id": GROUP, "first-release-date": "2000", "primary-type": "Album"},
        "label-info": [{"catalog-number": "MB-CAT-1", "label": {"name": "MB Label"}}],
        "media": [{"format": "Hybrid SACD (SACD layer, 2 channels)", "position": 2, "tracks": tracks}]
    });
    r.responses.insert(
        format!(
            "{}/release/{RELEASE}?{}",
            mb::API,
            mb::urlencode(&[("inc", "artist-credits+labels+recordings+release-groups+isrcs"), ("fmt", "json")])
        ),
        release.to_string().into_bytes(),
    );
    r.responses
        .insert(format!("{}/release/{RELEASE}/front-250", mb::CAA), JPEG.to_vec());
    r
}

fn opts(out: &Path, fetch: &Arc<Replay>) -> Options {
    Options {
        output_dir: out.to_path_buf(),
        encoder: "pysacd 0.6.1".into(),
        musicbrainz: true,
        cover_size: "250".into(),
        fetch: Some(FetchHandle(Arc::clone(fetch) as Arc<dyn mb::Fetch>)),
        ..Options::default()
    }
}

fn files(dir: &Path) -> Vec<PathBuf> {
    fn walk(d: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else {
                out.push(p);
            }
        }
    }
    let mut v = Vec::new();
    walk(dir, &mut v);
    v.sort();
    v
}

fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
    files(dir)
        .into_iter()
        .map(|p| (p.strip_prefix(dir).unwrap().display().to_string(), std::fs::read(&p).unwrap()))
        .collect()
}

fn run(o: &Options) -> (Vec<Event>, dsd_toolbox_sacd::Report) {
    let mut ev = Vec::new();
    let r = copy(&IsoSource(iso()), o, &CancelToken::new(), &mut |e| ev.push(e)).unwrap();
    (ev, r)
}

fn has(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn the_matching_release_gives_names_tags_and_cover() {
    let r = Arc::new(service());
    let dir = tempfile::tempdir().unwrap();
    let (events, rep) = run(&opts(dir.path(), &r));
    assert_eq!((rep.files.len(), rep.exit_code()), (3, 0));
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::Note { message } if message.starts_with("MusicBrainz: MB Album"))));
    let names: Vec<String> = files(dir.path())
        .iter()
        .map(|p| p.strip_prefix(dir.path()).unwrap().display().to_string())
        .collect();
    assert!(
        names
            .iter()
            .any(|n| n == "MB Album Artist & Guest/MB Album [SACD]/01 - MB Title 1.dsf"),
        "{names:?}"
    );
    // the cover is saved once next to the tracks
    let cover = dir.path().join("MB Album Artist & Guest/MB Album [SACD]/cover.jpg");
    assert_eq!(std::fs::read(cover).unwrap(), JPEG);
    let dsf = dir.path().join("MB Album Artist & Guest/MB Album [SACD]/02 - MB Title 2.dsf");
    let raw = id3::read_dsf_tag(&dsf).unwrap();
    assert!(has(&raw, b"APIC"));
    let t = id3::read_id3(&raw);
    assert_eq!(t.first("ALBUM"), "MB Album");
    assert_eq!(t.first("TITLE"), "MB Title 2");
    assert_eq!(t.first("ARTIST"), "MB Artist 2");
    assert_eq!(t.first("MUSICBRAINZ_ALBUMID"), RELEASE);
    assert_eq!(t.first("MEDIA"), "Hybrid SACD (SACD layer, 2 channels)");
    assert_eq!(
        (t.first("TRACKNUMBER"), t.first("DISCNUMBER"), t.first("DISCTOTAL")),
        ("2", "1", "1")
    );
}

#[test]
fn requests_are_few_and_go_to_the_two_services_only() {
    let r = Arc::new(service());
    let dir = tempfile::tempdir().unwrap();
    run(&opts(dir.path(), &r));
    let asked = r.asked.lock().unwrap().clone();
    assert!(asked.iter().all(|u| u.starts_with(mb::API) || u.starts_with(mb::CAA)), "{asked:?}");
    // two catalogue searches (if the album catalogue number differs), one release lookup, one cover
    assert!(asked.len() <= 5, "{asked:?}");
    assert_eq!(asked.iter().filter(|u| u.contains("/front-")).count(), 1);
}

#[test]
fn cover_flags() {
    let r = Arc::new(service());
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    // not embedded, still saved
    run(&Options {
        cover: false,
        ..opts(a.path(), &r)
    });
    assert!(files(a.path()).iter().any(|p| p.ends_with("cover.jpg")));
    let dsf = files(a.path())
        .into_iter()
        .find(|p| p.extension().is_some_and(|e| e == "dsf"))
        .unwrap();
    assert!(!has(&id3::read_dsf_tag(&dsf).unwrap(), b"APIC"));
    // embedded, not saved
    run(&Options {
        cover_file: String::new(),
        ..opts(b.path(), &r)
    });
    assert!(!files(b.path()).iter().any(|p| p.ends_with("cover.jpg")));
    let dsf = files(b.path())
        .into_iter()
        .find(|p| p.extension().is_some_and(|e| e == "dsf"))
        .unwrap();
    assert!(has(&id3::read_dsf_tag(&dsf).unwrap(), b"APIC"));
}

#[test]
fn dsdiff_carries_the_cover_too() {
    let r = Arc::new(service());
    let dir = tempfile::tempdir().unwrap();
    run(&Options {
        container: Container::Dff,
        ..opts(dir.path(), &r)
    });
    let dff = files(dir.path())
        .into_iter()
        .find(|p| p.extension().is_some_and(|e| e == "dff"))
        .unwrap();
    assert!(has(&std::fs::read(dff).unwrap(), JPEG));
}

#[test]
fn no_match_or_no_service_gives_the_plain_copy() {
    let (plain, none, down) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let off = Arc::new(Replay::default());
    run(&Options {
        musicbrainz: false,
        ..opts(plain.path(), &off)
    });
    // searches find nothing
    let mut empty = Replay::default();
    let (d, _) = disc();
    for c in [&d.disc_catno, &d.album_catno] {
        empty.responses.insert(
            search_url(&format!("catno:\"{c}\""), "25"),
            json!({"releases": []}).to_string().into_bytes(),
        );
    }
    if let Some(b) = &d.barcode {
        empty.responses.insert(
            search_url(&format!("barcode:{b}"), "25"),
            json!({"releases": []}).to_string().into_bytes(),
        );
    }
    let (ev, _) = run(&opts(none.path(), &Arc::new(empty)));
    assert!(ev
        .iter()
        .any(|e| matches!(e, Event::Note { message } if message.contains("no confident match"))));
    assert_eq!(tree(plain.path()), tree(none.path()));
    // the service is unreachable: a warning, and the copy goes on
    let (ev, rep) = run(&opts(down.path(), &off));
    assert!(ev
        .iter()
        .any(|e| matches!(e, Event::Warning { message } if message.contains("lookup failed"))));
    assert_eq!(rep.exit_code(), 0);
    assert_eq!(tree(plain.path()), tree(down.path()));
}

#[test]
fn a_named_release_is_taken_without_searching() {
    let r = Arc::new(service());
    let dir = tempfile::tempdir().unwrap();
    run(&Options {
        mb_release: Some(RELEASE.to_uppercase()),
        ..opts(dir.path(), &r)
    });
    let asked = r.asked.lock().unwrap().clone();
    assert!(asked.iter().all(|u| !u.contains("query=")), "{asked:?}");
    let bad = Arc::new(service());
    let (ev, _) = run(&Options {
        mb_release: Some("not an id".into()),
        ..opts(tempfile::tempdir().unwrap().path(), &bad)
    });
    assert!(ev
        .iter()
        .any(|e| matches!(e, Event::Warning { message } if message.contains("not a MusicBrainz release id"))));
}

fn pysacd_src() -> Option<PathBuf> {
    std::env::var_os("DSDTB_PYSACD_SRC").map(PathBuf::from)
}

#[test]
fn files_are_byte_identical_with_pysacd_given_the_same_responses() {
    let Some(src) = pysacd_src() else {
        eprintln!("DSDTB_PYSACD_SRC not set: skipped");
        return;
    };
    let version = String::from_utf8(
        std::process::Command::new("python3")
            .args([
                "-I",
                "-c",
                "import sys; sys.path.insert(0, sys.argv[1]); import pysacd; print(pysacd.__version__)",
            ])
            .arg(&src)
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let r = service();
    let rec = tempfile::tempdir().unwrap();
    for (url, body) in &r.responses {
        std::fs::write(rec.path().join(mb::url_file_name(url)), body).unwrap();
    }
    let (ours, theirs, home) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    run(&Options {
        encoder: format!("pysacd {}", version.trim()),
        ..opts(ours.path(), &Arc::new(r))
    });
    let script = home.path().join("mb_oracle.py");
    std::fs::write(&script, include_str!("mb_oracle.py")).unwrap();
    let st = std::process::Command::new("python3")
        .arg("-I")
        .arg(script)
        .args(["convert", "--cover-size", "250", "-o"])
        .arg(theirs.path())
        .arg(iso())
        .env("DSDTB_PYSACD_SRC", &src)
        .env("MBREC", rec.path())
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .status()
        .unwrap();
    assert!(st.success());
    let (a, b) = (tree(ours.path()), tree(theirs.path()));
    assert_eq!(a.len(), 4, "three tracks and the cover");
    assert_eq!(
        a.iter().map(|x| &x.0).collect::<Vec<_>>(),
        b.iter().map(|x| &x.0).collect::<Vec<_>>()
    );
    for (x, y) in a.iter().zip(&b) {
        assert!(x.1 == y.1, "{} differs from pysacd", x.0);
    }
}
