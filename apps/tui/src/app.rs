//! Interaction state and key handling. UI-only state lives here; page and queue state is in `model`.

use crate::fsbrowse::{self, Entry, Filter};
use crate::lineedit::LineEdit;
use crate::model::*;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use std::collections::BTreeSet;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Nav,
    Main,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Files,
    PcmFiles,
    OutDir,
    Iso,
}

impl Purpose {
    pub fn filter(self) -> Filter {
        match self {
            Purpose::Files => Filter::Dsd,
            Purpose::PcmFiles => Filter::DsdPcm,
            Purpose::Iso => Filter::Iso,
            Purpose::OutDir => Filter::DirsOnly,
        }
    }
    pub fn multi(self) -> bool {
        matches!(self, Purpose::Files | Purpose::PcmFiles)
    }
}

pub struct Browser {
    pub purpose: Purpose,
    pub dir: PathBuf,
    pub entries: Vec<Entry>,
    /// What the user has typed to narrow the list (type-to-filter); empty shows everything.
    pub query: String,
    /// The entries that match `query`, best first; `sel` indexes this list.
    pub shown: Vec<Entry>,
    pub sel: usize,
    pub input: LineEdit,
    pub in_input: bool,
    pub added: usize,
    pub marked: BTreeSet<PathBuf>,
}

pub struct Ps3Edit {
    pub host: LineEdit,
    pub port: LineEdit,
    /// 0 = host, 1 = port
    pub field: usize,
}

pub enum Overlay {
    None,
    Help,
    Browser(Browser),
    Ps3(Ps3Edit),
}

pub struct App {
    pub model: Model,
    pub focus: Focus,
    pub overlay: Overlay,
    pub sel: [usize; 3], // convert, upsample, results
    pub toast: Option<(String, u64)>,
    pub color: bool,
    pub ascii: bool,
    pub quit: bool,
    pub open_enabled: bool,
    pub nav_rect: (u16, u16, u16), // x_max, y_start, count (for mouse)
}

impl App {
    pub fn new(model: Model, color: bool, ascii: bool) -> Self {
        App {
            model,
            focus: Focus::Main,
            overlay: Overlay::None,
            sel: [0; 3],
            toast: None,
            color,
            ascii,
            quit: false,
            open_enabled: false,
            nav_rect: (0, 0, 0),
        }
    }

    pub fn say(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), 4500));
    }

    pub fn tick(&mut self, dt: u64) {
        self.model.tick(dt);
        if let Some(n) = self.model.notice.take() {
            self.say(n);
        }
        if let Some((_, ms)) = &mut self.toast {
            if *ms <= dt {
                self.toast = None;
            } else {
                *ms -= dt;
            }
        }
    }

    fn goto(&mut self, i: usize) {
        if i < PAGES.len() {
            self.model.page = PAGES[i];
        }
    }
    fn page_idx(&self) -> usize {
        PAGES.iter().position(|p| *p == self.model.page).unwrap_or(0)
    }

    pub fn mouse(&mut self, m: MouseEvent) {
        if !matches!(self.overlay, Overlay::None) {
            return;
        }
        if let MouseEventKind::Down(MouseButton::Left) = m.kind {
            let (xmax, y0, n) = self.nav_rect;
            if m.column < xmax && m.row >= y0 && m.row < y0 + n {
                self.goto((m.row - y0) as usize);
                self.focus = Focus::Nav;
            } else if m.column >= xmax {
                self.focus = Focus::Main;
            }
        }
    }

    pub fn key(&mut self, k: KeyEvent) {
        if k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        match &self.overlay {
            Overlay::Help => {
                self.overlay = Overlay::None;
                return;
            }
            Overlay::Ps3(_) => return self.key_ps3(k),
            Overlay::Browser(_) => return self.key_browser(k),
            Overlay::None => {}
        }
        match k.code {
            KeyCode::Char('q') => return self.quit = true,
            KeyCode::Char('?') | KeyCode::F(1) => return self.overlay = Overlay::Help,
            KeyCode::Char(c @ '1'..='5') => {
                self.goto(c as usize - '1' as usize);
                return;
            }
            KeyCode::Tab | KeyCode::BackTab => {
                self.focus = if self.focus == Focus::Nav { Focus::Main } else { Focus::Nav };
                return;
            }
            _ => {}
        }
        if self.focus == Focus::Nav {
            match k.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    let i = self.page_idx();
                    self.goto(i.saturating_sub(1))
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    let i = self.page_idx();
                    self.goto((i + 1).min(PAGES.len() - 1))
                }
                KeyCode::Right | KeyCode::Char('l') | KeyCode::Enter => self.focus = Focus::Main,
                KeyCode::Home | KeyCode::Char('g') => self.goto(0),
                KeyCode::End | KeyCode::Char('G') => self.goto(PAGES.len() - 1),
                _ => {}
            }
            return;
        }
        match self.model.page {
            Page::Disc => self.key_disc(k),
            Page::Convert | Page::Upsample => self.key_queue(k),
            Page::Results => self.key_results(k),
            Page::Measure => self.key_measure(k),
        }
    }

    fn back_to_nav(&mut self, k: KeyEvent) -> bool {
        if matches!(k.code, KeyCode::Esc | KeyCode::Left | KeyCode::Char('h')) {
            self.focus = Focus::Nav;
            return true;
        }
        false
    }

    fn key_disc(&mut self, k: KeyEvent) {
        let ps3 = self.model.disc.ps3;
        match k.code {
            KeyCode::Char('t') => {
                self.model.disc.ps3 = !ps3;
                self.model.disc.fmt = 0;
                self.model.disc.info = None;
                self.model.disc.copied = None;
                self.model.disc.err = None;
                if ps3 && !self.model.disc.iso.is_empty() {
                    self.model.connect();
                }
            }
            KeyCode::Char('i') if !ps3 => self.open_browser(Purpose::Iso),
            KeyCode::Char('e') if ps3 => {
                let d = &self.model.disc;
                self.overlay = Overlay::Ps3(Ps3Edit {
                    host: LineEdit::new(d.host.clone()),
                    port: LineEdit::new(d.port.clone()),
                    field: 0,
                });
            }
            KeyCode::Char('o') => self.open_browser(Purpose::OutDir),
            KeyCode::Char('c') => self.model.connect(),
            // f cycles the format from anywhere; the arrows change a value only on the Format or Area row
            // (Right used to cycle the format from any row, which switched copies to DFF by accident)
            KeyCode::Char('f') => {
                let n = self.model.formats().len();
                self.model.disc.fmt = (self.model.disc.fmt + 1) % n;
            }
            KeyCode::Right | KeyCode::Left | KeyCode::Char('l') | KeyCode::Char('h')
                if matches!(self.model.disc.row, DiscRow::Format | DiscRow::Area) =>
            {
                let back = matches!(k.code, KeyCode::Left | KeyCode::Char('h'));
                let step = |v: usize, n: usize| if back { (v + n - 1) % n } else { (v + 1) % n };
                if self.model.disc.row == DiscRow::Format {
                    let n = self.model.formats().len();
                    if n > 0 {
                        self.model.disc.fmt = step(self.model.disc.fmt, n);
                    }
                } else {
                    let n = self.model.disc.info.as_ref().map(|i| i.area_names.len()).unwrap_or(0);
                    if n > 1 {
                        self.model.disc.area = step(self.model.disc.area, n);
                    }
                }
            }
            KeyCode::Char('a') => {
                let n = self.model.disc.info.as_ref().map(|i| i.area_names.len()).unwrap_or(0);
                if n > 1 {
                    self.model.disc.area = (self.model.disc.area + 1) % n;
                }
            }
            KeyCode::Left | KeyCode::Char('h') | KeyCode::Esc => self.focus = Focus::Nav,
            KeyCode::Up | KeyCode::Char('k') => self.model.disc.move_row(-1),
            KeyCode::Down | KeyCode::Char('j') => self.model.disc.move_row(1),
            // Enter acts on the focused row: a file chooser on ISO and Output, the next choice on Format
            // and Area, the copy itself on Copy
            KeyCode::Enter => match self.model.disc.row {
                DiscRow::Source if ps3 => {
                    let d = &self.model.disc;
                    self.overlay = Overlay::Ps3(Ps3Edit {
                        host: LineEdit::new(d.host.clone()),
                        port: LineEdit::new(d.port.clone()),
                        field: 0,
                    });
                }
                DiscRow::Source => self.open_browser(Purpose::Iso),
                DiscRow::Output => self.open_browser(Purpose::OutDir),
                DiscRow::Format => {
                    let n = self.model.formats().len();
                    self.model.disc.fmt = (self.model.disc.fmt + 1) % n;
                }
                DiscRow::Area => {
                    let n = self.model.disc.info.as_ref().map(|i| i.area_names.len()).unwrap_or(0);
                    if n > 1 {
                        self.model.disc.area = (self.model.disc.area + 1) % n;
                    }
                }
                DiscRow::Copy => self.copy_or_hint(),
            },
            KeyCode::Char('y') => self.copy_or_hint(),
            KeyCode::Char('x') => self.model.cancel_copy(),
            _ => {}
        }
    }

    fn copy_or_hint(&mut self) {
        if self.model.disc.info.is_some() {
            self.model.start_copy();
        } else {
            self.say("Choose an ISO or connect to a PS3 first");
        }
    }

    fn key_queue(&mut self, k: KeyEvent) {
        let page = self.model.page;
        let si = if page == Page::Convert { 0 } else { 1 };
        let len = self.model.queue(page).map(|q| q.files.len()).unwrap_or(0);
        if self.back_to_nav(k) {
            return;
        }
        match k.code {
            KeyCode::Down | KeyCode::Char('j') => self.sel[si] = (self.sel[si] + 1).min(len.saturating_sub(1)),
            KeyCode::Up | KeyCode::Char('k') => self.sel[si] = self.sel[si].saturating_sub(1),
            KeyCode::Char('a') => self.open_browser(if page == Page::Upsample {
                Purpose::PcmFiles
            } else {
                Purpose::Files
            }),
            KeyCode::Char('o') => self.open_browser(Purpose::OutDir),
            KeyCode::Char('p') | KeyCode::Right | KeyCode::Char('l') => self.model.queue_mut(page).unwrap().cycle_preset(1),
            KeyCode::Char('P') => self.model.queue_mut(page).unwrap().cycle_preset(-1),
            KeyCode::Char('s') | KeyCode::Enter => self.model.queue_mut(page).unwrap().start(),
            KeyCode::Char('c') => self.model.cancel_queue(page),
            KeyCode::Char('r') => self.model.queue_mut(page).unwrap().retry(),
            KeyCode::Char('x') => {
                self.model.queue_mut(page).unwrap().remove_completed();
                self.sel[si] = self.sel[si].min(self.model.queue(page).unwrap().files.len().saturating_sub(1));
            }
            KeyCode::Delete | KeyCode::Char('d') => {
                let i = self.sel[si];
                self.model.queue_mut(page).unwrap().remove(i);
                self.sel[si] = self.sel[si].min(self.model.queue(page).unwrap().files.len().saturating_sub(1));
            }
            KeyCode::Char('e') => {
                if let Some(it) = self.model.queue(page).and_then(|q| q.files.get(self.sel[si])) {
                    if let Some(e) = it.err.clone() {
                        self.say(format!("{}: {}", it.name, e));
                    }
                }
            }
            _ => {}
        }
    }

    fn key_results(&mut self, k: KeyEvent) {
        if self.back_to_nav(k) {
            return;
        }
        let n = self.model.results.len();
        match k.code {
            KeyCode::Down | KeyCode::Char('j') => self.sel[2] = (self.sel[2] + 1).min(n.saturating_sub(1)),
            KeyCode::Up | KeyCode::Char('k') => self.sel[2] = self.sel[2].saturating_sub(1),
            KeyCode::Enter | KeyCode::Char('o') => {
                if let Some(r) = self.model.results.get(self.sel[2]) {
                    let dir = r.dir.clone();
                    self.open_folder(&dir);
                }
            }
            _ => {}
        }
    }

    pub fn open_folder(&mut self, dir: &str) {
        let gui = std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some();
        if self.open_enabled && gui {
            let ok = std::process::Command::new("xdg-open")
                .arg(dir)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .is_ok();
            if ok {
                self.say(format!("Opened {}", dir));
                return;
            }
        }
        self.say(format!("Output folder: {}", dir));
    }

    fn key_measure(&mut self, k: KeyEvent) {
        if matches!(k.code, KeyCode::Esc | KeyCode::Left | KeyCode::Char('h')) {
            self.focus = Focus::Nav;
            return;
        }
        match k.code {
            KeyCode::Char('p')
            | KeyCode::Right
            | KeyCode::Char('l')
            | KeyCode::Up
            | KeyCode::Down
            | KeyCode::Char('j')
            | KeyCode::Char('k') => {
                let n = self.model.profiles.len();
                self.model.measure.profile = (self.model.measure.profile + 1) % n;
            }
            KeyCode::Char('v') if !self.model.converters.is_empty() => {
                let n = self.model.converters.len();
                self.model.measure.converter = (self.model.measure.converter + 1) % n;
            }
            KeyCode::Char('r') | KeyCode::Enter => self.model.run_measure(),
            KeyCode::Char('x') | KeyCode::Char('c') => self.model.cancel_measure(),
            _ => {}
        }
    }

    pub fn open_browser(&mut self, purpose: Purpose) {
        let start = match purpose {
            Purpose::OutDir if !self.model.out_dir.is_empty() && std::path::Path::new(&self.model.out_dir).is_dir() => {
                PathBuf::from(&self.model.out_dir)
            }
            _ => std::env::var("DSD_TUI_START")
                .map(PathBuf::from)
                .or_else(|_| std::env::current_dir())
                .unwrap_or_else(|_| PathBuf::from("/")),
        };
        let mut b = Browser {
            purpose,
            dir: start,
            entries: vec![],
            query: String::new(),
            shown: Vec::new(),
            sel: 0,
            input: LineEdit::default(),
            in_input: false,
            added: 0,
            marked: BTreeSet::new(),
        };
        refresh(&mut b);
        self.overlay = Overlay::Browser(b);
    }

    fn key_ps3(&mut self, k: KeyEvent) {
        let Overlay::Ps3(e) = &mut self.overlay else { return };
        match k.code {
            KeyCode::Esc => self.overlay = Overlay::None,
            KeyCode::Tab | KeyCode::Down | KeyCode::Up | KeyCode::BackTab => e.field = 1 - e.field,
            KeyCode::Enter => {
                let (h, p) = (e.host.text.trim().to_string(), e.port.text.trim().to_string());
                if h.is_empty() || p.parse::<u16>().map(|v| v == 0).unwrap_or(true) {
                    self.say("Enter an address and a port from 1 to 65535");
                    return;
                }
                self.model.disc.host = h;
                self.model.disc.port = p;
                self.overlay = Overlay::None;
                self.model.connect();
            }
            _ => {
                let f = if e.field == 0 { &mut e.host } else { &mut e.port };
                // the port field takes digits only
                if e.field == 1 {
                    if let KeyCode::Char(c) = k.code {
                        if !c.is_ascii_digit() && !k.modifiers.contains(KeyModifiers::CONTROL) {
                            return;
                        }
                    }
                }
                f.key(k);
            }
        }
    }

    fn key_browser(&mut self, k: KeyEvent) {
        let Overlay::Browser(b) = &mut self.overlay else { return };
        let filter = b.purpose.filter();
        let mut close = false;
        let mut acts: Vec<PathBuf> = vec![];
        if b.in_input {
            match k.code {
                KeyCode::Esc => b.in_input = false,
                KeyCode::Tab => {
                    let c = fsbrowse::complete(&b.input.text, filter);
                    b.input.set(c);
                }
                KeyCode::Enter => {
                    let p = fsbrowse::expand(&b.input.text);
                    if p.is_dir() {
                        b.dir = p;
                        b.input = LineEdit::default();
                        b.in_input = false;
                        b.sel = 0;
                        refresh(b);
                    } else {
                        acts.push(p);
                    }
                }
                _ => {
                    b.input.key(k);
                }
            }
        } else {
            let n = b.shown.len();
            let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
            let alt = k.modifiers.contains(KeyModifiers::ALT);
            match k.code {
                // Esc clears the filter first, then closes
                KeyCode::Esc if !b.query.is_empty() => set_query(b, String::new()),
                KeyCode::Esc => close = true,
                KeyCode::Char('c') if ctrl => close = true,
                KeyCode::Down => b.sel = (b.sel + 1).min(n.saturating_sub(1)),
                KeyCode::Up => b.sel = b.sel.saturating_sub(1),
                KeyCode::PageDown => b.sel = (b.sel + 10).min(n.saturating_sub(1)),
                KeyCode::PageUp => b.sel = b.sel.saturating_sub(10),
                KeyCode::Home => b.sel = 0,
                KeyCode::End => b.sel = n.saturating_sub(1),
                KeyCode::Char('/') | KeyCode::Tab => {
                    b.in_input = true;
                    if b.input.is_empty() {
                        b.input.set(format!("{}/", b.dir.display()).replace("//", "/"));
                    }
                }
                // Backspace edits the filter while there is one, otherwise goes up a folder
                KeyCode::Backspace if !b.query.is_empty() => {
                    let mut q = b.query.clone();
                    q.pop();
                    set_query(b, q);
                }
                KeyCode::Left | KeyCode::Backspace => {
                    if let Some(p) = b.dir.parent() {
                        b.dir = p.to_path_buf();
                        b.sel = 0;
                        b.query.clear();
                        refresh(b);
                    }
                }
                KeyCode::Char('o') if ctrl && b.purpose == Purpose::OutDir => acts.push(b.dir.clone()),
                // multi-select: Insert (or Space while not filtering) marks the file under the cursor and moves
                // down; Ctrl+A marks every shown file; Ctrl+U clears the marks
                KeyCode::Insert | KeyCode::Char(' ') if b.purpose.multi() && (k.code == KeyCode::Insert || b.query.is_empty()) => {
                    if let Some(e) = b.shown.get(b.sel).cloned() {
                        if !e.is_dir {
                            let p = b.dir.join(&e.name);
                            if !b.marked.remove(&p) {
                                b.marked.insert(p);
                            }
                        }
                    }
                    b.sel = (b.sel + 1).min(n.saturating_sub(1));
                }
                KeyCode::Char('a') if ctrl && b.purpose.multi() => {
                    let all: Vec<PathBuf> = b.shown.iter().filter(|e| !e.is_dir).map(|e| b.dir.join(&e.name)).collect();
                    if all.iter().all(|p| b.marked.contains(p)) {
                        for p in all {
                            b.marked.remove(&p);
                        }
                    } else {
                        b.marked.extend(all);
                    }
                }
                KeyCode::Char('u') if ctrl && b.purpose.multi() => b.marked.clear(),
                // any other printable key narrows the list: type part of a name to find it
                KeyCode::Char(ch) if !ctrl && !alt => {
                    let mut q = b.query.clone();
                    q.push(ch);
                    set_query(b, q);
                }
                KeyCode::Enter | KeyCode::Right => {
                    if let Some(e) = b.shown.get(b.sel).cloned() {
                        let p = if e.name == ".." {
                            b.dir.parent().map(|p| p.to_path_buf()).unwrap_or(b.dir.clone())
                        } else {
                            b.dir.join(&e.name)
                        };
                        if e.is_dir {
                            b.dir = p;
                            b.sel = 0;
                            b.query.clear();
                            refresh(b);
                        } else if b.purpose.multi() && !b.marked.is_empty() {
                            acts.extend(std::mem::take(&mut b.marked));
                        } else {
                            acts.push(p);
                        }
                    } else if b.purpose.multi() && !b.marked.is_empty() {
                        acts.extend(std::mem::take(&mut b.marked));
                    }
                }
                _ => {}
            }
        }
        let purpose = b.purpose;
        let mut msgs: Vec<String> = vec![];
        let mut added = 0usize;
        let mut connect = false;
        for p in acts {
            let ps = p.to_string_lossy().into_owned();
            let nm = p
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| ps.clone());
            match purpose {
                Purpose::Files | Purpose::PcmFiles => {
                    let page = self.model.page;
                    match self.model.queue_mut(page).map(|q| q.add(&ps)) {
                        Some(Ok(())) => added += 1,
                        Some(Err(e)) => msgs.push(format!("{}: {}", nm, e)),
                        None => {}
                    }
                }
                Purpose::OutDir => {
                    self.model.out_dir = ps.clone();
                    msgs.push(format!("Output folder: {}", ps));
                    close = true;
                }
                Purpose::Iso => {
                    self.model.disc.iso = ps.clone();
                    msgs.push(format!("ISO: {}", ps));
                    close = true;
                    connect = true;
                }
            }
        }
        if added > 0 {
            if let Overlay::Browser(b) = &mut self.overlay {
                b.added += added;
                b.in_input = false;
                b.input = LineEdit::default();
            }
            msgs.insert(
                0,
                if added == 1 {
                    "Added 1 file".to_string()
                } else {
                    format!("Added {} files", added)
                },
            );
        }
        if close {
            self.overlay = Overlay::None;
        }
        if connect {
            self.model.connect();
        }
        if let Some(m) = msgs.into_iter().next() {
            self.say(m);
        }
    }
}

fn refresh(b: &mut Browser) {
    b.entries = fsbrowse::list(&b.dir, b.purpose.filter());
    b.shown = filter_entries(&b.entries, &b.query);
    if b.sel >= b.shown.len() {
        b.sel = 0;
    }
}

fn set_query(b: &mut Browser, q: String) {
    b.query = q;
    b.shown = filter_entries(&b.entries, &b.query);
    b.sel = 0;
}

/// Type-to-filter: case-insensitive; names that start with the query come first, then names that contain it,
/// then names that contain its letters in order (so "pfdsm" finds "Pink Floyd - Dark Side of the Moon").
/// Within each group the folder listing's own order is kept. `..` shows only while nothing is typed.
pub fn filter_entries(entries: &[Entry], query: &str) -> Vec<Entry> {
    if query.is_empty() {
        return entries.to_vec();
    }
    let q: Vec<char> = query.to_lowercase().chars().collect();
    let qs: String = q.iter().collect();
    let mut ranked: Vec<(u8, usize, &Entry)> = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        if e.name == ".." {
            continue;
        }
        let n = e.name.to_lowercase();
        let rank = if n.starts_with(&qs) {
            0
        } else if n.contains(&qs) {
            1
        } else {
            let mut it = q.iter().peekable();
            for c in n.chars() {
                if it.peek() == Some(&&c) {
                    it.next();
                }
            }
            if it.peek().is_none() {
                2
            } else {
                continue;
            }
        };
        ranked.push((rank, i, e));
    }
    ranked.sort_by_key(|(r, i, _)| (*r, *i));
    ranked.into_iter().map(|(_, _, e)| e.clone()).collect()
}
