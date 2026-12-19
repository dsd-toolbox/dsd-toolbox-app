//! `Engine` backed by `dsd_toolbox_core`. Jobs run on the core's worker threads; disc probes (an ISO read
//! or a PS3 connection) run on a short thread of their own so the screen never waits.

use crate::engine::*;
use dsd_toolbox_core as c;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};

/// Probe ids live far above the core's job ids so they never collide.
const PROBE_BASE: JobId = 1 << 60;

pub const RATES: [u32; 3] = [88_200, 176_400, 352_800];
pub const MULTS: [u32; 4] = [128, 256, 512, 1024];

pub struct CoreEngine {
    core: c::Core,
    rx: Receiver<c::Event>,
    probe_tx: Sender<(JobId, Result<DiscInfo, String>)>,
    probe_rx: Receiver<(JobId, Result<DiscInfo, String>)>,
    probes: HashSet<JobId>,
    next_probe: JobId,
}

impl CoreEngine {
    pub fn new() -> Self {
        let (core, rx) = c::Core::new();
        let (probe_tx, probe_rx) = channel();
        CoreEngine {
            core,
            rx,
            probe_tx,
            probe_rx,
            probes: HashSet::new(),
            next_probe: PROBE_BASE,
        }
    }
}

fn mmss(secs: f64) -> String {
    let s = secs.round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn area_name(a: c::AreaChoice) -> &'static str {
    match a {
        c::AreaChoice::Stereo => "Stereo",
        c::AreaChoice::Multichannel => "Multichannel",
    }
}

pub fn map_disc(d: c::DiscInfo) -> DiscInfo {
    let mut tracks = vec![];
    let mut names = vec![];
    let mut desc = vec![];
    for a in &d.areas {
        let n = area_name(a.area);
        names.push(n.to_string());
        desc.push(format!("{} {} ch", n, a.channels));
        for t in &a.tracks {
            tracks.push(TrackInfo {
                no: t.number,
                title: t.title.clone(),
                area: n.to_string(),
                len: mmss(t.seconds),
            });
        }
    }
    DiscInfo {
        title: d.title,
        areas: format!("{} ({})", names.len(), desc.join(", ")),
        area_names: names,
        tracks,
        note: String::new(),
    }
}

impl Engine for CoreEngine {
    fn submit(&mut self, job: Job) -> JobId {
        let spec = match job {
            Job::Convert { input, out_dir, preset } => c::JobSpec::Convert(c::ConvertSpec {
                input: input.into(),
                out_dir: out_dir.into(),
                rate_hz: RATES[preset.min(RATES.len() - 1)],
                format: Default::default(),
                bits: 24,
            }),
            Job::Upsample { input, out_dir, preset } => {
                let mult = MULTS[(preset % MULTS.len()).min(MULTS.len() - 1)];
                let container = if preset >= MULTS.len() {
                    c::DsdContainer::Dff
                } else {
                    c::DsdContainer::Dsf
                };
                c::JobSpec::Upsample(c::UpsampleSpec {
                    input: input.into(),
                    out_dir: out_dir.into(),
                    mult,
                    container,
                })
            }
            Job::DiscProbe(src) => {
                self.next_probe += 1;
                let id = self.next_probe;
                self.probes.insert(id);
                let (tx, core) = (self.probe_tx.clone(), self.core.clone());
                std::thread::spawn(move || {
                    let r = match src {
                        DiscSource::Iso(p) => core.probe_iso(std::path::Path::new(&p)).map(map_disc),
                        DiscSource::Ps3 { host, port } => {
                            let st = core.ps3_status(&host, port);
                            if !st.reachable {
                                Err(st.message)
                            } else if !st.tool.installed {
                                Err(st.tool.problem)
                            } else {
                                Ok(DiscInfo {
                                    title: format!("PS3 at {}:{}", host, port),
                                    area_names: vec![],
                                    areas: String::new(),
                                    tracks: vec![],
                                    note: st.message,
                                })
                            }
                        }
                    };
                    let _ = tx.send((id, r));
                });
                return id;
            }
            Job::DiscCopy {
                source,
                out_dir,
                format,
                area,
            } => {
                let area = match area {
                    1 => Some(c::AreaChoice::Multichannel),
                    _ => Some(c::AreaChoice::Stereo),
                };
                match source {
                    DiscSource::Iso(p) => c::JobSpec::DiscIso(c::IsoSpec {
                        iso: PathBuf::from(p),
                        out_dir: out_dir.into(),
                        area,
                        tracks: vec![],
                        container: if format == 1 { c::DsdContainer::Dff } else { c::DsdContainer::Dsf },
                    }),
                    DiscSource::Ps3 { host, port } => c::JobSpec::DiscPs3(c::Ps3Spec {
                        host,
                        port,
                        out_dir: out_dir.into(),
                        format: match format {
                            1 => c::Ps3Format::Flac,
                            2 => c::Ps3Format::Wav,
                            _ => c::Ps3Format::Dsf,
                        },
                        area,
                        tracks: vec![],
                    }),
                }
            }
            Job::Measure { converter, profile } => {
                let name = self.converters().get(converter).cloned().unwrap_or_default();
                c::JobSpec::Measure(c::MeasureSpec {
                    converter: name,
                    profile: if profile == 1 {
                        c::MeasureProfile::Full
                    } else {
                        c::MeasureProfile::Quick
                    },
                    out_dir: c::default_output_dir(),
                })
            }
        };
        self.core.submit(spec)
    }

    fn cancel(&mut self, id: JobId) {
        if self.probes.remove(&id) {
            return;
        }
        self.core.cancel(id);
    }

    fn poll(&mut self, _dt: u64) -> Vec<Ev> {
        let mut out = vec![];
        while let Ok((id, r)) = self.probe_rx.try_recv() {
            if self.probes.remove(&id) {
                out.push(Ev::Finished(id, r.map(Outcome::Disc)));
            }
        }
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                c::Event::Job(j) => {
                    if j.state == c::JobState::Running {
                        out.push(Ev::Progress(j.id, j.pct));
                    }
                }
                c::Event::Result(r) => {
                    let res = match r.outcome {
                        c::Outcome::Done => match r.kind {
                            c::JobKind::DiscIso | c::JobKind::DiscPs3 => Ok(Outcome::Copied(r.out_dir.clone())),
                            _ => Ok(Outcome::File(r.output.clone())),
                        },
                        c::Outcome::Failed(m) => Err(m),
                        c::Outcome::Cancelled => Err("cancelled".to_string()),
                    };
                    out.push(Ev::Finished(r.id, res));
                    self.core.remove(r.id);
                }
                c::Event::Removed(_) => {}
            }
        }
        out
    }

    fn convert_presets(&self) -> Vec<String> {
        RATES.iter().map(|r| format!("WAV 24-bit / {} kHz", *r as f64 / 1000.0)).collect()
    }
    fn upsample_presets(&self) -> Vec<String> {
        let mut v: Vec<String> = MULTS.iter().map(|m| format!("DSD{} (DSF)", m)).collect();
        v.extend(MULTS.iter().map(|m| format!("DSD{} (DFF)", m)));
        v
    }
    fn disc_formats(&self, ps3: bool) -> Vec<String> {
        if ps3 {
            vec!["DSF".into(), "FLAC".into(), "WAV".into()]
        } else {
            vec!["DSF".into(), "DFF".into()]
        }
    }
    fn profiles(&self) -> Vec<String> {
        vec!["Quick check".into(), "Full analysis".into()]
    }
    fn converters(&self) -> Vec<String> {
        self.core
            .measure_status()
            .converters
            .into_iter()
            .filter(|c| c.available)
            .map(|c| c.name)
            .collect()
    }
    fn measure_note(&self) -> Option<String> {
        let s = self.core.measure_status();
        if s.tool.installed {
            None
        } else {
            Some(s.tool.problem)
        }
    }
    fn is_real(&self) -> bool {
        true
    }
}
