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
            '\x01' => return app.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL)),
            c => KeyCode::Char(c),
        };
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }
}

pub fn dump(dir: &str, files: &[String], ascii: bool) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    if let Some(f) = files.first().and_then(|f| std::path::Path::new(f).parent()) {
        std::env::set_var("DSD_TUI_START", f);
    }
    let mut app = crate::build_app(Box::new(crate::engine::FakeEngine::new()), files, ascii);
    let out = |name: &str, w: u16, h: u16, app: &mut App| -> std::io::Result<()> {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| ui::draw(f, app)).unwrap();
        std::fs::write(format!("{}/{}-{}x{}{}.txt", dir, name, w, h, if ascii { "-ascii" } else { "" }), text(&t))
    };
    // Copy a disc
    out("1-disc-empty", 100, 30, &mut app)?;
    k(&mut app, "t");
    out("1-disc-ps3", 100, 30, &mut app)?;
    k(&mut app, "c");
    app.tick(1000);
    out("1-disc-connected", 100, 30, &mut app)?;
    k(&mut app, "\n");
    app.tick(3000);
    out("1-disc-copying", 100, 30, &mut app)?;
    out("1-disc-connected", 80, 24, &mut app)?;
    k(&mut app, "x");
    // Convert
    k(&mut app, "2");
    out("2-convert", 100, 30, &mut app)?;
    out("2-convert", 80, 24, &mut app)?;
    k(&mut app, "s");
    app.tick(1400);
    out("2-convert-running", 100, 30, &mut app)?;
    k(&mut app, "a");
    out("2-convert-browser", 100, 30, &mut app)?;
    k(&mut app, "\x1b");
    k(&mut app, "o");
    out("2-convert-outfolder", 100, 30, &mut app)?;
    k(&mut app, "\x1b");
    // Upsample
    k(&mut app, "3");
    k(&mut app, "s");
    app.tick(1200);
    out("3-upsample", 100, 30, &mut app)?;
    // Results (finish everything)
    app.tick(20_000);
    k(&mut app, "4");
    out("4-results", 100, 30, &mut app)?;
    // Measure
    k(&mut app, "5");
    out("5-measure", 100, 30, &mut app)?;
    k(&mut app, "r");
    app.tick(4000);
    out("5-measure-running", 100, 30, &mut app)?;
    app.tick(7000);
    out("5-measure-done", 100, 30, &mut app)?;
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

    static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn fake_app() -> App {
        crate::build_app(Box::new(FakeEngine::new()), &[], false)
    }

    #[test]
    fn browse_complete_and_add() {
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let td = "/home/aclater/agents/work/app-proto/testdata";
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
    fn multi_select_adds_all_marked() {
        let _g = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let td = "/home/aclater/agents/work/app-proto/testdata";
        std::env::set_var("DSD_TUI_START", td);
        let mut app = fake_app();
        k(&mut app, "2a");
        k(&mut app, "Aj\n");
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
    fn ascii_dump_has_no_non_ascii() {
        use ratatui::backend::TestBackend;
        let mut app = crate::build_app(Box::new(FakeEngine::new()), &[], true);
        for page in ["1", "2", "3", "4", "5", "?"] {
            k(&mut app, page);
            let mut t = Terminal::new(TestBackend::new(100, 30)).unwrap();
            t.draw(|f| ui::draw(f, &mut app)).unwrap();
            let s = text(&t);
            assert!(s.is_ascii(), "page {} has non-ASCII:\n{}", page, s.lines().find(|l| !l.is_ascii()).unwrap_or(""));
            if page == "?" {
                k(&mut app, "x");
            }
        }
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
