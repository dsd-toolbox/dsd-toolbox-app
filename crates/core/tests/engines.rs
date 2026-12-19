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
        input: testdata("test-stereo-dsd64-440hz.dsf"),
        out_dir: dir.path().into(),
        mult: 256,
        container: DsdContainer::Dsf,
    }));
    let id2 = core.submit(JobSpec::Convert(ConvertSpec {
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
        iso: iso.clone(),
        out_dir: dir.path().into(),
        area: None,
        tracks: vec![],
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
        iso,
        out_dir: dir.path().join("dff"),
        area: None,
        tracks: vec![2],
        container: DsdContainer::Dff,
    }));
    assert_eq!(core.wait(id, T).unwrap().state, JobState::Done);
    let o = core.results().last().unwrap().outputs[0].clone();
    assert_eq!(&std::fs::read(o).unwrap()[..4], b"FRM8");
}

#[test]
fn measure_and_ps3_say_later_beta() {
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
    let id = core.submit(JobSpec::DiscPs3(Ps3Spec {
        host: "127.0.0.1".into(),
        port: 1,
        out_dir: std::env::temp_dir(),
        format: Ps3Format::Dsf,
        area: None,
        tracks: vec![],
    }));
    assert!(core.wait(id, T).unwrap().message.contains("later beta"));
}

// ---- formats

fn run_convert(format: PcmFormat, bits: u32, rate: u32, dir: &Path) -> PathBuf {
    let (core, _rx) = Core::new();
    let id = core.submit(JobSpec::Convert(ConvertSpec {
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
fn flac_above_96k_is_refused_with_a_clear_message() {
    let dir = tempfile::tempdir().unwrap();
    let (core, _rx) = Core::new();
    let id = core.submit(JobSpec::Convert(ConvertSpec {
        input: testdata("test-stereo-dsd64-440hz.dsf"),
        out_dir: dir.path().into(),
        rate_hz: 352_800,
        format: PcmFormat::Flac,
        bits: 24,
    }));
    let j = core.wait(id, T).unwrap();
    assert_eq!(j.state, JobState::Failed);
    assert!(j.message.contains("88.2 kHz"), "{}", j.message);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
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
