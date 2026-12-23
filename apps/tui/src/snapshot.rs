//! `--dump DIR [files]` renders every page to text with ratatui's TestBackend (no terminal needed).
use crate::app::App;
use crate::ui;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use std::fmt::Write;

fn text(t: &Terminal<TestBackend>) -> String {
    let buf = t.backend().buffer();
    let mut s = String::new();
    for y in 0..buf.area.height {
        let mut line = String::new();
        for x in 0..buf.area.width {
            line.push_str(buf[(x, y)].symbol());
        }
        let _ = writeln!(s, "{}", line.trim_end());
    }
    s
}

fn k(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = match c {
            '\n' => KeyCode::Enter,
            '\t' => KeyCode::Tab,
            '\x1b' => KeyCode::Esc,
            '↓' => KeyCode::Down,
            '↑' => KeyCode::Up,
            '←' => KeyCode::Left,
            '→' => KeyCode::Right,
            '⇤' => KeyCode::Home,
            '\x01' => {
                app.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL));
                continue;
            }
            '\x15' => {
                app.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
                continue;
            }
            c => KeyCode::Char(c),
        };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

/// Let the work finish: the fake engine is driven by simulated time, the real one by wall-clock time.
pub fn settle(app: &mut App, demo: bool, sim_ms: u64) {
    if demo {
        app.tick(sim_ms);
        return;
    }
    let t0 = std::time::Instant::now();
    loop {
        std::thread::sleep(std::time::Duration::from_millis(30));
        app.tick(30);
        if !app.model.busy() || t0.elapsed().as_secs() > 120 {
            break;
        }
    }
}

pub fn dump(dir: &str, files: &[String], ascii: bool, demo: bool) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let iso = files.iter().find(|f| f.to_lowercase().ends_with(".iso")).cloned();
    let files: Vec<String> = files.iter().filter(|f| !f.to_lowercase().ends_with(".iso")).cloned().collect();
    if let Some(f) = files.first().and_then(|f| std::path::Path::new(f).parent()) {
        std::env::set_var("DSD_TUI_START", f);
    }
    let engine: Box<dyn crate::engine::Engine> = if demo {
        Box::new(crate::engine::FakeEngine::new())
    } else {
        Box::new(crate::core_engine::CoreEngine::new())
    };
    let mut app = crate::build_app(engine, &files, ascii);
    app.model.out_dir =
        std::env::var("DSD_TUI_OUT").unwrap_or_else(|_| format!("{}/dsd-toolbox-tui-shots", std::env::temp_dir().display()));
    let out = |name: &str, w: u16, h: u16, app: &mut App| -> std::io::Result<()> {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| ui::draw(f, app)).unwrap();
        std::fs::write(
            format!("{}/{}-{}x{}{}.txt", dir, name, w, h, if ascii { "-ascii" } else { "" }),
            text(&t),
        )
    };
    // Copy a disc
    out("1-disc-empty", 100, 30, &mut app)?;
    if let Some(iso) = &iso {
        std::env::set_var("DSD_TUI_START", std::path::Path::new(iso).parent().unwrap());
        k(&mut app, "i");
        out("1-disc-iso-browser", 100, 30, &mut app)?;
        k(&mut app, "/");
        k(&mut app, &format!("\x15{}", iso));
        k(&mut app, "\n");
        settle(&mut app, demo, 1000);
        out("1-disc-iso", 100, 30, &mut app)?;
        k(&mut app, "\n");
        settle(&mut app, demo, 3000);
        out("1-disc-iso-copied", 100, 30, &mut app)?;
    }
    k(&mut app, "t");
    out("1-disc-ps3", 100, 30, &mut app)?;
    k(&mut app, "e");
    out("1-disc-ps3-edit", 100, 30, &mut app)?;
    k(&mut app, "\x1b");
    k(&mut app, "c");
    settle(&mut app, demo, 1000);
    out("1-disc-ps3-connect", 100, 30, &mut app)?;
    if demo {
        k(&mut app, "\n");
        app.tick(3000);
        out("1-disc-copying", 100, 30, &mut app)?;
        out("1-disc-connected", 80, 24, &mut app)?;
        k(&mut app, "x");
    }
    // Convert
    k(&mut app, "2");
    out("2-convert", 100, 30, &mut app)?;
    out("2-convert", 80, 24, &mut app)?;
    k(&mut app, "s");
    if demo {
        app.tick(1400);
    } else {
        for _ in 0..12 {
            std::thread::sleep(std::time::Duration::from_millis(40));
            app.tick(40);
        }
    }
    out("2-convert-running", 100, 30, &mut app)?;
    k(&mut app, "a");
    out("2-convert-browser", 100, 30, &mut app)?;
    k(&mut app, " ↓↓");
    out("2-convert-browser-marked", 100, 30, &mut app)?;
    k(&mut app, "\x1b");
    k(&mut app, "o");
    out("2-convert-outfolder", 100, 30, &mut app)?;
    k(&mut app, "\x1b");
    // Upsample
    k(&mut app, "3");
    k(&mut app, "s");
    if demo {
        app.tick(1200);
    } else {
        for _ in 0..12 {
            std::thread::sleep(std::time::Duration::from_millis(40));
            app.tick(40);
        }
    }
    out("3-upsample", 100, 30, &mut app)?;
    // Results (finish everything)
    settle(&mut app, demo, 20_000);
    k(&mut app, "2");
    out("2-convert-done", 100, 30, &mut app)?;
    k(&mut app, "5");
    out("5-results", 100, 30, &mut app)?;
    // Measure
    k(&mut app, "4");
    out("4-measure", 100, 30, &mut app)?;
    k(&mut app, "r");
    if demo {
        app.tick(4000);
        out("4-measure-running", 100, 30, &mut app)?;
        app.tick(7000);
    } else {
        settle(&mut app, demo, 0);
    }
    out("4-measure-done", 100, 30, &mut app)?;
    k(&mut app, "?");
    out("help", 100, 30, &mut app)?;
    k(&mut app, "x");
    // navigation focus
    k(&mut app, "\t");
    out("nav-focus", 100, 30, &mut app)?;
    out("tiny", 60, 20, &mut app)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::FakeEngine;
    use crate::model::State;

    const TESTDATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata");
    static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn fake_app() -> App {
        crate::build_app(Box::new(FakeEngine::new()), &[], false)
    }

    #[test]
    fn browse_complete_and_add() {
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let td = TESTDATA;
        std::env::set_var("DSD_TUI_START", td);
        let mut app = fake_app();
        k(&mut app, "2a/");
        k(&mut app, "test-stereo-dsd64-4\t");
        if let crate::app::Overlay::Browser(b) = &app.overlay {
            assert!(b.input.text.ends_with("test-stereo-dsd64-440hz.dsf"), "{}", b.input.text);
        } else {
            panic!("no browser");
        }
        k(&mut app, "\n");
        assert_eq!(app.model.convert.files.len(), 1);
        k(&mut app, "\x1bs");
        app.tick(10_000);
        assert_eq!(app.model.results.len(), 1);
    }

    #[test]
    fn path_input_cursor_moves() {
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("DSD_TUI_START", "/");
        let mut app = fake_app();
        k(&mut app, "2a/abd←");
        k(&mut app, "c");
        if let crate::app::Overlay::Browser(b) = &app.overlay {
            assert!(b.input.text.ends_with("/abcd"), "{}", b.input.text);
        } else {
            panic!("no browser");
        }
    }

    #[test]
    fn typing_filters_the_browser() {
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        std::env::set_var("DSD_TUI_START", TESTDATA);
        let mut app = fake_app();
        k(&mut app, "2a");
        let all = match &app.overlay {
            crate::app::Overlay::Browser(b) => b.shown.len(),
            _ => panic!("no browser"),
        };
        k(&mut app, "440");
        if let crate::app::Overlay::Browser(b) = &app.overlay {
            assert!(!b.shown.is_empty() && b.shown.len() < all, "{} of {}", b.shown.len(), all);
            assert!(b.shown.iter().all(|e| e.name.to_lowercase().contains("440")));
        } else {
            panic!("no browser");
        }
        // Esc clears the filter, a second Esc closes
        k(&mut app, "\x1b");
        if let crate::app::Overlay::Browser(b) = &app.overlay {
            assert_eq!(b.shown.len(), all);
        } else {
            panic!("closed on the first Esc");
        }
        k(&mut app, "\x1b");
        assert!(!matches!(app.overlay, crate::app::Overlay::Browser(_)));
    }

    #[test]
    fn filter_ranks_prefix_then_substring_then_letters() {
        use crate::fsbrowse::Entry;
        let e = |n: &str| Entry {
            name: n.into(),
            is_dir: false,
            size: 0,
        };
        let list = vec![
            e(".."),
            e("Wish You Were Here.iso"),
            e("Pink Floyd - Dark Side.iso"),
            e("Dark Star.iso"),
        ];
        let names = |q: &str| crate::app::filter_entries(&list, q).into_iter().map(|e| e.name).collect::<Vec<_>>();
        assert_eq!(names("dark"), vec!["Dark Star.iso", "Pink Floyd - Dark Side.iso"]);
        assert_eq!(names("pfds"), vec!["Pink Floyd - Dark Side.iso"]);
        assert_eq!(names("zzz"), Vec::<String>::new());
        assert_eq!(names("").len(), 4);
    }

    #[test]
    fn multi_select_adds_all_marked() {
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let td = TESTDATA;
        std::env::set_var("DSD_TUI_START", td);
        let mut app = fake_app();
        k(&mut app, "2a");
        k(&mut app, "\x01↓\n");
        assert_eq!(app.model.convert.files.len(), 2);
        assert!(matches!(app.overlay, crate::app::Overlay::Browser(_)));
    }

    #[test]
    fn ps3_host_and_port_are_two_fields() {
        let mut app = fake_app();
        k(&mut app, "te");
        // host field: replace; then Tab to port
        k(&mut app, "\x01");
        if let crate::app::Overlay::Ps3(e) = &mut app.overlay {
            e.host.set("");
            e.port.set("");
        }
        k(&mut app, "ps3.lan\t2002x"); // 'x' is rejected in the port field
        k(&mut app, "\n");
        assert_eq!(app.model.disc.host, "ps3.lan");
        assert_eq!(app.model.disc.port, "2002");
        app.tick(1000);
        assert!(app.model.disc.info.is_some());
    }

    #[test]
    fn a_ps3_address_with_a_path_or_scheme_is_not_taken() {
        for bad in ["http://ps3", "ps3/disc", "ps3:2002"] {
            let mut app = fake_app();
            k(&mut app, "te");
            if let crate::app::Overlay::Ps3(e) = &mut app.overlay {
                e.host.set(bad);
            }
            k(&mut app, "\n");
            assert!(matches!(app.overlay, crate::app::Overlay::Ps3(_)), "{bad}");
            assert_eq!(app.model.disc.host, "", "{bad}");
            assert!(app.model.disc.connecting.is_none(), "{bad}");
        }
    }

    #[test]
    fn the_area_row_offers_both_and_asks_by_name() {
        use crate::engine::{fake_disc, AreaPick};
        let mut app = fake_app();
        app.model.disc.info = Some(fake_disc());
        let mut picks = vec![app.model.disc.area_pick()];
        for _ in 0..3 {
            k(&mut app, "a");
            picks.push(app.model.disc.area_pick());
        }
        use AreaPick::*;
        assert_eq!(picks, [Stereo, Multichannel, Both, Stereo]);
        // a disc with a multichannel area alone: that area is copied, not the missing stereo one
        let mut d = fake_disc();
        d.area_names = vec!["Multichannel".into()];
        app.model.disc.info = Some(d);
        app.model.disc.area = 0;
        k(&mut app, "a");
        assert_eq!(app.model.disc.area_pick(), Multichannel);
    }

    #[test]
    fn ascii_dump_has_no_non_ascii() {
        use ratatui::backend::TestBackend;
        let mut app = crate::build_app(Box::new(FakeEngine::new()), &[], true);
        for page in ["1", "2", "3", "4", "5", "?"] {
            k(&mut app, page);
            let mut t = Terminal::new(TestBackend::new(100, 30)).unwrap();
            t.draw(|f| ui::draw(f, &mut app)).unwrap();
            let s = text(&t);
            assert!(
                s.is_ascii(),
                "page {} has non-ASCII:\n{}",
                page,
                s.lines().find(|l| !l.is_ascii()).unwrap_or("")
            );
            if page == "?" {
                k(&mut app, "x");
            }
        }
    }

    fn real_app(files: &[String], out: &std::path::Path) -> App {
        let mut app = crate::build_app(Box::new(crate::core_engine::CoreEngine::without_lookup()), files, false);
        app.model.out_dir = out.display().to_string();
        app
    }

    fn wait_idle(app: &mut App) {
        let t0 = std::time::Instant::now();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(20));
            app.tick(20);
            if !app.model.busy() || t0.elapsed().as_secs() > 120 {
                break;
            }
        }
    }

    fn tmpdir(n: &str) -> std::path::PathBuf {
        // persisted so the tests can still clean up themselves; tempfile picks a unique name
        tempfile::Builder::new()
            .prefix(&format!("dsdtb-tui-{n}-"))
            .tempdir()
            .unwrap()
            .keep()
    }

    #[test]
    fn real_conversion_through_the_ui() {
        let out = tmpdir("convert");
        let src = format!("{}/test-stereo-dsd64-1khz.dsf", TESTDATA);
        let mut app = real_app(&[src], &out);
        k(&mut app, "2");
        k(&mut app, "s");
        let mut saw_progress = false;
        let t0 = std::time::Instant::now();
        while app.model.busy() && t0.elapsed().as_secs() < 120 {
            std::thread::sleep(std::time::Duration::from_millis(5));
            app.tick(5);
            saw_progress |= app.model.convert.files[0].state == State::Running;
        }
        let f = &app.model.convert.files[0];
        assert_eq!(f.state, State::Done, "{:?}", f.err);
        assert!(saw_progress, "never saw the file running");
        assert_eq!(app.model.results.len(), 1);
        let wav = std::path::PathBuf::from(&app.model.results[0].out);
        assert!(wav.is_file(), "{}", wav.display());
        let n = std::fs::metadata(&wav).unwrap().len();
        assert!(n > 100_000, "wav only {} bytes", n);
        let mut hdr = [0u8; 12];
        std::io::Read::read_exact(&mut std::fs::File::open(&wav).unwrap(), &mut hdr).unwrap();
        assert_eq!(&hdr[0..4], b"RIFF");
        assert_eq!(&hdr[8..12], b"WAVE");
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn real_flac_preset_writes_flac() {
        let out = tmpdir("flac");
        let src = format!("{}/test-stereo-dsd64-1khz.dsf", TESTDATA);
        let mut app = real_app(&[src], &out);
        k(&mut app, "2ppp"); // WAV 88.2, WAV 176.4, WAV 352.8, FLAC 24-bit
        assert!(
            app.model.convert.preset_name().starts_with("FLAC 24-bit"),
            "{}",
            app.model.convert.preset_name()
        );
        k(&mut app, "s");
        wait_idle(&mut app);
        assert_eq!(
            app.model.convert.files[0].state,
            State::Done,
            "{:?}",
            app.model.convert.files[0].err
        );
        let p = std::path::PathBuf::from(&app.model.results[0].out);
        assert_eq!(p.extension().and_then(|e| e.to_str()), Some("flac"));
        let mut magic = [0u8; 4];
        std::io::Read::read_exact(&mut std::fs::File::open(&p).unwrap(), &mut magic).unwrap();
        assert_eq!(&magic, b"fLaC");
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn real_alac_preset_writes_m4a() {
        let out = tmpdir("alac");
        let src = format!("{}/test-stereo-dsd64-1khz.dsf", TESTDATA);
        let mut app = real_app(&[src], &out);
        k(&mut app, "2");
        for _ in 0..crate::core_engine::CONVERT.len() - 1 {
            k(&mut app, "p");
        }
        assert!(
            app.model.convert.preset_name().starts_with("ALAC"),
            "{}",
            app.model.convert.preset_name()
        );
        k(&mut app, "s");
        wait_idle(&mut app);
        assert_eq!(
            app.model.convert.files[0].state,
            State::Done,
            "{:?}",
            app.model.convert.files[0].err
        );
        let p = std::path::PathBuf::from(&app.model.results[0].out);
        assert_eq!(p.extension().and_then(|e| e.to_str()), Some("m4a"));
        let mut hdr = [0u8; 12];
        std::io::Read::read_exact(&mut std::fs::File::open(&p).unwrap(), &mut hdr).unwrap();
        assert_eq!(&hdr[4..8], b"ftyp");
        assert_eq!(&hdr[8..12], b"M4A ");
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn real_hi_res_flac_preset_writes_flac() {
        let out = tmpdir("flac352");
        let src = format!("{}/test-stereo-dsd64-1khz.dsf", TESTDATA);
        let mut app = real_app(&[src], &out);
        k(&mut app, "2pppp"); // FLAC 24-bit / 176.4 kHz
        assert!(
            app.model.convert.preset_name().starts_with("FLAC 24-bit / 176.4"),
            "{}",
            app.model.convert.preset_name()
        );
        k(&mut app, "s");
        wait_idle(&mut app);
        assert_eq!(
            app.model.convert.files[0].state,
            State::Done,
            "{:?}",
            app.model.convert.files[0].err
        );
        let p = std::path::PathBuf::from(&app.model.results[0].out);
        let mut magic = [0u8; 4];
        std::io::Read::read_exact(&mut std::fs::File::open(&p).unwrap(), &mut magic).unwrap();
        assert_eq!(&magic, b"fLaC");
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn real_progress_moves_between_0_and_100() {
        let out = tmpdir("progress");
        let src = format!("{}/test-stereo-dsd64-440hz.dsf", TESTDATA);
        let mut app = real_app(&[src], &out);
        k(&mut app, "3pp"); // DSD512
        k(&mut app, "s");
        let (mut seen, mut last) = (vec![], 0.0);
        let t0 = std::time::Instant::now();
        while app.model.busy() && t0.elapsed().as_secs() < 120 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            app.tick(10);
            let p = app.model.upsample.files[0].pct;
            assert!(p >= last, "progress went back: {} -> {}", last, p);
            if p > 0.0 && p < 100.0 && p != last {
                seen.push(p);
            }
            last = p;
        }
        assert_eq!(
            app.model.upsample.files[0].state,
            State::Done,
            "{:?}",
            app.model.upsample.files[0].err
        );
        assert!(seen.len() >= 3, "only {} intermediate values", seen.len());
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn real_cancel_and_retry() {
        let out = tmpdir("cancel");
        let src = format!("{}/test-stereo-dsd64-440hz.dsf", TESTDATA);
        let mut app = real_app(&[src], &out);
        k(&mut app, "3"); // upsample: slower
        k(&mut app, "s");
        for _ in 0..5 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            app.tick(20);
        }
        assert_eq!(app.model.upsample.files[0].state, State::Running);
        k(&mut app, "c");
        assert_eq!(app.model.upsample.files[0].state, State::Cancelled);
        assert!(!app.model.upsample.running);
        std::thread::sleep(std::time::Duration::from_millis(600));
        app.tick(600);
        // no partial output left behind
        let left: Vec<_> = std::fs::read_dir(&out)
            .map(|r| r.flatten().map(|e| e.file_name()).collect())
            .unwrap_or_default();
        assert!(left.is_empty(), "left behind: {:?}", left);
        k(&mut app, "r");
        assert_eq!(app.model.upsample.files[0].state, State::Queued);
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn real_iso_probe_and_copy() {
        let out = tmpdir("iso");
        let iso = format!("{}/../../testdata/full-text.iso", env!("CARGO_MANIFEST_DIR"));
        let mut app = real_app(&[], &out);
        k(&mut app, "i/");
        k(&mut app, "\x15");
        k(&mut app, &iso);
        k(&mut app, "\n");
        wait_idle(&mut app);
        let info = app.model.disc.info.clone().expect("disc info");
        assert!(!info.tracks.is_empty(), "{:?}", info);
        k(&mut app, "\n");
        wait_idle(&mut app);
        assert!(app.model.disc.copied.is_some(), "err {:?}", app.model.disc.err);
        assert_eq!(app.model.results.len(), 1);
        let n = std::fs::read_dir(&out).unwrap().count();
        assert!(n > 0);
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn ps3_and_measure_say_what_core_says() {
        let out = tmpdir("ps3");
        let mut app = real_app(&[], &out);
        assert!(app.model.converters.is_empty());
        assert!(app.model.measure_note.as_deref().unwrap_or("").contains("later beta"));
        k(&mut app, "4r");
        app.tick(1);
        assert!(
            app.toast.as_ref().map(|t| t.0.contains("later beta")).unwrap_or(false),
            "{:?}",
            app.toast
        );
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn locale_detection() {
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        for (v, ascii) in [("en_US.UTF-8", false), ("C", true), ("de_DE.utf8", false), ("POSIX", true)] {
            std::env::set_var("LC_ALL", v);
            assert_eq!(crate::locale_is_ascii(), ascii, "{}", v);
        }
        std::env::remove_var("LC_ALL");
    }
}
