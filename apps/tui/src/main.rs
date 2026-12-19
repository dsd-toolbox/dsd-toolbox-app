//! DSD Toolbox terminal app. GPL-3.0-or-later.
mod app;
mod core_engine;
mod engine;
mod fsbrowse;
mod lineedit;
mod model;
mod snapshot;
mod ui;

use app::App;
use ratatui::crossterm::event::{self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind};
use ratatui::crossterm::execute;
use std::time::{Duration, Instant};

pub fn default_out() -> String {
    std::env::var("HOME")
        .map(|h| format!("{}/Music/DSD Toolbox", h))
        .unwrap_or_default()
}

/// True when the locale does not promise UTF-8 (LC_ALL, then LC_CTYPE, then LANG; none set means C).
pub fn locale_is_ascii() -> bool {
    for v in ["LC_ALL", "LC_CTYPE", "LANG"] {
        if let Ok(s) = std::env::var(v) {
            if !s.is_empty() {
                let l = s.to_lowercase();
                return !(l.contains("utf-8") || l.contains("utf8"));
            }
        }
    }
    true
}

pub fn build_app(engine: Box<dyn engine::Engine>, files: &[String], ascii: bool) -> App {
    let color = std::env::var_os("NO_COLOR").map(|v| v.is_empty()).unwrap_or(true);
    let mut m = model::Model::new(engine, default_out());
    for p in files {
        let _ = m.convert.add(p);
        let _ = m.upsample.add(p);
    }
    App::new(m, color, ascii)
}

pub fn make_engine(demo: bool) -> Box<dyn engine::Engine> {
    if demo {
        Box::new(engine::FakeEngine::new())
    } else {
        Box::new(core_engine::CoreEngine::new())
    }
}

const HELP: &str = "usage: dsd-toolbox-tui [--ascii] [--demo] [--out DIR] [--dump DIR] [FILE.dsf|FILE.dff ...]

  --ascii     draw with plain ASCII (also automatic when the locale is not UTF-8)
  --demo      simulate all work with timers instead of using the core
  --out DIR   output folder (default ~/Music/DSD Toolbox)
  --dump DIR  render every page to text files and exit (no terminal needed)

Press ? inside for keys. NO_COLOR is respected.";

fn main() -> std::io::Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        println!("dsd-toolbox-tui {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", HELP);
        return Ok(());
    }
    let mut take = |flag: &str| -> Option<String> {
        let i = args.iter().position(|a| a == flag)?;
        args.remove(i);
        if i < args.len() {
            Some(args.remove(i))
        } else {
            None
        }
    };
    let dump = take("--dump");
    let out = take("--out");
    let flag = |args: &mut Vec<String>, f: &str| args.iter().position(|a| a == f).map(|i| args.remove(i)).is_some();
    let ascii_flag = flag(&mut args, "--ascii");
    let demo = flag(&mut args, "--demo");
    let ascii = ascii_flag || locale_is_ascii();
    if let Some(dir) = dump {
        return snapshot::dump(&dir, &args, ascii_flag, demo);
    }
    let mut app = build_app(make_engine(demo), &args, ascii);
    if let Some(o) = out {
        app.model.out_dir = o;
    }
    app.open_enabled = true;
    let mut term = ratatui::init();
    let _ = execute!(std::io::stdout(), EnableMouseCapture);
    let res = run(&mut term, &mut app);
    let _ = execute!(std::io::stdout(), DisableMouseCapture);
    ratatui::restore();
    res
}

fn run(term: &mut ratatui::DefaultTerminal, app: &mut App) -> std::io::Result<()> {
    let mut last = Instant::now();
    let mut dirty = true;
    while !app.quit {
        if dirty {
            term.draw(|f| ui::draw(f, app))?;
            dirty = false;
        }
        let wait = if app.model.busy() {
            Duration::from_millis(50)
        } else {
            Duration::from_millis(250)
        };
        if event::poll(wait)? {
            match event::read()? {
                Event::Key(k) if k.kind != KeyEventKind::Release => app.key(k),
                Event::Mouse(m) => app.mouse(m),
                Event::Resize(..) => {}
                _ => {}
            }
            dirty = true;
        }
        let now = Instant::now();
        let dt = now.duration_since(last).as_millis() as u64;
        if dt >= 40 {
            last = now;
            if app.model.busy() || app.toast.is_some() {
                app.tick(dt);
                dirty = true;
            }
        }
    }
    Ok(())
}
