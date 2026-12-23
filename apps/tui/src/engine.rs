//! The narrow adapter between the UI and whatever does the work. The UI and `model` only know this trait;
//! `FakeEngine` (timers, used by `--dump` and UI tests) and `CoreEngine` (dsd_toolbox_core) implement it.

use std::collections::HashMap;

pub type JobId = u64;

#[derive(Clone, Debug, PartialEq)]
pub enum DiscSource {
    Iso(String),
    Ps3 { host: String, port: u16 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrackInfo {
    pub no: u32,
    pub title: String,
    pub area: String,
    pub len: String,
}

/// The areas a copy takes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AreaPick {
    Stereo,
    Multichannel,
    Both,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiscInfo {
    pub title: String,
    /// Names of the areas on the disc ("Stereo", "Multichannel"); empty for a PS3 whose disc cannot be listed.
    pub area_names: Vec<String>,
    /// One line about the areas for the Disc box.
    pub areas: String,
    pub tracks: Vec<TrackInfo>,
    /// Extra line for the Disc box (for example what a PS3 reported).
    pub note: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MeasureResult {
    pub subject: String,
    /// (label, value) rows, shown as a table.
    pub rows: Vec<(String, String)>,
    pub verdict: String,
}

#[derive(Clone, Debug)]
pub enum Job {
    Convert {
        input: String,
        out_dir: String,
        preset: usize,
    },
    Upsample {
        input: String,
        out_dir: String,
        preset: usize,
    },
    DiscProbe(DiscSource),
    DiscCopy {
        source: DiscSource,
        out_dir: String,
        format: usize,
        area: AreaPick,
    },
    Measure {
        converter: usize,
        profile: usize,
    },
}

#[derive(Clone, Debug)]
pub enum Outcome {
    /// Path of the file written.
    File(String),
    Disc(DiscInfo),
    Copied(String),
    Measured(MeasureResult),
}

#[derive(Clone, Debug)]
pub enum Ev {
    /// Percent 0..=100.
    Progress(JobId, f64),
    Finished(JobId, Result<Outcome, String>),
    /// What a running job is doing, in words (e.g. waiting for MusicBrainz).
    Note(JobId, String),
    /// How the MusicBrainz lookup of the loaded disc goes, in words.
    Lookup(String),
}

pub trait Engine {
    fn submit(&mut self, job: Job) -> JobId;
    fn cancel(&mut self, id: JobId);
    /// Collect events. `dt_ms` is the time since the last call (only the fake engine uses it).
    fn poll(&mut self, dt_ms: u64) -> Vec<Ev>;
    fn convert_presets(&self) -> Vec<String>;
    fn upsample_presets(&self) -> Vec<String>;
    fn disc_formats(&self, ps3: bool) -> Vec<String>;
    fn profiles(&self) -> Vec<String>;
    /// Converters Measure can compare (empty when Measure cannot run).
    fn converters(&self) -> Vec<String>;
    /// Why Measure cannot run, if it cannot.
    fn measure_note(&self) -> Option<String>;
    /// True when the engine really reads and writes audio.
    fn is_real(&self) -> bool;
}

// ---------------------------------------------------------------- fake

struct FakeJob {
    job: Job,
    ms: u64,
    total: u64,
}

#[derive(Default)]
pub struct FakeEngine {
    next: JobId,
    jobs: HashMap<JobId, FakeJob>,
}

impl FakeEngine {
    pub fn new() -> Self {
        FakeEngine::default()
    }
}

pub fn fake_disc() -> DiscInfo {
    let t = |no: u32, title: &str, area: &str, len: &str| TrackInfo {
        no,
        title: title.into(),
        area: area.into(),
        len: len.into(),
    };
    DiscInfo {
        title: "Example Quartet: Test Album (demo disc)".into(),
        area_names: vec!["Stereo".into(), "Multichannel".into()],
        areas: "2 (Stereo, Multichannel)".into(),
        note: String::new(),
        tracks: vec![
            t(1, "Opening", "Stereo", "4:12"),
            t(2, "Second Movement", "Stereo", "6:03"),
            t(3, "Interlude", "Stereo", "2:47"),
            t(4, "Finale", "Stereo", "7:30"),
            t(5, "Opening", "Multichannel", "4:12"),
            t(6, "Second Movement", "Multichannel", "6:03"),
            t(7, "Interlude", "Multichannel", "2:47"),
            t(8, "Finale", "Multichannel", "7:30"),
        ],
    }
}

impl Engine for FakeEngine {
    fn submit(&mut self, job: Job) -> JobId {
        self.next += 1;
        let total = match &job {
            Job::Convert { input, .. } | Job::Upsample { input, .. } => {
                (std::fs::metadata(input).map(|m| m.len()).unwrap_or(2_800_000) / 600).max(2500)
            }
            Job::DiscProbe(_) => 900,
            Job::DiscCopy { .. } => 8000,
            Job::Measure { .. } => 10_000,
        };
        self.jobs.insert(self.next, FakeJob { job, ms: 0, total });
        self.next
    }
    fn cancel(&mut self, id: JobId) {
        self.jobs.remove(&id);
    }
    fn poll(&mut self, dt: u64) -> Vec<Ev> {
        let mut out = vec![];
        let mut done = vec![];
        let mut ids: Vec<JobId> = self.jobs.keys().copied().collect();
        ids.sort();
        for id in ids {
            let j = self.jobs.get_mut(&id).unwrap();
            j.ms += dt;
            let pct = (j.ms as f64 / j.total as f64 * 100.0).min(100.0);
            out.push(Ev::Progress(id, pct));
            if pct >= 100.0 {
                let o = match &j.job {
                    Job::Convert { input, out_dir, .. } | Job::Upsample { input, out_dir, .. } => {
                        let n = std::path::Path::new(input)
                            .file_stem()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        Outcome::File(format!("{}/{}.out", out_dir, n))
                    }
                    Job::DiscProbe(_) => Outcome::Disc(fake_disc()),
                    Job::DiscCopy { out_dir, .. } => Outcome::Copied(out_dir.clone()),
                    Job::Measure { converter, .. } => Outcome::Measured(MeasureResult {
                        subject: format!("converter {}", converter + 1),
                        rows: vec![
                            ("Peak level".into(), "-6.1 dBFS".into()),
                            ("Noise floor".into(), "-118 dB (20 Hz to 20 kHz)".into()),
                            ("Ultrasonic energy".into(), "Normal for DSD64".into()),
                            ("Clipping".into(), "None found".into()),
                        ],
                        verdict: "Healthy".into(),
                    }),
                };
                out.push(Ev::Finished(id, Ok(o)));
                done.push(id);
            }
        }
        for id in done {
            self.jobs.remove(&id);
        }
        out
    }
    fn convert_presets(&self) -> Vec<String> {
        vec![
            "WAV 24-bit / 88.2 kHz".into(),
            "FLAC 24-bit / 176.4 kHz".into(),
            "WAV 24-bit / 44.1 kHz".into(),
        ]
    }
    fn upsample_presets(&self) -> Vec<String> {
        vec!["DSD128".into(), "DSD256".into()]
    }
    fn disc_formats(&self, _ps3: bool) -> Vec<String> {
        vec!["DSF".into(), "DFF".into(), "FLAC".into()]
    }
    fn measure_note(&self) -> Option<String> {
        None
    }
    fn profiles(&self) -> Vec<String> {
        vec!["Quick check".into(), "Full analysis".into()]
    }
    fn converters(&self) -> Vec<String> {
        vec!["dsd2pcm 0.2.2".into(), "ffmpeg 7.1".into(), "SoX 14.4".into()]
    }
    fn is_real(&self) -> bool {
        false
    }
}
