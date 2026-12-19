//! Copying the synthetic disc `testdata/full-text.iso` (CC0): names, tags, containers, events,
//! cancel, collisions and the PS3 path through the simulator. With `DSDTB_PYSACD_SRC` set to a
//! pysacd source tree (with its engine built) the output is also compared byte for byte with
//! pysacd's.

use dsd_toolbox_sacd::event::Event;
use dsd_toolbox_sacd::id3;
use dsd_toolbox_sacd::ps3::sim::{SimOptions, Simulator};
use dsd_toolbox_sacd::source::{open_disc, Ctx, DiscSource};
use dsd_toolbox_sacd::{copy, read_info, CancelToken, Container, Error, IsoSource, Options, Ps3Source, Want};
use std::path::{Path, PathBuf};

fn iso() -> PathBuf {
    // DSDTB_TESTDATA: where testdata/ is, when the test binary built elsewhere runs here
    let root = std::env::var_os("DSDTB_TESTDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata"));
    root.join("full-text.iso")
}

fn opts(out: &Path) -> Options {
    Options {
        output_dir: out.to_path_buf(),
        encoder: "pysacd 0.6.1".into(),
        ..Options::default()
    }
}

fn run(o: &Options) -> (Vec<Event>, dsd_toolbox_sacd::Result<dsd_toolbox_sacd::Report>) {
    let mut events = Vec::new();
    let r = copy(&IsoSource(iso()), o, &CancelToken::new(), &mut |e| events.push(e));
    (events, r)
}

fn files(dir: &Path) -> Vec<PathBuf> {
    fn walk(d: &Path, out: &mut Vec<PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else {
                    out.push(p);
                }
            }
        }
    }
    let mut v = Vec::new();
    walk(dir, &mut v);
    v.sort();
    v
}

#[test]
fn dsf_names_and_tags_as_pysacd() {
    let dir = tempfile::tempdir().unwrap();
    let (events, r) = run(&opts(dir.path()));
    let rep = r.unwrap();
    assert_eq!((rep.files.len(), rep.failed, rep.exit_code()), (3, 0, 0));
    let names: Vec<String> = files(dir.path())
        .iter()
        .map(|p| p.strip_prefix(dir.path()).unwrap().display().to_string())
        .collect();
    assert_eq!(
        names,
        [
            "Album artist/Album title [SACD]/01 - Title 1.dsf",
            "Album artist/Album title [SACD]/02 - Title 2.dsf",
            "Album artist/Album title [SACD]/03 - Track 3 title, second item.dsf"
        ]
    );
    let f = &rep.files[2];
    let bytes = std::fs::read(f).unwrap();
    assert_eq!(&bytes[..4], b"DSD ");
    let tags = id3::read_id3(&id3::read_dsf_tag(f).unwrap());
    assert_eq!(tags.first("TITLE"), "Track 3 title, second item");
    assert_eq!(tags.first("ALBUM"), "Album title");
    assert_eq!(tags.first("ALBUMARTIST"), "Album artist");
    assert_eq!(tags.first("ARTIST"), "Performer 3");
    assert_eq!((tags.first("TRACKNUMBER"), tags.first("TRACKTOTAL")), ("3", "3"));
    assert_eq!(tags.first("DISCNUMBER"), "1");
    assert_eq!(tags.first("DATE"), "1999-12-31");
    assert_eq!(tags.first("CATALOGNUMBER"), "DISC-CAT-0042");
    assert_eq!(tags.first("MEDIA"), "Hybrid SACD");
    assert_eq!(tags.first("ENCODER"), "pysacd 0.6.1");
    // events: a plan, a start and end per track, progress up to 100, done
    assert!(matches!(events.first(), Some(Event::Plan { tracks: 3, .. })));
    assert_eq!(events.iter().filter(|e| matches!(e, Event::TrackStart { .. })).count(), 3);
    assert_eq!(events.iter().filter(|e| matches!(e, Event::TrackDone { .. })).count(), 3);
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::Progress { percent, .. } if *percent >= 100.0)));
    assert!(matches!(events.last(), Some(Event::Done { files: 3, .. })));
    let j = events[0].to_json();
    assert!(j.starts_with("{\"event\":\"plan\""), "{j}");
}

#[test]
fn id3_version_4_and_custom_templates() {
    let dir = tempfile::tempdir().unwrap();
    let mut o = opts(dir.path());
    o.id3_version = 4;
    o.dir_template = "{year}".into();
    o.file_template = "{tracknumber:03d}_{title}".into();
    o.tracks = vec![2];
    let rep = run(&o).1.unwrap();
    assert_eq!(rep.files.len(), 1);
    assert_eq!(
        rep.files[0].strip_prefix(dir.path()).unwrap().to_str().unwrap(),
        "1999/002_Title 2.dsf"
    );
    let t = id3::read_dsf_tag(&rep.files[0]).unwrap();
    assert_eq!(&t[..4], b"ID3\x04");
    assert_eq!(id3::read_id3(&t).first("TITLE"), "Title 2");
}

#[test]
fn dff_and_dff_dst_containers() {
    for (c, label) in [(Container::Dff, "dff"), (Container::DffDst, "dff-dst")] {
        let dir = tempfile::tempdir().unwrap();
        let mut o = opts(dir.path());
        o.container = c;
        o.tracks = vec![1, 3];
        let (events, r) = run(&o);
        let rep = r.unwrap();
        assert_eq!(rep.files.len(), 2, "{label}");
        let b = std::fs::read(&rep.files[0]).unwrap();
        assert_eq!(&b[..4], b"FRM8", "{label}");
        assert_eq!(&b[12..16], b"DSD ", "{label}");
        assert!(rep.files[0].extension().unwrap() == "dff");
        let has_id3 = b.windows(4).any(|w| w == b"ID3 ");
        assert!(has_id3, "{label}: ID3 chunk");
        // the disc is plain DSD: DST kept is a warning and DSD
        assert_eq!(events.iter().any(|e| matches!(e, Event::Warning { .. })), c == Container::DffDst);
    }
}

#[test]
fn existing_files_are_kept_unless_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let o = opts(dir.path());
    let first = run(&o).1.unwrap();
    let marker = &first.files[0];
    std::fs::write(marker, b"mine").unwrap();
    let again = run(&o).1.unwrap();
    assert_eq!((again.files.len(), again.skipped), (0, 3));
    assert_eq!(std::fs::read(marker).unwrap(), b"mine");
    let mut o2 = o.clone();
    o2.overwrite = true;
    let third = run(&o2).1.unwrap();
    assert_eq!(third.files.len(), 3);
    assert_eq!(&std::fs::read(marker).unwrap()[..4], b"DSD ");
}

#[test]
fn the_report_counts_skipped_replaced_and_kept_files() {
    let dir = tempfile::tempdir().unwrap();
    let o = opts(dir.path());
    let first = run(&o).1.unwrap();
    assert_eq!((first.files.len(), first.replaced, first.skipped_existing), (3, 0, 0));
    // skip: nothing is written, all three are counted as already there
    let skip = run(&o).1.unwrap();
    assert_eq!((skip.files.len(), skip.skipped, skip.skipped_existing), (0, 3, 3));
    // replace: all three are written over the old ones
    let mut r = o.clone();
    r.overwrite = true;
    let rep = run(&r).1.unwrap();
    assert_eq!((rep.files.len(), rep.replaced, rep.skipped), (3, 3, 0));
    // keep both: the old files stay and the new ones are "name (2)"
    let before = files(dir.path());
    let mut k = o.clone();
    k.keep_both = true;
    let both = run(&k).1.unwrap();
    assert_eq!((both.files.len(), both.replaced, both.skipped), (3, 0, 0));
    assert!(both
        .files
        .iter()
        .all(|f| f.file_name().unwrap().to_string_lossy().contains(" (2).dsf")));
    assert_eq!(files(dir.path()).len(), before.len() + 3);
    for f in &before {
        assert!(f.exists());
    }
}

#[test]
fn dry_run_plans_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut o = opts(dir.path());
    o.dry_run = true;
    let rep = run(&o).1.unwrap();
    assert_eq!(rep.planned.len(), 3);
    assert!(files(dir.path()).is_empty());
}

#[test]
fn cancel_removes_partial_files() {
    let dir = tempfile::tempdir().unwrap();
    let cancel = CancelToken::new();
    let c2 = cancel.clone();
    let r = copy(&IsoSource(iso()), &opts(dir.path()), &cancel, &mut |e| {
        if matches!(e, Event::TrackStart { .. }) {
            c2.cancel();
        }
    });
    assert!(matches!(r, Err(Error::Cancelled)));
    assert!(files(dir.path()).is_empty(), "{:?}", files(dir.path()));
}

#[test]
fn another_disc_in_the_folder_gets_its_own_folder() {
    let dir = tempfile::tempdir().unwrap();
    let album = dir.path().join("Album artist/Album title [SACD]");
    std::fs::create_dir_all(&album).unwrap();
    // a DSF of another disc: catalogue number OTHER-1
    let mut tags = dsd_toolbox_sacd::tags::Tags::default();
    tags.put("CATALOGNUMBER", ["OTHER-1"]);
    tags.put("ALBUM", ["Other"]);
    let tag = id3::id3_bytes(&tags, None, 3);
    let mut f = b"DSD ".to_vec();
    f.extend_from_slice(&28u64.to_le_bytes());
    f.extend_from_slice(&(28 + tag.len() as u64).to_le_bytes());
    f.extend_from_slice(&28u64.to_le_bytes());
    f.extend_from_slice(&tag);
    std::fs::write(album.join("01 - Title 1.dsf"), &f).unwrap();
    let (events, r) = run(&opts(dir.path()));
    let rep = r.unwrap();
    assert_eq!(rep.files.len(), 3);
    assert!(
        rep.files[0].display().to_string().contains("Album title [SACD] [DISC-CAT-0042]"),
        "{:?}",
        rep.files[0]
    );
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::Warning { message } if message.contains("already holds a different disc"))));
    assert_eq!(std::fs::read(album.join("01 - Title 1.dsf")).unwrap(), f);
}

#[test]
fn info_lists_areas_and_tracks() {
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
    let info = read_info(&o.image).unwrap();
    assert_eq!(info.album_title, "Album title");
    assert_eq!(info.catalog_number, "DISC-CAT-0042");
    assert_eq!(info.areas.len(), 1);
    assert_eq!(
        (info.areas[0].area, info.areas[0].coding, info.areas[0].tracks.len()),
        ("stereo", "DSD", 3)
    );
    assert_eq!(info.areas[0].tracks[2].title, "Track 3 title, second item");
    assert!(open_disc(&o.image).is_ok());
}

fn simulator() -> Simulator {
    let toc_areas = {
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
        d.toc()
            .areas
            .iter()
            .map(|a| (i64::from(a.audio_start_lsn), i64::from(a.audio_end_lsn)))
            .collect::<Vec<_>>()
    };
    let mut so = SimOptions::new(iso());
    so.bind = "127.0.0.1:0".parse().unwrap();
    so.areas = toc_areas;
    Simulator::start(so).unwrap()
}

#[test]
fn ps3_simulator_gives_the_same_files_as_the_iso() {
    let sim = simulator();
    let (host, port) = (sim.address.ip().to_string(), sim.address.port());

    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let mut events = Vec::new();
    let rep = copy(&Ps3Source::new(&host, port), &opts(a.path()), &CancelToken::new(), &mut |e| {
        events.push(e)
    })
    .unwrap();
    assert_eq!(rep.files.len(), 3);
    assert!(events.iter().any(|e| matches!(e, Event::Network { stage: "copying", .. })));
    assert!(events.iter().any(|e| matches!(e, Event::Network { stage: "done", .. })));
    run(&opts(b.path())).1.unwrap();
    let (fa, fb) = (files(a.path()), files(b.path()));
    assert_eq!(fa.len(), fb.len());
    for (x, y) in fa.iter().zip(&fb) {
        assert_eq!(x.strip_prefix(a.path()).unwrap(), y.strip_prefix(b.path()).unwrap());
        assert_eq!(std::fs::read(x).unwrap(), std::fs::read(y).unwrap());
    }
    // no temporary copy is left in the output folder
    assert!(files(a.path())
        .iter()
        .all(|p| !p.file_name().unwrap().to_string_lossy().contains("remote.iso")));
    // the TOC of the disc in the PS3, without copying the audio
    let o = Ps3Source::new(&host, port)
        .open(
            Want::Toc,
            &mut Ctx {
                cancel: &CancelToken::new(),
                events: &mut |_| {},
                workdir: a.path(),
            },
        )
        .unwrap();
    assert_eq!(read_info(&o.image).unwrap().areas[0].tracks.len(), 3);
}

#[test]
fn ps3_cancel_stops_the_network_copy() {
    let sim = simulator();
    let dir = tempfile::tempdir().unwrap();
    let cancel = CancelToken::new();
    let c2 = cancel.clone();
    let r = copy(
        &Ps3Source::new(&sim.address.ip().to_string(), sim.address.port()),
        &opts(dir.path()),
        &cancel,
        &mut |e| {
            if matches!(e, Event::Network { stage: "copying", .. }) {
                c2.cancel();
            }
        },
    );
    assert!(matches!(r, Err(Error::Cancelled)), "{r:?}");
    assert!(files(dir.path()).is_empty());
}

/// A disc whose audio sectors from LSN `bad.0` to `bad.1` cannot be read.
struct Damaged {
    bad: (u64, u64),
}

struct DamagedImage {
    file: std::fs::File,
    bad: (u64, u64),
}

impl scarletbook::ReadAt for DamagedImage {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        let (first, last) = (offset / 2048, (offset + buf.len() as u64 - 1) / 2048);
        if last >= self.bad.0 && first < self.bad.1 {
            return Err(std::io::Error::other("medium error"));
        }
        scarletbook::ReadAt::read_at(&self.file, offset, buf)
    }
    fn size(&self) -> std::io::Result<u64> {
        scarletbook::ReadAt::size(&self.file)
    }
}

impl DiscSource for Damaged {
    fn label(&self) -> String {
        "damaged".into()
    }
    fn open(&self, _want: Want, _ctx: &mut Ctx) -> dsd_toolbox_sacd::Result<dsd_toolbox_sacd::source::Opened> {
        let file = std::fs::File::open(iso())?;
        Ok(dsd_toolbox_sacd::source::Opened::new(
            std::sync::Arc::new(DamagedImage { file, bad: self.bad }),
            "damaged",
        ))
    }
}

#[test]
fn unreadable_sectors_stop_a_copy_unless_salvage() {
    let src = Damaged { bad: (555, 558) };
    let dir = tempfile::tempdir().unwrap();
    let r = copy(&src, &opts(dir.path()), &CancelToken::new(), &mut |_| {});
    assert!(r.is_err() || r.as_ref().is_ok_and(|r| r.failed > 0), "{r:?}");
    let dir = tempfile::tempdir().unwrap();
    let mut o = opts(dir.path());
    o.salvage = true;
    let mut gaps = Vec::new();
    let rep = copy(&src, &o, &CancelToken::new(), &mut |e| {
        if let Event::Gap { gap } = e {
            gaps.push(gap);
        }
    })
    .unwrap();
    assert_eq!(rep.files.len(), 3);
    assert_eq!(rep.exit_code(), 3);
    assert!(!gaps.is_empty());
    assert!(gaps.iter().all(|g| g.kind == "unreadable" || g.kind == "missing"), "{gaps:?}");
    assert_eq!(gaps, rep.gaps);
}

#[test]
fn a_truncated_image_is_filled_with_silence_and_reported() {
    let dir = tempfile::tempdir().unwrap();
    let cut = dir.path().join("cut.iso");
    let data = std::fs::read(iso()).unwrap();
    std::fs::write(&cut, &data[..556 * 2048]).unwrap();
    let out = dir.path().join("out");
    let mut o = opts(&out);
    let mut events = Vec::new();
    let rep = copy(&IsoSource(cut.clone()), &o, &CancelToken::new(), &mut |e| events.push(e)).unwrap();
    // without salvage: written with a warning, exit status 0, as pysacd
    assert_eq!((rep.files.len(), rep.exit_code()), (3, 0));
    assert!(events.iter().any(|e| matches!(
        e,
        Event::TrackDone {
            number: 3,
            missing_frames: 2,
            ..
        }
    )));
    assert!(rep.gaps.is_empty());
    o.salvage = true;
    o.overwrite = true;
    let rep = copy(&IsoSource(cut), &o, &CancelToken::new(), &mut |_| {}).unwrap();
    assert_eq!(rep.exit_code(), 3);
    assert_eq!(rep.gaps.len(), 1);
    assert_eq!((rep.gaps[0].track, rep.gaps[0].kind), (3, "missing"));
    assert!(
        rep.gaps[0].describe().contains("00:00:02-00:00:03 (frame 2, 2 frames"),
        "{}",
        rep.gaps[0].describe()
    );
}

// ---------------------------------------------------------------- against pysacd

fn pysacd_src() -> Option<PathBuf> {
    std::env::var_os("DSDTB_PYSACD_SRC").map(PathBuf::from)
}

/// The version of the pysacd under test: it is in the ENCODER tag.
fn pysacd_version(src: &Path) -> String {
    let out = std::process::Command::new("python3")
        .args([
            "-I",
            "-c",
            "import sys; sys.path.insert(0, sys.argv[1]); import pysacd; print(pysacd.__version__)",
        ])
        .arg(src)
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
    files(dir)
        .into_iter()
        .map(|p| (p.strip_prefix(dir).unwrap().display().to_string(), std::fs::read(&p).unwrap()))
        .collect()
}

#[test]
fn dsf_is_byte_identical_with_pysacd() {
    let Some(src) = pysacd_src() else {
        eprintln!("DSDTB_PYSACD_SRC not set: skipped");
        return;
    };
    let (ours, theirs, home) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let mut o = opts(ours.path());
    o.encoder = format!("pysacd {}", pysacd_version(&src));
    run(&o).1.unwrap();
    let st = std::process::Command::new("python3")
        .args(["-m", "pysacd", "convert", "--no-musicbrainz", "--no-cover", "-o"])
        .arg(theirs.path())
        .arg(iso())
        .env("PYTHONPATH", &src)
        .env("HOME", home.path())
        .status()
        .unwrap();
    assert!(st.success());
    let (a, b) = (tree(ours.path()), tree(theirs.path()));
    assert_eq!(a.len(), 3);
    assert_eq!(
        a.iter().map(|x| &x.0).collect::<Vec<_>>(),
        b.iter().map(|x| &x.0).collect::<Vec<_>>()
    );
    for (x, y) in a.iter().zip(&b) {
        assert!(x.1 == y.1, "{} differs from pysacd", x.0);
    }
}

#[test]
fn dff_is_byte_identical_with_pysacd_extract_but_for_the_time() {
    let Some(src) = pysacd_src() else {
        return;
    };
    for (c, flag) in [(Container::Dff, Some("-c")), (Container::DffDst, None)] {
        let (ours, theirs, home) = (
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
        );
        let mut o = opts(ours.path());
        o.encoder = format!("pysacd {}", pysacd_version(&src));
        o.container = c;
        run(&o).1.unwrap();
        let mut cmd = std::process::Command::new("python3");
        cmd.args(["-m", "pysacd.extract", "-p", "--templates", "--no-cfg", "-o"])
            .arg(theirs.path())
            .arg("-i")
            .arg(iso());
        if let Some(f) = flag {
            cmd.arg(f);
        }
        let st = cmd
            .env("PYTHONPATH", &src)
            .env("HOME", home.path())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(st.success());
        let (a, b) = (tree(ours.path()), tree(theirs.path()));
        assert_eq!(a.len(), 3);
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x.0, y.0);
            assert_eq!(x.1.len(), y.1.len(), "{}", x.0);
            // the file-history comment holds the time of the run: 5 bytes after "\x00\x03\x00\x02\x00\x00\x00"
            let diffs: Vec<usize> = (0..x.1.len()).filter(|&i| x.1[i] != y.1[i]).collect();
            let comt = x.1.windows(4).position(|w| w == b"COMT").unwrap();
            assert!(
                diffs.iter().all(|&i| i > comt && i < comt + 120),
                "{}: differs outside the comment time: {:?}",
                x.0,
                &diffs[..diffs.len().min(8)]
            );
        }
    }
}

#[test]
fn a_late_track_copied_provisionally_equals_the_exact_copy() {
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let late = |dir: &Path, exact: bool| {
        let o = Options {
            tracks: vec![3],
            exact,
            seek_min_gap: Some(0),
            ..opts(dir)
        };
        let (_, r) = run(&o);
        r.unwrap()
    };
    let (ra, rb) = (late(a.path(), false), late(b.path(), true));
    assert!(ra.provisional && !rb.provisional);
    assert_eq!(ra.refuted_from, None, "a well-formed disc confirms the provisional start");
    assert_eq!((ra.exit_code(), rb.exit_code()), (0, 0));
    let (fa, fb) = (files(a.path()), files(b.path()));
    assert_eq!(fa.len(), 1);
    assert_eq!(std::fs::read(&fa[0]).unwrap(), std::fs::read(&fb[0]).unwrap());
}

#[test]
fn another_disc_in_the_folder_is_found_in_a_dsdiff_file_too() {
    let dir = tempfile::tempdir().unwrap();
    let album = dir.path().join("Album artist/Album title [SACD]");
    std::fs::create_dir_all(&album).unwrap();
    let mut tags = dsd_toolbox_sacd::tags::Tags::default();
    tags.put("CATALOGNUMBER", ["OTHER-1"]);
    tags.put("ALBUM", ["Other"]);
    let tag = id3::id3_bytes(&tags, None, 3);
    // FRM8 { "DSD ", a small chunk, "ID3 " }
    let mut body = b"DSD ".to_vec();
    body.extend_from_slice(b"FVER");
    body.extend_from_slice(&4u64.to_be_bytes());
    body.extend_from_slice(&[1, 5, 0, 0]);
    body.extend_from_slice(b"ID3 ");
    body.extend_from_slice(&(tag.len() as u64).to_be_bytes());
    body.extend_from_slice(&tag);
    if tag.len() % 2 == 1 {
        body.push(0);
    }
    let mut f = b"FRM8".to_vec();
    f.extend_from_slice(&(body.len() as u64).to_be_bytes());
    f.extend_from_slice(&body);
    std::fs::write(album.join("01 - Title 1.dff"), &f).unwrap();
    assert_eq!(
        id3::read_id3(&id3::read_dff_tag(&album.join("01 - Title 1.dff")).unwrap()).first("CATALOGNUMBER"),
        "OTHER-1"
    );
    let (events, r) = run(&Options {
        container: Container::Dff,
        ..opts(dir.path())
    });
    let rep = r.unwrap();
    assert!(
        rep.files[0].display().to_string().contains("Album title [SACD] [DISC-CAT-0042]"),
        "{:?}",
        rep.files[0]
    );
    assert!(events
        .iter()
        .any(|e| matches!(e, Event::Warning { message } if message.contains("already holds a different disc"))));
    assert_eq!(std::fs::read(album.join("01 - Title 1.dff")).unwrap(), f);
}
