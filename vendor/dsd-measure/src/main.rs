//! `dsd-measure` command line. Commands ported so far: `file`, `stimulus`, `versions`.

use dsd_measure::control::{Control, Flag};
use dsd_measure::dsd::Kind;
use dsd_measure::fileanalysis;
use std::path::Path;
use std::process::ExitCode;

fn usage() -> ExitCode {
    eprintln!(
        "usage: dsd-measure <command>\n\n\
         commands:\n  \
         file PATH [--no-spectrum] [--out FILE]   level, dynamic range and spectrum of a DSF or DFF file (JSON on stdout or FILE)\n  \
         stimulus --out FILE.dsf|.dff [--rate HZ] [--seconds S] [--freq HZ] [--level DBFS]\n                                          write a sine through the reference modulator (default DSD64, 10 s, 1 kHz, -6.02 dBFS)\n  \
         versions                                 print the version\n\n\
         not ported yet: run, quick, null, modcheck, gate, dr, ui"
    );
    ExitCode::from(2)
}

fn opt<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(|s| s.as_str())
}

fn progress_flag() -> Flag {
    let mut f = Flag::new();
    f.on_progress = Some(Box::new(|frac, text| eprint!("\r{:5.1} %  {:<28}", frac * 100.0, text)));
    f
}

/// Peak resident memory of this process in MB (Linux), for `--stats`.
fn peak_mb() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let kb: u64 = s
        .lines()
        .find(|l| l.starts_with("VmHWM"))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()?;
    Some(kb / 1024)
}

fn main() -> ExitCode {
    let t0 = std::time::Instant::now();
    let code = run();
    if std::env::args().any(|a| a == "--stats") {
        eprintln!(
            "stats: wall {:.1} s, peak RSS {} MB",
            t0.elapsed().as_secs_f64(),
            peak_mb().unwrap_or(0)
        );
    }
    code
}

fn run() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else { return usage() };
    match cmd.as_str() {
        "versions" => {
            println!("dsd-measure {} (Rust)", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        "file" => {
            let Some(path) = args.get(1).filter(|a| !a.starts_with("--")) else {
                return usage();
            };
            let ctl = progress_flag();
            let res = fileanalysis::analyse_file(
                Path::new(path),
                &ctl,
                !args.iter().any(|a| a == "--no-spectrum"),
                Path::new(path).file_name().and_then(|s| s.to_str()),
            );
            eprintln!();
            match res {
                Ok(v) => {
                    let text = serde_json::to_string_pretty(&v).unwrap();
                    match opt(&args, "--out") {
                        Some(o) => std::fs::write(o, text).expect("write results"),
                        None => println!("{text}"),
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("dsd-measure: {e}");
                    ExitCode::from(1)
                }
            }
        }
        "stimulus" => {
            let Some(out) = opt(&args, "--out") else { return usage() };
            let rate: u32 = opt(&args, "--rate").map_or(2_822_400, |v| v.parse().expect("--rate"));
            let secs: f64 = opt(&args, "--seconds").map_or(10.0, |v| v.parse().expect("--seconds"));
            let f0: f64 = opt(&args, "--freq").map_or(1000.0, |v| v.parse().expect("--freq"));
            let level: f64 = opt(&args, "--level").map_or(dsd_measure::levels::ref_dbfs(), |v| v.parse().expect("--level"));
            let fs = 352_800u32.min(rate);
            let n = (secs * fs as f64) as usize;
            let chunk = 1 << 16;
            let a = dsd_measure::levels::db_to_amp(level);
            let w = 2.0 * std::f64::consts::PI * f0;
            let src = move || -> Box<dyn Iterator<Item = Vec<f64>>> {
                Box::new(
                    (0..n)
                        .step_by(chunk)
                        .map(move |s| (s..(s + chunk).min(n)).map(|k| a * (w * (k as f64 / fs as f64)).sin()).collect()),
                )
            };
            let kind = if out.ends_with(".dff") { Kind::Dff } else { Kind::Dsf };
            let ctl = progress_flag();
            let r = dsd_measure::encodefile::encode_to_file(&src, n, fs, rate, kind, Path::new(out), &ctl as &dyn Control);
            eprintln!();
            match r {
                Ok(info) => {
                    println!("wrote {out}: {} ({} overloaded samples)", info.ntf, info.overload_samples);
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("dsd-measure: {e}");
                    ExitCode::from(1)
                }
            }
        }
        _ => usage(),
    }
}
