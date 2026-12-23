use dsd_toolbox_core::*;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn testdata(n: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata").join(n)
}
const T: Duration = Duration::from_secs(300);

fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u16le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap())
}

#[test]
fn convert_makes_a_valid_wav() {
    let dir = tempfile::tempdir().unwrap();
    let (core, rx) = Core::new();
    let id = core.submit(JobSpec::Convert(ConvertSpec {
        existing: Default::default(),
        input: testdata("test-stereo-dsd64-1khz.dsf"),
        out_dir: dir.path().into(),
        rate_hz: 88_200,
        format: PcmFormat::Wav,
        bits: 24,
    }));
    let j = core.wait(id, T).unwrap();
    assert_eq!(j.state, JobState::Done, "{}", j.message);
    let res = core.results();
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].outcome, Outcome::Done);
    let out = PathBuf::from(&res[0].output);
    let b = std::fs::read(&out).unwrap();
    assert_eq!(&b[..4], b"RIFF");
    assert_eq!(&b[8..12], b"WAVE");
    // find fmt and data
    let mut o = 12;
    let (mut ch, mut rate, mut bits, mut data) = (0, 0, 0, 0);
    while o + 8 <= b.len() {
        let sz = u32le(&b, o + 4) as usize;
        match &b[o..o + 4] {
            b"fmt " => {
                ch = u16le(&b, o + 10);
                rate = u32le(&b, o + 12);
                bits = u16le(&b, o + 22);
            }
            b"data" => {
                data = sz;
                break;
            }
            _ => {}
        }
        o += 8 + sz + (sz & 1);
    }
    assert_eq!((ch, rate, bits), (2, 88_200, 24));
    // input DSD64 stereo file: 1417308 bytes -> ~ (bytes/ch*8)/32 samples per channel
    let frames = data / (2 * 3);
    assert!(frames > 40_000 && frames < 200_000, "frames {frames}");
    // events were sent, ending with a result
    let evs: Vec<Event> = rx.try_iter().collect();
    assert!(evs.iter().any(|e| matches!(e, Event::Job(j) if j.state == JobState::Running)));
    assert!(evs.iter().any(|e| matches!(e, Event::Result(_))));
}

#[test]
fn upsample_makes_a_valid_dsf() {
    let dir = tempfile::tempdir().unwrap();
    let (core, _rx) = Core::new();
    let id = core.submit(JobSpec::Upsample(UpsampleSpec {
        existing: Default::default(),
        input: testdata("test-stereo-dsd64-440hz.dsf"),
        out_dir: dir.path().into(),
        mult: 128,
        container: DsdContainer::Dsf,
    }));
    let j = core.wait(id, T).unwrap();
    assert_eq!(j.state, JobState::Done, "{}", j.message);
    let out = PathBuf::from(&core.results()[0].output);
    let b = std::fs::read(&out).unwrap();
    assert_eq!(&b[..4], b"DSD ");
    // fmt chunk at 28: sampling frequency at +24 of chunk start (28+24)
    assert_eq!(&b[28..32], b"fmt ");
    assert_eq!(u32le(&b, 28 + 28), 5_644_800);
    assert_eq!(u32le(&b, 28 + 24), 2);
    // output is about twice the input size
    let inp = std::fs::metadata(testdata("test-stereo-dsd64-440hz.dsf")).unwrap().len();
    let out_len = b.len() as u64;
    assert!(out_len > inp * 3 / 2 && out_len < inp * 5 / 2, "{inp} -> {out_len}");
}

#[test]
fn cancel_stops_a_job_and_leaves_no_output() {
    let dir = tempfile::tempdir().unwrap();
    let (core, _rx) = Core::new();
    let id = core.submit(JobSpec::Upsample(UpsampleSpec {
        existing: Default::default(),
        input: testdata("test-stereo-dsd64-440hz.dsf"),
        out_dir: dir.path().into(),
        mult: 256,
        container: DsdContainer::Dsf,
    }));
    let id2 = core.submit(JobSpec::Convert(ConvertSpec {
        existing: Default::default(),
        input: testdata("test-stereo-dsd64-1khz.dsf"),
        out_dir: dir.path().into(),
        rate_hz: 88_200,
        format: PcmFormat::Wav,
        bits: 24,
    }));
    // second job is queued: cancel it directly, first while running
    core.cancel(id2);
    assert_eq!(core.job(id2).unwrap().state, JobState::Cancelled);
    std::thread::sleep(Duration::from_millis(300));
    core.cancel(id);
    let j = core.wait(id, T).unwrap();
    assert!(matches!(j.state, JobState::Cancelled | JobState::Done), "{:?}", j.state);
    if j.state == JobState::Cancelled {
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "partial output left behind");
    }
}

#[test]
fn bad_input_fails_with_a_message() {
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("x.dsf");
    std::fs::write(&bad, b"not a dsf").unwrap();
    let (core, _rx) = Core::new();
    let id = core.submit(JobSpec::Convert(ConvertSpec {
        existing: Default::default(),
        input: bad,
        out_dir: dir.path().join("o"),
        rate_hz: 88_200,
        format: PcmFormat::Wav,
        bits: 24,
    }));
    let j = core.wait(id, T).unwrap();
    assert_eq!(j.state, JobState::Failed);
    assert!(matches!(&core.results()[0].outcome, Outcome::Failed(m) if !m.is_empty()));
    let r = core.retry(id);
    assert!(r.is_some());
}

#[test]
fn iso_probe_and_extract() {
    let iso = testdata("full-text.iso");
    let (core, _rx) = Core::new();
    let info = core.probe_iso(&iso).unwrap();
    assert_eq!(info.title, "Album title");
    assert_eq!(info.areas[0].tracks.len(), 3);
    let dir = tempfile::tempdir().unwrap();
    let id = core.submit(JobSpec::DiscIso(IsoSpec {
        existing: Default::default(),
        iso: iso.clone(),
        out_dir: dir.path().into(),
        area: None,
        tracks: vec![],
        lookup: false,
        container: DsdContainer::Dsf,
    }));
    let j = core.wait(id, T).unwrap();
    assert_eq!(j.state, JobState::Done, "{}", j.message);
    let r = &core.results()[0];
    assert_eq!(r.outputs.len(), 3);
    for o in &r.outputs {
        let b = std::fs::read(o).unwrap();
        assert_eq!(&b[..4], b"DSD ", "{o}");
        // DSF header: total file size field at offset 12
        assert_eq!(u64::from_le_bytes(b[12..20].try_into().unwrap()), b.len() as u64);
    }
    // DFF too
    let id = core.submit(JobSpec::DiscIso(IsoSpec {
        existing: Default::default(),
        iso,
        out_dir: dir.path().join("dff"),
        area: None,
        tracks: vec![2],
        container: DsdContainer::Dff,
        lookup: false,
    }));
    assert_eq!(core.wait(id, T).unwrap().state, JobState::Done);
    let o = core.results().last().unwrap().outputs[0].clone();
    assert_eq!(&std::fs::read(o).unwrap()[..4], b"FRM8");
}

#[test]
fn measure_says_later_beta() {
    let (core, _rx) = Core::new();
    assert!(!core.measure_status().tool.installed);
    assert!(core.measure_status().tool.problem.contains("later beta"));
    let id = core.submit(JobSpec::Measure(MeasureSpec {
        converter: "reference".into(),
        profile: MeasureProfile::Quick,
        out_dir: std::env::temp_dir(),
    }));
    let j = core.wait(id, T).unwrap();
    assert_eq!(j.state, JobState::Failed);
    assert!(j.message.contains("later beta"));
}

fn simulator(rate: f64) -> dsd_toolbox_sacd::ps3::sim::Simulator {
    simulator_of(testdata("full-text.iso"), rate)
}

fn simulator_of(iso: PathBuf, rate: f64) -> dsd_toolbox_sacd::ps3::sim::Simulator {
    use dsd_toolbox_sacd::ps3::sim::{SimOptions, Simulator};
    use dsd_toolbox_sacd::source::{open_disc, Ctx, IsoSource};
    use dsd_toolbox_sacd::{CancelToken, DiscSource, Want};
    let opened = IsoSource(iso.clone())
        .open(
            Want::Toc,
            &mut Ctx {
                cancel: &CancelToken::new(),
                events: &mut |_| {},
                workdir: &std::env::temp_dir(),
            },
        )
        .unwrap();
    let disc = open_disc(&opened.image).unwrap();
    let mut o = SimOptions::new(iso);
    o.bind = "127.0.0.1:0".parse().unwrap();
    o.areas = disc
        .toc()
        .areas
        .iter()
        .map(|a| (i64::from(a.audio_start_lsn), i64::from(a.audio_end_lsn)))
        .collect();
    o.rate = rate;
    Simulator::start(o).unwrap()
}

#[test]
fn ps3_probe_and_copy_through_the_simulator() {
    let mut sim = simulator(0.0);
    let (host, port) = (sim.address.ip().to_string(), sim.address.port());
    let (core, _rx) = Core::new();
    assert!(core.ps3_status(&host, port).reachable);
    let info = core.probe_ps3(&host, port).unwrap();
    assert_eq!(info.title, "Album title");
    assert_eq!(info.areas[0].tracks.len(), 3);
    let dir = tempfile::tempdir().unwrap();
    let id = core.submit(JobSpec::DiscPs3(Ps3Spec {
        existing: Default::default(),
        host,
        port,
        out_dir: dir.path().into(),
        container: DsdContainer::Dsf,
        area: None,
        tracks: vec![],
        lookup: false,
    }));
    let j = core.wait(id, T).unwrap();
    assert_eq!(j.state, JobState::Done, "{}", j.message);
    let r = &core.results()[0];
    assert_eq!(r.outputs.len(), 3);
    for o in &r.outputs {
        assert_eq!(&std::fs::read(o).unwrap()[..4], b"DSD ");
    }
    // no temporary copy of the disc is left behind
    let left: Vec<_> = walk(dir.path())
        .into_iter()
        .filter(|p| !r.outputs.contains(&p.display().to_string()))
        .collect();
    assert!(left.is_empty(), "{left:?}");
    sim.stop();
}

/// The test disc with a multichannel area added: a second area TOC after the end of the image, listed in
/// the three copies of the master TOC. It points at the stereo area's audio, marked as DSD with two
/// channels, so both areas can be read.
fn two_area_iso(dir: &Path) -> PathBuf {
    const S: usize = 2048;
    let mut b = std::fs::read(testdata("full-text.iso")).unwrap();
    let u32be = |b: &[u8], o: usize| u32::from_be_bytes(b[o..o + 4].try_into().unwrap()) as usize;
    let master = 510 * S;
    assert_eq!(&b[master..master + 8], b"SACDMTOC");
    let (toc, size) = (u32be(&b, master + 64), u16::from_be_bytes([b[master + 84], b[master + 85]]));
    let mut area = b[toc * S..(toc + size as usize) * S].to_vec();
    assert_eq!(&area[..8], b"TWOCHTOC");
    area[..8].copy_from_slice(b"MULCHTOC");
    let first = (b.len() / S) as u32;
    for m in [510, 520, 530] {
        let o = m * S;
        b[o + 72..o + 76].copy_from_slice(&first.to_be_bytes());
        b[o + 76..o + 80].copy_from_slice(&(first + u32::from(size)).to_be_bytes());
        b[o + 86..o + 88].copy_from_slice(&size.to_be_bytes());
    }
    b.extend_from_slice(&area);
    b.extend_from_slice(&area);
    let p = dir.join("two-areas.iso");
    std::fs::write(&p, b).unwrap();
    p
}

#[test]
fn both_areas_are_copied_from_an_iso_and_from_a_ps3() {
    let src = tempfile::tempdir().unwrap();
    let iso = two_area_iso(src.path());
    let (core, _rx) = Core::new();
    let info = core.probe_iso(&iso).unwrap();
    let areas: Vec<_> = info.areas.iter().map(|a| (a.area, a.tracks.len())).collect();
    assert_eq!(areas, [(AreaChoice::Stereo, 3), (AreaChoice::Multichannel, 3)]);

    let mut sim = simulator_of(iso.clone(), 0.0);
    let (host, port) = (sim.address.ip().to_string(), sim.address.port());
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let from_iso = JobSpec::DiscIso(IsoSpec {
        existing: Default::default(),
        iso,
        out_dir: a.path().into(),
        area: Some(AreaChoice::Both),
        tracks: vec![],
        lookup: false,
        container: DsdContainer::Dsf,
    });
    let from_ps3 = JobSpec::DiscPs3(Ps3Spec {
        existing: Default::default(),
        host,
        port,
        out_dir: b.path().into(),
        container: DsdContainer::Dsf,
        area: Some(AreaChoice::Both),
        tracks: vec![],
        lookup: false,
    });
    let mut trees = Vec::new();
    for (spec, dir) in [(from_iso, a.path()), (from_ps3, b.path())] {
        assert_eq!(core.check_existing(std::slice::from_ref(&spec)).unwrap().total, 6);
        let id = core.submit(spec);
        let j = core.wait(id, T).unwrap();
        assert_eq!(j.state, JobState::Done, "{}", j.message);
        let r = core.results().pop().unwrap();
        assert_eq!(r.outputs.len(), 6);
        // each area has its own album folder, and "Open folder" shows the one that holds both
        let mut albums: Vec<_> = r.outputs.iter().map(|o| Path::new(o).parent().unwrap().to_path_buf()).collect();
        albums.dedup();
        assert_eq!(albums.len(), 2, "{albums:?}");
        assert!(albums.iter().all(|d| d.parent() == Some(Path::new(&r.out_dir))), "{}", r.out_dir);
        let mut files: Vec<_> = walk(dir)
            .into_iter()
            .map(|p| (p.strip_prefix(dir).unwrap().to_path_buf(), std::fs::read(&p).unwrap()))
            .collect();
        files.sort();
        assert_eq!(files.len(), 6);
        trees.push(files);
    }
    assert!(trees[0] == trees[1], "the PS3 copy differs from the ISO copy");
    sim.stop();
}

#[test]
fn both_areas_of_a_stereo_disc_is_the_stereo_area() {
    let (core, _rx) = Core::new();
    let dir = tempfile::tempdir().unwrap();
    let id = core.submit(JobSpec::DiscIso(IsoSpec {
        existing: Default::default(),
        iso: testdata("full-text.iso"),
        out_dir: dir.path().into(),
        area: Some(AreaChoice::Both),
        tracks: vec![],
        lookup: false,
        container: DsdContainer::Dsf,
    }));
    assert_eq!(core.wait(id, T).unwrap().state, JobState::Done);
    assert_eq!(core.results()[0].outputs.len(), 3);
}

#[test]
fn a_ps3_address_that_is_not_a_plain_host_is_refused_everywhere() {
    let (core, _rx) = Core::new();
    let dir = tempfile::tempdir().unwrap();
    for host in ["http://127.0.0.1", "127.0.0.1:2002", "127.0.0.1/disc", "/dev/sr0", ""] {
        let st = core.ps3_status(host, 2002);
        assert!(!st.reachable && st.message.contains("PS3 address"), "{host}: {}", st.message);
        assert!(core.probe_ps3(host, 2002).unwrap_err().contains("PS3 address"), "{host}");
        let spec = JobSpec::DiscPs3(Ps3Spec {
            existing: Default::default(),
            host: host.into(),
            port: 2002,
            out_dir: dir.path().join("out"),
            container: DsdContainer::Dsf,
            area: None,
            tracks: vec![],
            lookup: false,
        });
        assert!(core.check_existing(std::slice::from_ref(&spec)).is_err(), "{host}");
        let id = core.submit(spec);
        let j = core.wait(id, T).unwrap();
        assert_eq!(j.state, JobState::Failed, "{host}");
        assert!(j.message.contains("PS3 address"), "{}", j.message);
    }
    assert!(!dir.path().join("out").exists());
}

#[test]
fn ps3_copy_can_be_cancelled() {
    let mut sim = simulator(20_000.0); // bytes per second: the copy takes a minute
    let (host, port) = (sim.address.ip().to_string(), sim.address.port());
    let (core, _rx) = Core::new();
    let dir = tempfile::tempdir().unwrap();
    let id = core.submit(JobSpec::DiscPs3(Ps3Spec {
        existing: Default::default(),
        host,
        port,
        out_dir: dir.path().into(),
        container: DsdContainer::Dsf,
        area: None,
        tracks: vec![],
        lookup: false,
    }));
    std::thread::sleep(Duration::from_millis(800));
    core.cancel(id);
    let j = core.wait(id, Duration::from_secs(20)).unwrap();
    assert_eq!(j.state, JobState::Cancelled);
    assert!(walk(dir.path()).is_empty(), "{:?}", walk(dir.path()));
    sim.stop();
}

fn walk(d: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for e in std::fs::read_dir(d).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            v.extend(walk(&p));
        } else {
            v.push(p);
        }
    }
    v
}

// ---- formats

fn run_convert(format: PcmFormat, bits: u32, rate: u32, dir: &Path) -> PathBuf {
    let (core, _rx) = Core::new();
    let id = core.submit(JobSpec::Convert(ConvertSpec {
        existing: Default::default(),
        input: testdata("test-stereo-dsd64-440hz.dsf"),
        out_dir: dir.into(),
        rate_hz: rate,
        format,
        bits,
    }));
    let j = core.wait(id, T).unwrap();
    assert_eq!(j.state, JobState::Done, "{}", j.message);
    PathBuf::from(&core.results()[0].output)
}

/// Samples of a WAV (16 or 24 bit PCM), interleaved.
fn wav_samples(path: &Path) -> (u32, u32, Vec<i32>) {
    let b = std::fs::read(path).unwrap();
    let mut o = 12;
    let (mut ch, mut rate, mut bits) = (0u32, 0u32, 0u32);
    loop {
        let sz = u32le(&b, o + 4) as usize;
        match &b[o..o + 4] {
            b"fmt " => {
                ch = u32::from(u16le(&b, o + 10));
                rate = u32le(&b, o + 12);
                bits = u32::from(u16le(&b, o + 22));
            }
            b"data" => {
                let d = &b[o + 8..o + 8 + sz];
                let w = (bits / 8) as usize;
                let v = d
                    .chunks_exact(w)
                    .map(|c| {
                        let mut x = [0u8; 4];
                        x[4 - w..].copy_from_slice(c);
                        i32::from_le_bytes(x) >> (8 * (4 - w))
                    })
                    .collect();
                return (ch, rate, v);
            }
            _ => {}
        }
        o += 8 + sz + (sz & 1);
    }
}

fn flac_samples(path: &Path) -> (u32, u32, u32, Vec<i32>) {
    let mut r = claxon::FlacReader::open(path).unwrap();
    let i = r.streaminfo();
    let v: Vec<i32> = r.samples().map(|s| s.unwrap()).collect();
    (i.channels, i.sample_rate, i.bits_per_sample, v)
}

#[test]
fn flac_24_is_bit_exact_with_wav() {
    let dir = tempfile::tempdir().unwrap();
    let wav = run_convert(PcmFormat::Wav, 24, 88_200, dir.path());
    let flac = run_convert(PcmFormat::Flac, 24, 88_200, dir.path());
    let (wc, wr, w) = wav_samples(&wav);
    let (fc, fr, fb, f) = flac_samples(&flac);
    assert_eq!((wc, wr), (fc, fr));
    assert_eq!(fb, 24);
    assert_eq!(w.len(), f.len());
    assert!(w == f, "FLAC samples differ from WAV samples");
    assert!(std::fs::read_dir(dir.path())
        .unwrap()
        .all(|e| !e.unwrap().file_name().to_string_lossy().contains("tmp")));
    assert!(std::fs::metadata(&flac).unwrap().len() < std::fs::metadata(&wav).unwrap().len());
}

#[test]
fn flac_16_matches_wav_16_and_is_dithered_24() {
    let dir = tempfile::tempdir().unwrap();
    let w24 = run_convert(PcmFormat::Wav, 24, 88_200, dir.path());
    let w16 = run_convert(PcmFormat::Wav, 16, 88_200, dir.path());
    let f16 = run_convert(PcmFormat::Flac, 16, 88_200, dir.path());
    let (_, _, a) = wav_samples(&w16);
    let (_, _, fb, b) = flac_samples(&f16);
    assert_eq!(fb, 16);
    assert!(a == b, "FLAC 16 differs from WAV 16");
    // 16-bit is the 24-bit signal within dither error (+-2 LSB of 16 bits)
    let (_, _, hi) = wav_samples(&w24);
    assert_eq!(hi.len(), a.len());
    let worst = hi
        .iter()
        .zip(&a)
        .map(|(h, l)| (f64::from(*h) / 256.0 - f64::from(*l)).abs())
        .fold(0.0, f64::max);
    assert!(worst <= 2.0, "worst error {worst} LSB");
}

#[test]
fn flac_hi_res_is_bit_exact_with_wav() {
    for rate in [176_400u32, 352_800] {
        let dir = tempfile::tempdir().unwrap();
        let wav = run_convert(PcmFormat::Wav, 24, rate, dir.path());
        let flac = run_convert(PcmFormat::Flac, 24, rate, dir.path());
        let (wc, wr, w) = wav_samples(&wav);
        let (fc, fr, fb, f) = flac_samples(&flac);
        assert_eq!((wc, wr, fb), (fc, fr, 24));
        assert_eq!(fr, rate);
        assert!(w == f, "FLAC at {rate} Hz differs from WAV");
    }
}

#[test]
fn aiff_has_a_valid_header_and_the_same_samples() {
    let dir = tempfile::tempdir().unwrap();
    let wav = run_convert(PcmFormat::Wav, 24, 176_400, dir.path());
    let aiff = run_convert(PcmFormat::Aiff, 24, 176_400, dir.path());
    let (_, _, w) = wav_samples(&wav);
    let b = std::fs::read(&aiff).unwrap();
    assert_eq!(&b[..4], b"FORM");
    assert_eq!(&b[8..12], b"AIFF");
    assert_eq!(u32::from_be_bytes(b[4..8].try_into().unwrap()) as usize, b.len() - 8);
    assert_eq!(&b[12..16], b"COMM");
    assert_eq!(u16::from_be_bytes(b[20..22].try_into().unwrap()), 2);
    assert_eq!(u16::from_be_bytes(b[26..28].try_into().unwrap()), 24);
    // 176400 = 0x2B110: exponent 16383+17, mantissa 176400 << 46
    assert_eq!(u16::from_be_bytes(b[28..30].try_into().unwrap()), 16383 + 17);
    assert_eq!(u64::from_be_bytes(b[30..38].try_into().unwrap()), 176_400u64 << 46);
    assert_eq!(&b[38..42], b"SSND");
    let frames = u32::from_be_bytes(b[22..26].try_into().unwrap()) as usize;
    assert_eq!(frames * 2, w.len());
    let data = &b[54..];
    let got: Vec<i32> = data
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| i32::from_be_bytes([c[0], c[1], c[2], 0]) >> 8)
        .collect();
    assert!(got == w, "AIFF samples differ from WAV samples");
}

#[test]
fn convert_cancel_removes_temp_files_for_flac() {
    let dir = tempfile::tempdir().unwrap();
    let (core, _rx) = Core::new();
    let id = core.submit(JobSpec::Convert(ConvertSpec {
        existing: Default::default(),
        input: testdata("test-stereo-dsd64-440hz.dsf"),
        out_dir: dir.path().into(),
        rate_hz: 352_800,
        format: PcmFormat::Flac,
        bits: 16,
    }));
    core.cancel(id);
    let j = core.wait(id, T).unwrap();
    if j.state == JobState::Cancelled {
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}

fn decode_f64(path: &Path) -> (u32, u32, Vec<f64>) {
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    let mss = MediaSourceStream::new(Box::new(std::fs::File::open(path).unwrap()), Default::default());
    let mut fmt = symphonia::default::get_probe()
        .probe(&Hint::new(), mss, FormatOptions::default(), MetadataOptions::default())
        .unwrap();
    let track = fmt.default_track(TrackType::Audio).unwrap();
    let params = track.codec_params.as_ref().unwrap().audio().unwrap().clone();
    let id = track.id;
    let mut dec = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .unwrap();
    let (mut out, mut ch, mut rate) = (Vec::new(), 0, 0);
    while let Some(p) = fmt.next_packet().unwrap() {
        if p.track_id != id {
            continue;
        }
        let b = dec.decode(&p).unwrap();
        ch = b.spec().channels().count() as u32;
        rate = b.spec().rate();
        let mut v = vec![0f64; b.samples_interleaved()];
        b.copy_to_slice_interleaved(&mut v);
        out.extend(v);
    }
    (ch, rate, out)
}

#[test]
fn alac_16_decodes_bit_identical_to_wav_16() {
    let dir = tempfile::tempdir().unwrap();
    let wav = run_convert(PcmFormat::Wav, 16, 88_200, dir.path());
    let m4a = run_convert(PcmFormat::Alac, 16, 88_200, dir.path());
    let (_, _, w) = wav_samples(&wav);
    let (c, r, d) = decode_f64(&m4a);
    assert_eq!((c, r), (2, 88_200));
    assert_eq!(d.len(), w.len());
    let got: Vec<i32> = d.iter().map(|x| (x * 32768.0).round() as i32).collect();
    assert!(got == w, "ALAC samples differ from WAV samples");
    let b = std::fs::read(&m4a).unwrap();
    assert_eq!(&b[4..8], b"ftyp");
}

#[test]
fn alac_24_is_refused_clearly() {
    let dir = tempfile::tempdir().unwrap();
    let (core, _rx) = Core::new();
    let id = core.submit(JobSpec::Convert(ConvertSpec {
        existing: Default::default(),
        input: testdata("test-stereo-dsd64-440hz.dsf"),
        out_dir: dir.path().into(),
        rate_hz: 88_200,
        format: PcmFormat::Alac,
        bits: 24,
    }));
    let j = core.wait(id, T).unwrap();
    assert_eq!(j.state, JobState::Failed);
    assert!(j.message.contains("16-bit only"));
}

/// A copy of a test DSF with an ID3v2.3 tag (title, artist, album) appended and pointed to.
fn tagged_dsf(dir: &Path) -> PathBuf {
    tagged_dsf_with(dir, false)
}

const FAKE_JPEG: &[u8] = b"\xFF\xD8\xFF\xE0fake-cover-bytes\xFF\xD9";

fn tagged_dsf_with(dir: &Path, cover: bool) -> PathBuf {
    let mut b = std::fs::read(testdata("test-stereo-dsd64-440hz.dsf")).unwrap();
    assert_eq!(u64::from_le_bytes(b[20..28].try_into().unwrap()), 0, "test file has no tag yet");
    let frame = |id: &[u8; 4], t: &str| {
        let mut f = id.to_vec();
        f.extend_from_slice(&(t.len() as u32 + 1).to_be_bytes());
        f.extend_from_slice(&[0, 0, 3]);
        f.extend_from_slice(t.as_bytes());
        f
    };
    let mut body = frame(b"TIT2", "Test Title");
    body.extend(frame(b"TPE1", "Test Artist"));
    body.extend(frame(b"TALB", "Test Album"));
    if cover {
        let mut d = vec![0u8];
        d.extend_from_slice(b"image/jpeg\0\x03front\0");
        d.extend_from_slice(FAKE_JPEG);
        let mut f = b"APIC".to_vec();
        f.extend_from_slice(&(d.len() as u32).to_be_bytes());
        f.extend_from_slice(&[0, 0]);
        f.extend(d);
        body.extend(f);
    }
    let n = body.len();
    let mut tag = b"ID3\x03\x00\x00".to_vec();
    tag.extend_from_slice(&[
        (n >> 21) as u8 & 0x7f,
        (n >> 14) as u8 & 0x7f,
        (n >> 7) as u8 & 0x7f,
        n as u8 & 0x7f,
    ]);
    tag.extend(body);
    let ptr = b.len() as u64;
    b.extend(tag);
    b[20..28].copy_from_slice(&ptr.to_le_bytes());
    let total = b.len() as u64;
    b[12..20].copy_from_slice(&total.to_le_bytes());
    let p = dir.join("tagged.dsf");
    std::fs::write(&p, b).unwrap();
    p
}

#[test]
fn alac_carries_title_artist_album() {
    use dsd_toolbox_core::engine::tags::read_dsf_tags;
    let dir = tempfile::tempdir().unwrap();
    let src = tagged_dsf(dir.path());
    let t = read_dsf_tags(&src);
    assert_eq!(t.title.as_deref(), Some("Test Title"));
    assert_eq!(t.artist.as_deref(), Some("Test Artist"));
    assert_eq!(t.album.as_deref(), Some("Test Album"));
    let (core, _rx) = Core::new();
    let out = dir.path().join("o");
    let id = core.submit(JobSpec::Convert(ConvertSpec {
        existing: Default::default(),
        input: src,
        out_dir: out,
        rate_hz: 88_200,
        format: PcmFormat::Alac,
        bits: 16,
    }));
    assert_eq!(core.wait(id, T).unwrap().state, JobState::Done);
    let b = std::fs::read(&core.results()[0].output).unwrap();
    let has = |needle: &[u8]| b.windows(needle.len()).any(|w| w == needle);
    assert!(has(b"\xA9nam") && has(b"Test Title") && has(b"\xA9ART") && has(b"Test Artist") && has(b"\xA9alb") && has(b"Test Album"));
    // and the file still decodes
    let (c, _, d) = decode_f64(Path::new(&core.results()[0].output));
    assert_eq!(c, 2);
    assert!(!d.is_empty());
}

#[test]
fn analyse_a_dsd_file() {
    let dir = tempfile::tempdir().unwrap();
    let (core, rx) = Core::new();
    let id = core.submit(JobSpec::Analyse(AnalyseSpec {
        input: testdata("test-stereo-dsd64-1khz.dsf"),
        out_dir: dir.path().into(),
        spectrum: true,
    }));
    let j = core.wait(id, T).unwrap();
    assert_eq!(j.state, JobState::Done, "{}", j.message);
    let r = &core.results()[0];
    assert_eq!(r.kind, JobKind::Analyse);
    let v = r.data.as_ref().expect("result carries the analysis");
    for k in ["file", "sha256", "levels", "level_overall", "bands", "spectrum", "name"] {
        assert!(v.get(k).is_some(), "missing key {k}: {v}");
    }
    assert_eq!(v["file"]["channels"], 2);
    assert_eq!(v["file"]["format"], "DSF");
    assert_eq!(v["file"]["rate"], 2_822_400);
    // a 1 kHz tone at about -6 dBFS peak, as the file was made
    let peak = v["level_overall"]["peak_dbfs"].as_f64().unwrap();
    assert!((peak + 6.0).abs() < 0.2, "peak {peak}");
    assert!(v["levels"].as_array().unwrap().len() == 2);
    // the JSON file is written and equals the object
    let text = std::fs::read_to_string(&r.output).unwrap();
    assert_eq!(serde_json::from_str::<serde_json::Value>(&text).unwrap(), *v);
    assert!(r.output.ends_with("test-stereo-dsd64-1khz.dsf.analysis.json"));
    let evs: Vec<Event> = rx.try_iter().collect();
    assert!(evs.iter().any(|e| matches!(e, Event::Result(r) if r.data.is_some())));
    // without the spectrum the key is absent
    let id = core.submit(JobSpec::Analyse(AnalyseSpec {
        input: testdata("test-stereo-dsd64-1khz.dsf"),
        out_dir: dir.path().into(),
        spectrum: false,
    }));
    assert_eq!(core.wait(id, T).unwrap().state, JobState::Done);
    assert!(core.results()[1].data.as_ref().unwrap().get("spectrum").is_none());
}

#[test]
fn analyse_refuses_a_non_dsd_file_with_a_message() {
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("x.dsf");
    std::fs::write(&bad, b"not a dsf file at all").unwrap();
    let (core, _rx) = Core::new();
    let id = core.submit(JobSpec::Analyse(AnalyseSpec {
        input: bad,
        out_dir: dir.path().into(),
        spectrum: false,
    }));
    let j = core.wait(id, T).unwrap();
    assert_eq!(j.state, JobState::Failed);
    assert!(!j.message.is_empty());
}

#[test]
fn upsample_reads_aiff_and_alac_inputs() {
    let dir = tempfile::tempdir().unwrap();
    for fmt in [PcmFormat::Aiff, PcmFormat::Alac] {
        let src = run_convert(fmt, 16, 88_200, dir.path());
        let out = dir.path().join("up");
        let (core, _rx) = Core::new();
        let id = core.submit(JobSpec::Upsample(UpsampleSpec {
            // both inputs have the same stem, so the second output is the first one's name: replace it
            existing: dsd_toolbox_core::Existing::Replace,
            input: src.clone(),
            out_dir: out.clone(),
            mult: 128,
            container: DsdContainer::Dsf,
        }));
        let j = core.wait(id, T).unwrap();
        assert_eq!(j.state, JobState::Done, "{fmt:?}: {}", j.message);
        let o = core.results().last().unwrap().output.clone();
        assert!(
            o.contains(&format!("{}-DSD128.dsf", src.file_stem().unwrap().to_string_lossy())),
            "{o:?}"
        );
        assert_eq!(&std::fs::read(&o).unwrap()[..4], b"DSD ");
        assert!(std::fs::read_dir(&out)
            .unwrap()
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().contains("tmp")));
    }
}

#[test]
fn flac_carries_tags_and_cover() {
    let dir = tempfile::tempdir().unwrap();
    let src = tagged_dsf_with(dir.path(), true);
    let (core, _rx) = Core::new();
    let id = core.submit(JobSpec::Convert(ConvertSpec {
        existing: Default::default(),
        input: src,
        out_dir: dir.path().join("o"),
        rate_hz: 88_200,
        format: PcmFormat::Flac,
        bits: 24,
    }));
    assert_eq!(core.wait(id, T).unwrap().state, JobState::Done);
    let out = core.results().last().unwrap().output.clone();
    let mut r = claxon::FlacReader::open(&out).unwrap();
    assert_eq!(r.get_tag("TITLE").collect::<Vec<_>>(), ["Test Title"]);
    assert_eq!(r.get_tag("ARTIST").collect::<Vec<_>>(), ["Test Artist"]);
    assert_eq!(r.get_tag("ALBUM").collect::<Vec<_>>(), ["Test Album"]);
    // the front-cover picture block is in the file with the image bytes
    let pics: Vec<flac_codec::metadata::Picture> = flac_codec::metadata::blocks_of(&out).map(|p| p.unwrap()).collect();
    assert_eq!(pics.len(), 1);
    assert_eq!(pics[0].picture_type, flac_codec::metadata::PictureType::FrontCover);
    assert_eq!(pics[0].media_type, "image/jpeg");
    assert_eq!(pics[0].data, FAKE_JPEG);
    // audio is still intact
    assert!(r.samples().count() > 1000);
}

#[test]
fn an_existing_output_is_skipped_replaced_or_kept_as_the_user_chose() {
    use dsd_toolbox_core::{Existing, Summary};
    let dir = tempfile::tempdir().unwrap();
    let (core, _rx) = Core::new();
    let spec = |existing| ConvertSpec {
        existing,
        input: testdata("test-stereo-dsd64-1khz.dsf"),
        out_dir: dir.path().into(),
        rate_hz: 88_200,
        format: PcmFormat::Wav,
        bits: 24,
    };
    let run = |existing| {
        let id = core.submit(JobSpec::Convert(spec(existing)));
        assert_eq!(core.wait(id, T).unwrap().state, JobState::Done);
        let r = core.results().into_iter().find(|r| r.id == id).unwrap();
        let s: Summary = serde_json::from_value(r.data.clone().unwrap()).unwrap();
        (r, s)
    };
    let (r, s) = run(Existing::Skip);
    assert_eq!((s.written, s.skipped, s.replaced), (1, 0, 0));
    let out = PathBuf::from(&r.output);
    std::fs::write(&out, b"mine").unwrap();
    // the check the GUI makes before it asks
    let chk = core.check_existing(&[JobSpec::Convert(spec(Existing::Skip))]).unwrap();
    assert_eq!((chk.total, chk.existing), (1, 1));
    // skip leaves the file alone and says so
    let (r, s) = run(Existing::Skip);
    assert_eq!((s.written, s.skipped, s.replaced), (0, 1, 0));
    assert!(r.outputs.is_empty());
    assert_eq!(std::fs::read(&out).unwrap(), b"mine");
    // keep both writes "name (2)" next to it
    let (r, s) = run(Existing::KeepBoth);
    assert_eq!((s.written, s.skipped, s.replaced), (1, 0, 0));
    assert!(r.output.ends_with(" (2).wav"), "{}", r.output);
    assert_eq!(std::fs::read(&out).unwrap(), b"mine");
    // replace overwrites it
    let (_, s) = run(Existing::Replace);
    assert_eq!((s.written, s.skipped, s.replaced), (0, 0, 1));
    assert_eq!(&std::fs::read(&out).unwrap()[..4], b"RIFF");
}
