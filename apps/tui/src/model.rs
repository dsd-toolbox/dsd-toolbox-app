//! Page and queue state, no UI types. Work is done by an `Engine` (see engine.rs); the model submits jobs,
//! applies the events that come back, and never blocks.

use crate::engine::*;
use std::path::Path;

pub const PAGES: [Page; 5] = [Page::Disc, Page::Convert, Page::Upsample, Page::Measure, Page::Results];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Disc,
    Convert,
    Upsample,
    Results,
    Measure,
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Page::Disc => "Copy a disc",
            Page::Convert => "Convert",
            Page::Upsample => "Upsample",
            Page::Results => "Results",
            Page::Measure => "Measure",
        }
    }
    pub fn subtitle(self) -> &'static str {
        match self {
            Page::Disc => "Read a disc image, or a disc in a PS3 over the network.",
            Page::Convert => "Turn DSF and DFF files into PCM.",
            Page::Upsample => "Raise DSD or PCM files to a higher DSD rate.",
            Page::Results => "Jobs finished in this session.",
            Page::Measure => "Check what a converter does to your files.",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            State::Queued => "Queued",
            State::Running => "Running",
            State::Done => "Done",
            State::Failed => "Failed",
            State::Cancelled => "Cancelled",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub pct: f64,
    pub state: State,
    pub elapsed_ms: u64,
    pub err: Option<String>,
    pub out: Option<String>,
    pub job: Option<JobId>,
}

pub struct Queue {
    pub files: Vec<Item>,
    pub presets: Vec<String>,
    pub preset: usize,
    pub running: bool,
    pub kind: &'static str,
}

pub struct DoneRecord {
    pub name: String,
    pub preset: String,
    pub secs: f64,
    pub dir: String,
    pub out: String,
}

impl Queue {
    fn new(kind: &'static str, presets: Vec<String>) -> Self {
        Queue {
            files: vec![],
            presets,
            preset: 0,
            running: false,
            kind,
        }
    }
    pub fn preset_name(&self) -> &str {
        &self.presets[self.preset]
    }
    pub fn cycle_preset(&mut self, delta: i32) {
        let n = self.presets.len() as i32;
        self.preset = ((self.preset as i32 + delta).rem_euclid(n)) as usize;
    }
    pub fn has(&self, s: State) -> bool {
        self.files.iter().any(|f| f.state == s)
    }
    pub fn add(&mut self, path: &str) -> Result<(), String> {
        let lower = path.to_lowercase();
        let pcm = self.kind == "Upsample" && (lower.ends_with(".wav") || lower.ends_with(".flac"));
        if !(lower.ends_with(".dsf") || lower.ends_with(".dff") || pcm) {
            return Err(if self.kind == "Upsample" {
                "only .dsf, .dff, .wav and .flac files"
            } else {
                "only .dsf and .dff files"
            }
            .into());
        }
        if self.files.iter().any(|f| f.path == path) {
            return Err("already in the queue".into());
        }
        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(2_800_000);
        let name = Path::new(path)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.into());
        self.files.push(Item {
            path: path.into(),
            name,
            size,
            pct: 0.0,
            state: State::Queued,
            elapsed_ms: 0,
            err: None,
            out: None,
            job: None,
        });
        Ok(())
    }
    pub fn start(&mut self) {
        if !self.running && self.has(State::Queued) {
            self.running = true;
        }
    }
    pub fn retry(&mut self) {
        for f in &mut self.files {
            if matches!(f.state, State::Failed | State::Cancelled) {
                f.state = State::Queued;
                f.pct = 0.0;
                f.elapsed_ms = 0;
                f.err = None;
            }
        }
    }
    pub fn remove_completed(&mut self) {
        self.files.retain(|f| f.state != State::Done);
    }
    pub fn remove(&mut self, i: usize) {
        if i < self.files.len() && self.files[i].state != State::Running {
            self.files.remove(i);
        }
    }
}

pub struct Measure {
    pub profile: usize,
    pub converter: usize,
    pub pct: Option<f64>,
    pub job: Option<JobId>,
    pub result: Option<MeasureResult>,
    pub err: Option<String>,
}

pub struct Disc {
    pub ps3: bool,
    pub iso: String,
    pub host: String,
    pub port: String,
    pub connecting: Option<JobId>,
    pub info: Option<DiscInfo>,
    pub fmt: usize,
    pub area: usize,
    pub copy: Option<(JobId, f64)>,
    pub copy_ms: u64,
    pub copied: Option<String>,
    pub err: Option<String>,
    /// What the running copy is doing, in words (from the engine).
    pub note: String,
    /// The MusicBrainz state of the loaded disc, in words; empty before a disc is loaded.
    pub lookup: String,
    /// The focused row on the page: Source (ISO or PS3), Output, Format, Area, Copy. Up and Down move it;
    /// Enter acts on it.
    pub row: DiscRow,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DiscRow {
    Source,
    Output,
    Format,
    Area,
    Copy,
}

impl Disc {
    /// The rows that are shown now, in order (Area only for a disc with more than one area).
    pub fn rows(&self) -> Vec<DiscRow> {
        let mut r = vec![DiscRow::Source, DiscRow::Output, DiscRow::Format];
        if self.info.as_ref().map(|i| i.area_names.len()).unwrap_or(0) > 1 {
            r.push(DiscRow::Area);
        }
        r.push(DiscRow::Copy);
        r
    }
    /// Moves the focus by `d` rows, stopping at the ends.
    pub fn move_row(&mut self, d: i32) {
        let rows = self.rows();
        let i = rows.iter().position(|r| *r == self.row).unwrap_or(0) as i32;
        let j = (i + d).clamp(0, rows.len() as i32 - 1) as usize;
        self.row = rows[j];
    }

    /// How many choices the Area row has: each area of the disc, and "Both" when it has two.
    pub fn area_choices(&self) -> usize {
        match self.info.as_ref().map_or(0, |i| i.area_names.len()) {
            n if n > 1 => n + 1,
            n => n,
        }
    }
    /// The chosen area; "Both" after the last one.
    pub fn area_name(&self) -> Option<&str> {
        let names = &self.info.as_ref()?.area_names;
        match names.get(self.area) {
            Some(n) => Some(n),
            None if names.len() > 1 => Some("Both"),
            None => None,
        }
    }
    /// What the copy is asked for: by name, since a disc can have a multichannel area alone.
    pub fn area_pick(&self) -> AreaPick {
        match self.area_name() {
            Some("Both") => AreaPick::Both,
            Some("Multichannel") => AreaPick::Multichannel,
            _ => AreaPick::Stereo,
        }
    }
    pub fn source(&self) -> Result<DiscSource, String> {
        if self.ps3 {
            let port: u16 = self
                .port
                .trim()
                .parse()
                .map_err(|_| "Port must be a number from 1 to 65535".to_string())?;
            if port == 0 || self.host.trim().is_empty() {
                return Err("Enter the PS3 address and port".into());
            }
            Ok(DiscSource::Ps3 {
                host: self.host.trim().into(),
                port,
            })
        } else if self.iso.is_empty() {
            Err("Choose an ISO first".into())
        } else {
            Ok(DiscSource::Iso(self.iso.clone()))
        }
    }
}

pub struct Model {
    pub engine: Box<dyn Engine>,
    pub page: Page,
    pub out_dir: String,
    pub results: Vec<DoneRecord>,
    pub convert: Queue,
    pub upsample: Queue,
    pub measure: Measure,
    pub disc: Disc,
    pub notice: Option<String>,
    pub formats_iso: Vec<String>,
    pub formats_ps3: Vec<String>,
    pub measure_note: Option<String>,
    pub profiles: Vec<String>,
    pub converters: Vec<String>,
}

impl Model {
    pub fn new(engine: Box<dyn Engine>, out_dir: String) -> Self {
        Model {
            page: Page::Disc,
            out_dir,
            results: vec![],
            convert: Queue::new("Conversion", engine.convert_presets()),
            upsample: Queue::new("Upsample", engine.upsample_presets()),
            measure: Measure {
                profile: 0,
                converter: 0,
                pct: None,
                job: None,
                result: None,
                err: None,
            },
            disc: Disc {
                ps3: false,
                iso: String::new(),
                host: String::new(),
                port: "2002".into(),
                connecting: None,
                info: None,
                fmt: 0,
                area: 0,
                copy: None,
                copy_ms: 0,
                copied: None,
                err: None,
                note: String::new(),
                lookup: String::new(),
                row: DiscRow::Source,
            },
            notice: None,
            formats_iso: engine.disc_formats(false),
            formats_ps3: engine.disc_formats(true),
            measure_note: engine.measure_note(),
            profiles: engine.profiles(),
            converters: engine.converters(),
            engine,
        }
    }

    pub fn queue(&self, p: Page) -> Option<&Queue> {
        match p {
            Page::Convert => Some(&self.convert),
            Page::Upsample => Some(&self.upsample),
            _ => None,
        }
    }
    pub fn queue_mut(&mut self, p: Page) -> Option<&mut Queue> {
        match p {
            Page::Convert => Some(&mut self.convert),
            Page::Upsample => Some(&mut self.upsample),
            _ => None,
        }
    }

    pub fn formats(&self) -> &[String] {
        if self.disc.ps3 {
            &self.formats_ps3
        } else {
            &self.formats_iso
        }
    }

    pub fn cancel_queue(&mut self, p: Page) {
        let mut ids = vec![];
        if let Some(q) = self.queue_mut(p) {
            for f in q.files.iter_mut().filter(|f| f.state == State::Running) {
                f.state = State::Cancelled;
                ids.extend(f.job.take());
            }
            q.running = false;
        }
        for id in ids {
            self.engine.cancel(id);
        }
    }

    /// Probe the chosen ISO or PS3. The disc info arrives as an event.
    pub fn connect(&mut self) {
        if self.disc.connecting.is_some() {
            return;
        }
        match self.disc.source() {
            Ok(src) => {
                self.disc.info = None;
                self.disc.copied = None;
                self.disc.err = None;
                self.disc.lookup.clear();
                self.disc.connecting = Some(self.engine.submit(Job::DiscProbe(src)));
            }
            Err(e) => self.notice = Some(e),
        }
    }
    pub fn start_copy(&mut self) {
        if self.disc.copy.is_some() || self.disc.info.is_none() {
            return;
        }
        if let Ok(source) = self.disc.source() {
            self.disc.copied = None;
            self.disc.err = None;
            let job = Job::DiscCopy {
                source,
                out_dir: self.out_dir.clone(),
                format: self.disc.fmt,
                area: self.disc.area_pick(),
            };
            self.disc.copy_ms = 0;
            self.disc.note.clear();
            self.disc.copy = Some((self.engine.submit(job), 0.0));
        }
    }
    pub fn cancel_copy(&mut self) {
        if let Some((id, _)) = self.disc.copy.take() {
            self.engine.cancel(id);
            self.notice = Some("Disc copy cancelled".into());
        }
    }
    pub fn run_measure(&mut self) {
        if self.measure.job.is_some() {
            return;
        }
        if self.converters.is_empty() {
            self.notice = Some(self.measure_note.clone().unwrap_or_else(|| "No converter to measure".into()));
            return;
        }
        self.measure.result = None;
        self.measure.err = None;
        self.measure.pct = Some(0.0);
        self.measure.job = Some(self.engine.submit(Job::Measure {
            converter: self.measure.converter,
            profile: self.measure.profile,
        }));
    }
    pub fn cancel_measure(&mut self) {
        if let Some(id) = self.measure.job.take() {
            self.engine.cancel(id);
            self.measure.pct = None;
            self.notice = Some("Measurement cancelled".into());
        }
    }

    pub fn measuring(&self) -> bool {
        self.measure.job.is_some()
    }

    fn pump_queues(&mut self) {
        let out = self.out_dir.clone();
        for page in [Page::Convert, Page::Upsample] {
            let q = self.queue_mut(page).unwrap();
            if !q.running {
                continue;
            }
            if q.files.iter().any(|f| f.state == State::Running) {
                continue;
            }
            let preset = q.preset;
            match q.files.iter().position(|f| f.state == State::Queued) {
                None => {
                    q.running = false;
                    self.notice = Some(format!("{} queue finished", q.kind));
                }
                Some(i) => {
                    let input = q.files[i].path.clone();
                    let job = if page == Page::Convert {
                        Job::Convert {
                            input,
                            out_dir: out.clone(),
                            preset,
                        }
                    } else {
                        Job::Upsample {
                            input,
                            out_dir: out.clone(),
                            preset,
                        }
                    };
                    let id = self.engine.submit(job);
                    let f = &mut self.queue_mut(page).unwrap().files[i];
                    f.state = State::Running;
                    f.job = Some(id);
                    f.pct = 0.0;
                    f.elapsed_ms = 0;
                }
            }
        }
    }

    pub fn tick(&mut self, dt: u64) {
        self.pump_queues();
        for ev in self.engine.poll(dt) {
            self.apply(ev, dt);
        }
        self.pump_queues();
        for q in [&mut self.convert, &mut self.upsample] {
            for f in q.files.iter_mut().filter(|f| f.state == State::Running) {
                f.elapsed_ms += dt;
            }
        }
        if self.disc.copy.is_some() {
            self.disc.copy_ms += dt;
        }
    }

    fn apply(&mut self, ev: Ev, _dt: u64) {
        let (id, fin) = match &ev {
            Ev::Progress(id, p) => {
                let (id, p) = (*id, *p);
                for q in [&mut self.convert, &mut self.upsample] {
                    if let Some(f) = q.files.iter_mut().find(|f| f.job == Some(id)) {
                        f.pct = p;
                    }
                }
                if self.measure.job == Some(id) {
                    self.measure.pct = Some(p);
                }
                if let Some((jid, pct)) = &mut self.disc.copy {
                    if *jid == id {
                        *pct = p;
                    }
                }
                return;
            }
            Ev::Note(id, m) => {
                if self.disc.copy.is_some_and(|(jid, _)| jid == *id) {
                    self.disc.note = m.clone();
                }
                return;
            }
            Ev::Lookup(m) => {
                self.disc.lookup = m.clone();
                return;
            }
            Ev::Finished(id, r) => (*id, r.clone()),
        };
        // queue item?
        for page in [Page::Convert, Page::Upsample] {
            let out_dir = self.out_dir.clone();
            let q = self.queue_mut(page).unwrap();
            let preset = q.preset_name().to_string();
            if let Some(f) = q.files.iter_mut().find(|f| f.job == Some(id)) {
                f.job = None;
                match fin {
                    Ok(Outcome::File(p)) => {
                        f.state = State::Done;
                        f.pct = 100.0;
                        f.out = Some(p.clone());
                        let secs = f.elapsed_ms as f64 / 1000.0;
                        let dir = Path::new(&p).parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or(out_dir);
                        let name = f.name.clone();
                        self.results.push(DoneRecord {
                            name,
                            preset,
                            secs,
                            dir,
                            out: p,
                        });
                    }
                    Ok(_) => {
                        f.state = State::Failed;
                        f.err = Some("unexpected result".into());
                    }
                    Err(e) => {
                        f.state = State::Failed;
                        f.err = Some(e.clone());
                        self.notice = Some(format!("{}: {}", f.name, e));
                    }
                }
                return;
            }
        }
        if self.disc.connecting == Some(id) {
            self.disc.connecting = None;
            match fin {
                Ok(Outcome::Disc(d)) => {
                    self.disc.area = 0;
                    self.disc.info = Some(d);
                    // the disc is listed: the next Enter copies
                    self.disc.row = DiscRow::Copy;
                }
                Ok(_) => {}
                Err(e) => {
                    self.notice = Some(e.clone());
                    self.disc.err = Some(e);
                }
            }
        } else if matches!(self.disc.copy, Some((j, _)) if j == id) {
            self.disc.copy = None;
            match fin {
                Ok(Outcome::Copied(p)) => {
                    self.notice = Some("Disc copy finished".into());
                    let fmts = if self.disc.ps3 { &self.formats_ps3 } else { &self.formats_iso };
                    self.results.push(DoneRecord {
                        name: self.disc.info.as_ref().map(|i| i.title.clone()).unwrap_or_else(|| "Disc".into()),
                        preset: fmts.get(self.disc.fmt).cloned().unwrap_or_default(),
                        secs: self.disc.copy_ms as f64 / 1000.0,
                        dir: p.clone(),
                        out: p.clone(),
                    });
                    self.disc.copied = Some(p);
                }
                Ok(_) => {}
                Err(e) => {
                    self.notice = Some(e.clone());
                    self.disc.err = Some(e);
                }
            }
        } else if self.measure.job == Some(id) {
            self.measure.job = None;
            self.measure.pct = None;
            match fin {
                Ok(Outcome::Measured(m)) => {
                    self.measure.result = Some(m);
                    self.notice = Some("Measurement finished".into());
                }
                Ok(_) => {}
                Err(e) => {
                    self.notice = Some(e.clone());
                    self.measure.err = Some(e);
                }
            }
        }
    }

    pub fn busy(&self) -> bool {
        self.convert.running
            || self.upsample.running
            || self.disc.connecting.is_some()
            || self.disc.copy.is_some()
            || self.measure.job.is_some()
    }
}

pub fn fmt_size(n: u64) -> String {
    if n > 1_000_000 {
        format!("{:.1} MB", n as f64 / 1e6)
    } else {
        format!("{} kB", n / 1000)
    }
}
