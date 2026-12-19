//! Class B devices (PCM in, DSD out) and the reference decoder behind them, with the DSD held on
//! disk. A device writes a DSF; the chain decodes it a piece at a time. Nothing here keeps a whole
//! record's bits in memory: memory is bounded by the piece size and by the PCM that the caller asks
//! for (a decoded record at 352.8 kHz), never by the DSD rate.

use crate::control::Control;
use crate::decode::decode_stream;
use crate::dsd::{DsdFile, Kind};
use crate::encodefile::encode_to_file;
use crate::error::{Error, Result};
use crate::modulator::EncodeInfo;
use crate::wav::{write_wav, Subtype};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Bits read from a file and handed to the decoder at a time.
pub const READ_PIECE: usize = 1 << 22;
/// The reference modulator clips its input at the 71.43 % peak level, plus a hair for the test signal.
pub const PEAK_LIMIT: f64 = 0.7143 * 1.0005;

static WORK_N: AtomicUsize = AtomicUsize::new(0);

/// A private temporary directory, removed with the value.
pub struct Work {
    dir: PathBuf,
    n: usize,
}

impl Work {
    pub fn new(base: Option<&Path>) -> Result<Self> {
        let b = base.map(|p| p.to_path_buf()).unwrap_or_else(std::env::temp_dir);
        let dir = b.join(format!("dsdm-{}-{}", std::process::id(), WORK_N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir)?;
        Ok(Work { dir, n: 0 })
    }
    pub fn path(&mut self, name: &str) -> PathBuf {
        self.n += 1;
        self.dir.join(format!("{}-{name}", self.n))
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// What a class B device wrote: one or more DSD files that together hold every channel.
pub struct DsdOut {
    files: Vec<DsdFile>,
    /// (file, channel in that file) per output channel
    map: Vec<(usize, usize)>,
    pub rate: u32,
    pub log: Vec<(String, String)>,
}

impl DsdOut {
    pub fn from_one(f: DsdFile) -> Self {
        let map = (0..f.channels).map(|c| (0, c)).collect();
        let rate = f.rate;
        DsdOut {
            files: vec![f],
            map,
            rate,
            log: vec![],
        }
    }
    pub fn from_mono(files: Vec<DsdFile>) -> Self {
        let rate = files[0].rate;
        let map = (0..files.len()).map(|i| (i, 0)).collect();
        DsdOut {
            files,
            map,
            rate,
            log: vec![],
        }
    }
    pub fn channels(&self) -> usize {
        self.map.len()
    }
    /// Samples (bits) per channel.
    pub fn samples(&self) -> usize {
        self.files[0].samples
    }
    /// Bits `start..stop` of channel `ch` (+1 / -1; outside the file reads 0).
    pub fn bits(&self, ch: usize, start: usize, stop: usize) -> Result<Vec<i8>> {
        let (f, c) = self.map[ch];
        self.files[f].bits(c, start, stop)
    }
    /// Feed bits `start..stop` of channel `ch` to `each` in pieces of [`READ_PIECE`].
    pub fn for_each_piece(&self, ch: usize, start: usize, stop: usize, ctl: &dyn Control, mut each: impl FnMut(&[i8])) -> Result<()> {
        let mut s = start;
        while s < stop {
            if ctl.cancelled() {
                return Err(Error::Cancelled);
            }
            let e = (s + READ_PIECE).min(stop);
            each(&self.bits(ch, s, e)?);
            s = e;
        }
        Ok(())
    }
    /// The reference decoder over bits `start..stop` of channel `ch`, whole record in memory as PCM.
    pub fn decode_range(&self, ch: usize, start: usize, stop: usize, out_rate: u32, passband: f64, ctl: &dyn Control) -> Result<Vec<f64>> {
        let err: Cell<Option<Error>> = Cell::new(None);
        let n = stop - start;
        let pieces = (start..stop).step_by(READ_PIECE).map(|s| {
            let e = (s + READ_PIECE).min(stop);
            if err.take_is_set() {
                return vec![0i8; e - s];
            }
            match self.bits(ch, s, e) {
                Ok(b) if !ctl.cancelled() => b,
                Ok(_) => {
                    err.set(Some(Error::Cancelled));
                    vec![0i8; e - s]
                }
                Err(x) => {
                    err.set(Some(x));
                    vec![0i8; e - s]
                }
            }
        });
        let y: Vec<f64> = decode_stream(pieces, n, self.rate, out_rate, passband)?.flatten().collect();
        match err.into_inner() {
            Some(e) => Err(e),
            None => Ok(y),
        }
    }
    pub fn decode(&self, ch: usize, out_rate: u32, passband: f64, ctl: &dyn Control) -> Result<Vec<f64>> {
        self.decode_range(ch, 0, self.samples(), out_rate, passband, ctl)
    }
}

trait TakeIsSet {
    fn take_is_set(&self) -> bool;
}
impl TakeIsSet for Cell<Option<Error>> {
    fn take_is_set(&self) -> bool {
        let v = self.take();
        let set = v.is_some();
        self.set(v);
        set
    }
}

/// A converter under test: PCM in, DSD out (class B).
pub trait Device: Sync {
    fn name(&self) -> &str;
    fn dsd_rate(&self) -> u32;
    fn gain_db(&self) -> f64 {
        0.0
    }
    /// Convert `x[channel][sample]` at `fs`. The DSD is written to files under `work`.
    fn pcm_to_dsd(&self, x: &[Vec<f64>], fs: u32, tag: &str, work: &mut Work, ctl: &dyn Control) -> Result<DsdOut>;
}

/// The built-in reference modulator as a device (the stand-in used by the memory check).
pub struct ReferenceDevice {
    pub name: String,
    pub dsd_rate: u32,
    pub gain_db: f64,
}

impl ReferenceDevice {
    pub fn new(dsd_rate: u32) -> Self {
        ReferenceDevice {
            name: "reference".into(),
            dsd_rate,
            gain_db: 0.0,
        }
    }
}

impl Device for ReferenceDevice {
    fn name(&self) -> &str {
        &self.name
    }
    fn dsd_rate(&self) -> u32 {
        self.dsd_rate
    }
    fn gain_db(&self) -> f64 {
        self.gain_db
    }
    fn pcm_to_dsd(&self, x: &[Vec<f64>], fs: u32, tag: &str, work: &mut Work, ctl: &dyn Control) -> Result<DsdOut> {
        let mut files = vec![];
        let mut info: Option<EncodeInfo> = None;
        for (i, c) in x.iter().enumerate() {
            let path = work.path(&format!("{tag}-{i}.dsf"));
            let n = c.len();
            let chunk = 1 << 16;
            let src = move || -> Box<dyn Iterator<Item = Vec<f64>> + '_> {
                Box::new(
                    c.chunks(chunk)
                        .map(|p| p.iter().map(|v| v.clamp(-PEAK_LIMIT, PEAK_LIMIT)).collect()),
                )
            };
            info = Some(encode_to_file(&src, n, fs, self.dsd_rate, Kind::Dsf, &path, ctl)?);
            files.push(DsdFile::open(&path)?);
        }
        let mut o = DsdOut::from_mono(files);
        if let Some(i) = info {
            o.log.push(("ntf".into(), i.ntf));
        }
        Ok(o)
    }
}

/// A command that reads a WAV (`{input}`) and writes a DSF (`{output}`); run without a shell.
pub struct CliDevice {
    pub name: String,
    pub command: String,
    pub dsd_rate: u32,
    pub gain_db: f64,
}

/// Split a command line into words: spaces separate, single and double quotes group, backslash escapes
/// outside single quotes (the part of `shlex.split` that command templates use).
pub fn split_command(s: &str) -> Result<Vec<String>> {
    let (mut out, mut cur, mut have) = (vec![], String::new(), false);
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\'' => {
                have = true;
                loop {
                    match it.next() {
                        Some('\'') => break,
                        Some(x) => cur.push(x),
                        None => return Err(Error::Invalid("no closing quotation in the command".into())),
                    }
                }
            }
            '"' => {
                have = true;
                loop {
                    match it.next() {
                        Some('"') => break,
                        Some('\\') => match it.next() {
                            Some(x @ ('"' | '\\')) => cur.push(x),
                            Some(x) => {
                                cur.push('\\');
                                cur.push(x)
                            }
                            None => return Err(Error::Invalid("no closing quotation in the command".into())),
                        },
                        Some(x) => cur.push(x),
                        None => return Err(Error::Invalid("no closing quotation in the command".into())),
                    }
                }
            }
            '\\' => {
                have = true;
                if let Some(x) = it.next() {
                    cur.push(x)
                }
            }
            c if c.is_whitespace() => {
                if have {
                    out.push(std::mem::take(&mut cur));
                    have = false;
                }
            }
            c => {
                have = true;
                cur.push(c)
            }
        }
    }
    if have {
        out.push(cur);
    }
    Ok(out)
}

impl Device for CliDevice {
    fn name(&self) -> &str {
        &self.name
    }
    fn dsd_rate(&self) -> u32 {
        self.dsd_rate
    }
    fn gain_db(&self) -> f64 {
        self.gain_db
    }
    fn pcm_to_dsd(&self, x: &[Vec<f64>], fs: u32, tag: &str, work: &mut Work, ctl: &dyn Control) -> Result<DsdOut> {
        let (i, o) = (work.path(&format!("{tag}.wav")), work.path(&format!("{tag}.dsf")));
        write_wav(&i, x, fs, Subtype::Pcm32)?;
        let words = split_command(&self.command)?;
        let words: Vec<String> = words
            .iter()
            .map(|w| w.replace("{input}", &i.to_string_lossy()).replace("{output}", &o.to_string_lossy()))
            .collect();
        let (prog, args) = words.split_first().ok_or_else(|| Error::Invalid("empty device command".into()))?;
        let mut child = Command::new(prog)
            .args(args)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()?;
        let st = loop {
            if ctl.cancelled() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::Cancelled);
            }
            if let Some(s) = child.try_wait()? {
                break s;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        if !st.success() {
            let mut e = String::new();
            if let Some(mut s) = child.stderr.take() {
                use std::io::Read;
                let _ = s.read_to_string(&mut e);
            }
            return Err(Error::Format(format!(
                "the device command failed ({st}): {}",
                e.trim().chars().take(400).collect::<String>()
            )));
        }
        let _ = std::fs::remove_file(&i);
        let f = DsdFile::open(&o)?;
        f.validate()?;
        Ok(DsdOut::from_one(f))
    }
}
