//! `dsd-toolbox-sacd`: the pysacd commands in Rust. Copies SACDs from an ISO image or a PS3
//! running SACD Ripper (`HOST:PORT`) to DSF or DSDIFF, and lists their TOC.

use clap::{Parser, Subcommand};
use dsd_toolbox_sacd::event::Event;
use dsd_toolbox_sacd::text::for_terminal;
use dsd_toolbox_sacd::{copy, from_spec, read_info, Areas, CancelToken, Container, DiscSource, Error, Options, Want};
use std::io::Write;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "dsd-toolbox-sacd",
    version,
    about = "Copy SACDs from an ISO image or a PS3 (SACD Ripper) to DSF and DSDIFF files"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
#[allow(clippy::large_enum_variant)]
enum Cmd {
    /// Print the TOC of SACD ISO images, or of a disc in a PS3 (HOST:PORT)
    Toc {
        /// Emit JSON
        #[arg(long)]
        json: bool,
        images: Vec<String>,
    },
    /// Extract tracks to DSF or DSDIFF and tag them
    Convert(ConvertArgs),
    /// Submit the disc's ISRCs to MusicBrainz (the recordings of the matching release)
    IsrcSubmit(IsrcArgs),
    /// Serve an ISO like a PS3 running SACD Ripper (for testing network clients)
    Ps3sim {
        image: PathBuf,
        /// Address to listen on (a free port with 127.0.0.1:0)
        #[arg(long, default_value = "127.0.0.1:2002")]
        listen: std::net::SocketAddr,
        /// Bytes per second the PS3 drive delivers (0: unlimited)
        #[arg(long, default_value_t = 0.0)]
        rate: f64,
        /// Seconds of delay per request
        #[arg(long, default_value_t = 0.0)]
        latency: f64,
    },
}

#[derive(clap::Args)]
struct IsrcArgs {
    /// MusicBrainz user name (asked for on standard input when absent)
    #[arg(short = 'u', long)]
    user: Option<String>,
    /// Show the release, the ISRCs and the request that would be sent; send nothing. The
    /// lookup of the release is still made (read only), and no password is asked for.
    #[arg(short = 'n', long)]
    dry_run: bool,
    /// Use this MusicBrainz release (an id) instead of searching
    #[arg(long)]
    mb_release: Option<String>,
    /// Search MusicBrainz by title and artist when the barcode and catalogue number find nothing
    #[arg(long)]
    mb_text_search: bool,
    /// Developer: answer MusicBrainz requests from the recordings in this folder
    #[arg(long, hide = true)]
    mb_replay: Option<PathBuf>,
    /// The SACD ISO image
    image: String,
}

#[derive(clap::Args)]
struct ConvertArgs {
    /// Output format: dsf, dff (DSDIFF, DST decoded) or dff-dst (DSDIFF keeping DST)
    #[arg(short = 'f', long, default_value = "dsf")]
    format: String,
    #[arg(short = 'o', long, default_value = ".")]
    output_dir: PathBuf,
    #[arg(long)]
    dir_template: Option<String>,
    #[arg(long)]
    file_template: Option<String>,
    #[arg(long)]
    stereo_edition: Option<String>,
    #[arg(long)]
    multichannel_edition: Option<String>,
    /// stereo, multichannel or both
    #[arg(short = 'a', long, default_value = "stereo")]
    areas: String,
    /// This is disc N of an M-disc set
    #[arg(long, value_name = "N/M")]
    disc: Option<String>,
    /// Only these tracks, e.g. 1,4,5
    #[arg(short = 't', long)]
    tracks: Option<String>,
    #[arg(long)]
    pauses: bool,
    #[arg(long)]
    allow_silence: bool,
    #[arg(long)]
    salvage: bool,
    /// Read the area up to a track far into it instead of starting there provisionally
    /// (exact on a well-formed disc; slower from a network share)
    #[arg(long)]
    exact: bool,
    #[arg(long, hide = true)]
    seek_min_gap: Option<u64>,
    #[arg(long)]
    overwrite: bool,
    #[arg(long)]
    portable_names: bool,
    /// ID3 version for DSF (3 or 4)
    #[arg(long, default_value_t = 3)]
    id3_version: u8,
    /// Show the paths only
    #[arg(short = 'n', long)]
    dry_run: bool,
    /// Value of the ENCODER tag
    #[arg(long)]
    encoder: Option<String>,
    /// Worker threads for DST decoding (default: all CPUs)
    #[arg(short = 'j', long)]
    jobs: Option<usize>,
    /// One JSON object per progress event on standard output
    #[arg(long)]
    progress_json: bool,
    /// Do not look the disc up on MusicBrainz (the lookup is on by default, as in pysacd)
    #[arg(long)]
    no_musicbrainz: bool,
    /// Use this MusicBrainz release (an id) instead of searching
    #[arg(long)]
    mb_release: Option<String>,
    /// Search MusicBrainz by title and artist when the barcode and catalogue number find nothing
    #[arg(long)]
    mb_text_search: bool,
    /// Do not embed the front cover (the cover file is still saved)
    #[arg(long)]
    no_cover: bool,
    /// Cover size: 250, 500, 1200 or full
    #[arg(long, default_value = "1200")]
    cover_size: String,
    /// Name of the cover file saved next to the tracks ("" for none)
    #[arg(long, default_value = "cover.jpg")]
    cover_file: String,
    /// Developer: answer MusicBrainz and cover requests from the recordings in this folder
    #[arg(long, hide = true)]
    mb_replay: Option<PathBuf>,
    /// Developer: record the MusicBrainz and cover responses into this folder
    #[arg(long, hide = true)]
    mb_record: Option<PathBuf>,
    images: Vec<String>,
}

fn main() {
    let cli = Cli::parse();
    let code = match cli.cmd {
        Cmd::Toc { json, images } => toc(json, &images),
        Cmd::Convert(a) => convert(a),
        Cmd::IsrcSubmit(a) => isrc_submit(&a),
        Cmd::Ps3sim {
            image,
            listen,
            rate,
            latency,
        } => ps3sim(&image, listen, rate, latency),
    };
    std::process::exit(code);
}

fn toc(json: bool, images: &[String]) -> i32 {
    let mut rc = 0;
    let mut out = Vec::new();
    for spec in images {
        let src = from_spec(spec);
        let cancel = CancelToken::new();
        let mut sink = |_: Event| {};
        let dir = std::env::temp_dir();
        let r = src
            .open(
                Want::Toc,
                &mut dsd_toolbox_sacd::source::Ctx {
                    cancel: &cancel,
                    events: &mut sink,
                    workdir: &dir,
                },
            )
            .and_then(|o| read_info(&o.image));
        match r {
            Ok(info) => {
                if json {
                    out.push(serde_json::json!({"path": spec, "disc": info}));
                } else {
                    print_info(spec, &info);
                }
            }
            Err(e) => {
                eprintln!("{spec}: {e}");
                rc = 1;
            }
        }
    }
    if json {
        let v = if out.len() == 1 {
            out.remove(0)
        } else {
            serde_json::Value::Array(out)
        };
        println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
    }
    rc
}

fn print_info(path: &str, d: &dsd_toolbox_sacd::DiscInfo) {
    let t = |s: &str| for_terminal(s);
    println!("== {}", t(path));
    let title = if d.disc_title.is_empty() { &d.album_title } else { &d.disc_title };
    let artist = if d.disc_artist.is_empty() {
        &d.album_artist
    } else {
        &d.disc_artist
    };
    println!("Disc:      {} - {}", t(artist), t(title));
    println!(
        "  version {}  hybrid={}  set {}/{}  date {}",
        d.version, d.hybrid, d.set_number, d.set_size, d.date
    );
    if !d.catalog_number.is_empty() {
        println!("  catalog   {}", t(&d.catalog_number));
    }
    for a in &d.areas {
        let total = a.playtime_frames;
        println!(
            "Area {}: {}, {}, {} tracks, {:02}:{:02}:{:02}",
            a.area,
            a.layout,
            a.coding,
            a.tracks.len(),
            total / 4500,
            total / 75 % 60,
            total % 75
        );
        for tr in &a.tracks {
            let f = tr.duration_frames;
            let who = if tr.performer.is_empty() {
                String::new()
            } else {
                format!(" [{}]", t(&tr.performer))
            };
            println!(
                "  {:2}. {:02}:{:02}:{:02}  {}{who}",
                tr.number,
                f / 4500,
                f / 75 % 60,
                f % 75,
                t(&tr.title)
            );
        }
    }
    for w in &d.warnings {
        println!("  warning: {w}");
    }
}

fn convert(a: ConvertArgs) -> i32 {
    let Some(container) = Container::parse(&a.format) else {
        eprintln!(
            "dsd-toolbox-sacd convert: format {:?} is not available here (dsf, dff, dff-dst)",
            a.format
        );
        return 2;
    };
    let Some(areas) = Areas::parse(&a.areas) else {
        eprintln!("dsd-toolbox-sacd convert: --areas is stereo, multichannel or both");
        return 2;
    };
    let mut o = Options {
        container,
        output_dir: a.output_dir.clone(),
        areas,
        ..Options::default()
    };
    if let Some(v) = a.dir_template {
        o.dir_template = v;
    }
    if let Some(v) = a.file_template {
        o.file_template = v;
    }
    if let Some(v) = a.stereo_edition {
        o.stereo_edition = v;
    }
    if let Some(v) = a.multichannel_edition {
        o.multichannel_edition = v;
    }
    if let Some(v) = a.encoder {
        o.encoder = v;
    }
    if let Some(t) = &a.tracks {
        match t.split(',').map(|s| s.trim().parse::<u32>()).collect::<Result<Vec<_>, _>>() {
            Ok(v) => o.tracks = v,
            Err(_) => {
                eprintln!("dsd-toolbox-sacd convert: --tracks is a list of numbers like 1,4,5");
                return 2;
            }
        }
    }
    if let Some(d) = &a.disc {
        match d
            .split_once('/')
            .and_then(|(n, m)| Some((n.parse::<u32>().ok()?, m.parse::<u32>().ok()?)))
        {
            Some(nm) => o.disc = Some(nm),
            None => {
                eprintln!("dsd-toolbox-sacd convert: --disc must be N/M with 1 <= N <= M, got {d:?}");
                return 2;
            }
        }
    }
    o.pauses = a.pauses;
    o.allow_silence = a.allow_silence;
    o.salvage = a.salvage;
    o.exact = a.exact;
    o.musicbrainz = !a.no_musicbrainz;
    o.mb_release = a.mb_release.clone();
    o.mb_text_search = a.mb_text_search;
    o.cover = !a.no_cover;
    o.cover_size = a.cover_size.clone();
    o.cover_file = a.cover_file.clone();
    if let Some(dir) = &a.mb_replay {
        match dsd_toolbox_sacd::musicbrainz::Replay::from_dir(dir) {
            Ok(r) => o.fetch = Some(dsd_toolbox_sacd::extract::FetchHandle(std::sync::Arc::new(r))),
            Err(e) => {
                eprintln!("dsd-toolbox-sacd convert: --mb-replay {}: {e}", dir.display());
                return 2;
            }
        }
    } else if let Some(dir) = &a.mb_record {
        o.fetch = Some(dsd_toolbox_sacd::extract::FetchHandle(std::sync::Arc::new(
            dsd_toolbox_sacd::musicbrainz::Recorder {
                inner: dsd_toolbox_sacd::musicbrainz::Live::new(),
                dir: dir.clone(),
            },
        )));
    }
    o.seek_min_gap = a.seek_min_gap;
    o.overwrite = a.overwrite;
    o.portable_names = a.portable_names;
    o.id3_version = a.id3_version;
    o.dry_run = a.dry_run;
    let json = a.progress_json;
    if let Some(j) = a.jobs {
        std::env::set_var("RAYON_NUM_THREADS", j.to_string());
    }
    let mut rc = 0;
    for spec in &a.images {
        let src = from_spec(spec);
        let cancel = CancelToken::new();
        let mut last_pct = -1i64;
        let mut on = |e: Event| {
            if json {
                println!("{}", e.to_json());
                let _ = std::io::stdout().flush();
            } else {
                human(&e, &mut last_pct);
            }
        };
        match copy(src.as_ref(), &o, &cancel, &mut on) {
            Ok(rep) => {
                if o.dry_run {
                    for p in &rep.planned {
                        println!(
                            "  {:02}:{:02}:{:02}  {}",
                            p.frames / 4500,
                            p.frames / 75 % 60,
                            p.frames % 75,
                            for_terminal(&p.path.display().to_string())
                        );
                    }
                }
                let c = rep.exit_code();
                if c == 3 {
                    eprintln!(
                        "WARNING: salvage: {} is damaged: {} gap(s) in all (listed above); the files written hold silence or filler there",
                        for_terminal(spec),
                        rep.gaps.len()
                    );
                }
                rc = if rc == 1 || c == 1 { 1 } else { rc.max(c) };
            }
            Err(Error::Cancelled) => {
                eprintln!("cancelled");
                return 130;
            }
            Err(e) => {
                if json {
                    println!("{}", serde_json::json!({"event": "error", "message": e.to_string()}));
                } else {
                    eprintln!("{}: {}", for_terminal(spec), for_terminal(&e.to_string()));
                }
                rc = 1;
            }
        }
    }
    rc
}

fn human(e: &Event, last: &mut i64) {
    match e {
        Event::Network {
            stage,
            done_sectors,
            total_sectors,
        } => {
            if *total_sectors > 0 {
                eprint!(
                    "\r  network copy: {:5.1}%  {stage}",
                    *done_sectors as f64 * 100.0 / *total_sectors as f64
                );
            }
        }
        Event::Plan { area, tracks, dirs } => eprintln!("{area}: {tracks} tracks -> {}", dirs.join(", ")),
        Event::TrackStart { .. } => {}
        Event::Progress { percent, message, .. } => {
            let p = *percent as i64;
            if p != *last && *percent < 100.0 {
                *last = p;
                eprint!("\r{message}: {p:3}%");
            }
        }
        Event::TrackDone {
            number,
            path,
            missing_frames,
            invalid_frames,
            ..
        } => {
            let w = if *missing_frames + *invalid_frames > 0 {
                format!("  WARNING {missing_frames} missing frames, {invalid_frames} DST errors")
            } else {
                String::new()
            };
            eprintln!("\r  {number:2} {}{w}", for_terminal(path));
        }
        Event::Skipped { number, path, reason } => eprintln!("  {number:2} skipped {}: {reason}", for_terminal(path)),
        Event::Gap { gap } => eprintln!("salvage: gap at {}", gap.describe()),
        Event::Note { message } => eprintln!("{}", for_terminal(message)),
        Event::Warning { message } => eprintln!("warning: {}", for_terminal(message)),
        Event::Done { files, failed, .. } => eprintln!(
            "done: {files} file(s){}",
            if *failed > 0 { format!(", {failed} failed") } else { String::new() }
        ),
    }
}

fn ps3sim(image: &std::path::Path, listen: std::net::SocketAddr, rate: f64, latency: f64) -> i32 {
    use dsd_toolbox_sacd::ps3::sim::{SimOptions, Simulator};
    let areas = match dsd_toolbox_sacd::source::IsoSource(image.to_path_buf())
        .open(
            Want::Toc,
            &mut dsd_toolbox_sacd::source::Ctx {
                cancel: &CancelToken::new(),
                events: &mut |_| {},
                workdir: &std::env::temp_dir(),
            },
        )
        .and_then(|o| dsd_toolbox_sacd::source::open_disc(&o.image))
    {
        Ok(d) => d
            .toc()
            .areas
            .iter()
            .take(2)
            .map(|a| (i64::from(a.audio_start_lsn), i64::from(a.audio_end_lsn)))
            .collect::<Vec<_>>(),
        Err(e) => {
            eprintln!("{}: {e}", image.display());
            return 1;
        }
    };
    let mut o = SimOptions::new(image);
    o.bind = listen;
    o.areas = areas;
    o.rate = rate;
    o.latency = std::time::Duration::from_secs_f64(latency);
    let sim = match Simulator::start(o) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("ps3sim: cannot listen: {e}");
            return 1;
        }
    };
    println!("listening {}", sim.address);
    let _ = std::io::stdout().flush();
    eprintln!(
        "serving {} as a SACD Ripper server on {} (Ctrl-C to stop)",
        image.display(),
        sim.address
    );
    loop {
        std::thread::sleep(std::time::Duration::from_secs(3600));
    }
}

/// One line from standard input. On a terminal the prompt goes to standard error first, and for a
/// password the echo is switched off (Unix `stty`) and restored afterwards.
fn read_line(prompt: &str, secret: bool) -> Option<String> {
    use std::io::{BufRead, IsTerminal};
    let tty = std::io::stdin().is_terminal();
    if tty {
        eprint!("{prompt}");
        let _ = std::io::stderr().flush();
    }
    let hide = tty && secret && cfg!(unix);
    let stty = |arg: &str| {
        let _ = std::process::Command::new("stty")
            .arg(arg)
            .stdin(std::process::Stdio::inherit())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    };
    if hide {
        stty("-echo");
    }
    let mut line = String::new();
    let n = std::io::stdin().lock().read_line(&mut line).ok();
    if hide {
        stty("echo");
        eprintln!();
    }
    (n? > 0).then(|| line.trim_end_matches(['\r', '\n']).to_string())
}

fn isrc_submit(a: &IsrcArgs) -> i32 {
    use dsd_toolbox_sacd::isrc;
    use dsd_toolbox_sacd::musicbrainz::{self as mb, Client, Credentials, Fetch, Live};
    let fail = |m: &str| {
        eprintln!("dsd-toolbox-sacd isrc-submit: {}", for_terminal(m));
        1
    };
    let disc = match dsd_toolbox_sacd::source::IsoSource(PathBuf::from(&a.image))
        .open(
            Want::Toc,
            &mut dsd_toolbox_sacd::source::Ctx {
                cancel: &CancelToken::new(),
                events: &mut |_| {},
                workdir: &std::env::temp_dir(),
            },
        )
        .and_then(|o| dsd_toolbox_sacd::source::open_disc(&o.image))
    {
        Ok(d) => d,
        Err(e) => return fail(&format!("{}: {e}", a.image)),
    };
    let toc = disc.toc();
    let view = mb::disc_view(toc);
    let Some(area) = view.stereo.clone() else {
        return fail("the disc has no stereo area");
    };
    let replay;
    let live;
    let fetch: &dyn Fetch = match &a.mb_replay {
        Some(dir) => match mb::Replay::from_dir(dir) {
            Ok(r) => {
                replay = r;
                &replay
            }
            Err(e) => return fail(&format!("--mb-replay {}: {e}", dir.display())),
        },
        None => {
            live = Live::new();
            &live
        }
    };
    let client = Client::new(fetch);
    let found = match client.find_release(&view, &area, a.mb_release.as_deref(), a.mb_text_search, 3.0) {
        Ok(Some(m)) => m,
        Ok(None) => return fail("no confident MusicBrainz match for this disc; give the release with --mb-release"),
        Err(e) => return fail(&format!("MusicBrainz lookup failed: {e}")),
    };
    let plan = match isrc::plan(&found, &area) {
        Ok(p) => p,
        Err(e) => return fail(&e.to_string()),
    };
    println!(
        "release https://musicbrainz.org/release/{} ({}, matched by {})",
        plan.release,
        for_terminal(found.release.title.as_deref().unwrap_or("?")),
        found.method
    );
    for s in &plan.submissions {
        println!("  track {:2}  {}  recording {}", s.track, s.isrc, s.recording);
    }
    for s in &plan.skipped {
        println!("  skipped: {}", for_terminal(s));
    }
    println!(
        "{} to submit, {} already on MusicBrainz, {} skipped",
        plan.submissions.len(),
        plan.already,
        plan.skipped.len()
    );
    if a.dry_run {
        println!("dry run: would POST to {}", client.submit_url());
        for b in isrc::bodies(&plan.submissions) {
            println!("{b}");
        }
        return 0;
    }
    if plan.submissions.is_empty() {
        return 0;
    }
    let Some(user) = a.user.clone().or_else(|| read_line("MusicBrainz user name: ", false)) else {
        return fail("no user name (use --user, or give it on standard input)");
    };
    let Some(password) = read_line("MusicBrainz password: ", true).filter(|p| !p.is_empty()) else {
        return fail("no password on standard input");
    };
    let auth = Credentials { user, password };
    match isrc::submit(&client, &plan, &auth) {
        Ok(n) => {
            println!("submitted {} ISRC(s) in {n} request(s)", plan.submissions.len());
            0
        }
        Err(e) => fail(&format!("submission failed: {e}")),
    }
}
