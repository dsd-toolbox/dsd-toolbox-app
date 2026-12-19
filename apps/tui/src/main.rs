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
    dsd_toolbox_core::default_output_dir().display().to_string()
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

/// DSD Toolbox terminal app. Press ? inside for keys; NO_COLOR is respected.
#[derive(clap::Parser)]
#[command(name = "dsd-toolbox-tui", version)]
struct Cli {
    /// Draw with plain ASCII (also automatic when the locale is not UTF-8)
    #[arg(long)]
    ascii: bool,
    /// Simulate all work with timers instead of using the core
    #[arg(long)]
    demo: bool,
    /// Output folder (default ~/Music/DSD Toolbox)
    #[arg(long, value_name = "DIR")]
    out: Option<String>,
    /// Render every page to text files and exit (no terminal needed)
    #[arg(long, value_name = "DIR")]
    dump: Option<String>,
    /// DSF or DFF files to add
    #[arg(value_name = "FILE.dsf|FILE.dff")]
    files: Vec<String>,
}

fn main() -> std::io::Result<()> {
    let cli = <Cli as clap::Parser>::parse();
    let (dump, out, args, ascii_flag, demo) = (cli.dump, cli.out, cli.files, cli.ascii, cli.demo);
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
