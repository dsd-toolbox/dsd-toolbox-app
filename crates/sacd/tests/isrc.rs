//! ISRC submission on the synthetic disc `testdata/full-text.iso`, against a recorded exchange:
//! the release comes from canned responses, and the "service" records the POST it receives.
//! Nothing here reaches the network.

use dsd_toolbox_sacd::isrc;
use dsd_toolbox_sacd::musicbrainz::{self as mb, Client, Credentials, Fetch, GetOptions, MbError, Replay};
use dsd_toolbox_sacd::source::{open_disc, Ctx, DiscSource};
use dsd_toolbox_sacd::{CancelToken, IsoSource, Want};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const RELEASE: &str = "0a1b2c3d-0000-4000-8000-000000000001";
const ARTIST: &str = "0a1b2c3d-0000-4000-8000-000000000003";

fn iso() -> PathBuf {
    let root = std::env::var_os("DSDTB_TESTDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata"));
    root.join("full-text.iso")
}

fn disc() -> (mb::DiscView, mb::AreaView) {
    let o = IsoSource(iso())
        .open(
            Want::Toc,
            &mut Ctx {
                cancel: &CancelToken::new(),
                events: &mut |_| {},
                workdir: &std::env::temp_dir(),
            },
        )
        .unwrap();
    let d = open_disc(&o.image).unwrap();
    (mb::disc_view(d.toc()), mb::area_view(&d.toc().areas[0]))
}

fn rec_id(i: usize) -> String {
    format!("0a1b2c3d-0000-4000-8000-0000000002{i:02}")
}

/// The service: GET answers from a [`Replay`]; a POST is checked for its credentials and kept.
struct Service {
    get: Replay,
    posts: Mutex<Vec<(String, String)>>,
}

impl Fetch for Service {
    fn get(&self, url: &str, o: &GetOptions<'_>) -> Result<Vec<u8>, MbError> {
        self.get.get(url, o)
    }
    fn post(&self, url: &str, body: &[u8], auth: &Credentials, _: &GetOptions<'_>) -> Result<Vec<u8>, MbError> {
        if auth.user != "tester" || auth.password != "secret" {
            return Err(MbError::Msg("MusicBrainz refused the user name or password".into()));
        }
        self.posts
            .lock()
            .unwrap()
            .push((url.to_string(), String::from_utf8(body.to_vec()).unwrap()));
        Ok(b"<?xml version=\"1.0\"?><message><text>OK</text></message>".to_vec())
    }
}

/// A release whose recordings have no ISRC, except the first, which has the disc's.
fn service(a: &mb::AreaView) -> Service {
    let tracks: Vec<_> = a
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let isrcs: Vec<&String> = if i == 0 { t.isrc.iter().collect() } else { vec![] };
            json!({
                "id": format!("0a1b2c3d-0000-4000-8000-0000000001{i:02}"),
                "position": i + 1, "number": (i + 1).to_string(), "title": format!("T{}", i + 1),
                "length": (t.seconds * 1000.0).round(),
                "artist-credit": [{"name": "A", "joinphrase": "", "artist": {"id": ARTIST, "name": "A"}}],
                "recording": {"id": rec_id(i), "title": "rec", "length": (t.seconds * 1000.0).round(), "isrcs": isrcs}
            })
        })
        .collect();
    let release = json!({
        "id": RELEASE, "title": "MB Album", "status": "Official",
        "media": [{"format": "Hybrid SACD (SACD layer, 2 channels)", "position": 1, "tracks": tracks}]
    });
    let mut get = Replay::default();
    get.responses.insert(
        format!(
            "{}/release/{RELEASE}?{}",
            mb::API,
            mb::urlencode(&[("inc", "artist-credits+labels+recordings+release-groups+isrcs"), ("fmt", "json")])
        ),
        release.to_string().into_bytes(),
    );
    Service {
        get,
        posts: Mutex::new(Vec::new()),
    }
}

#[test]
fn plan_and_submit() {
    let (d, a) = disc();
    let with_isrc: Vec<usize> = a
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| t.isrc.as_deref().and_then(isrc::normalise).is_some())
        .map(|(i, _)| i + 1)
        .collect();
    assert!(!with_isrc.is_empty(), "the test disc carries ISRCs");
    let svc = service(&a);
    let client = Client::new(&svc);
    let m = client.find_release(&d, &a, Some(RELEASE), false, 3.0).unwrap().unwrap();
    let plan = isrc::plan(&m, &a).unwrap();
    // Track 1's recording has its ISRC already; every other track with an ISRC is to be sent.
    let expect: Vec<usize> = with_isrc.iter().copied().filter(|n| *n != 1).collect();
    assert_eq!(plan.submissions.iter().map(|s| s.track).collect::<Vec<_>>(), expect);
    assert_eq!(plan.already, usize::from(with_isrc.contains(&1)));
    assert_eq!(plan.skipped.len(), a.tracks.len() - with_isrc.len());

    // Nothing is sent without credentials being accepted.
    let bad = Credentials {
        user: "tester".into(),
        password: "wrong".into(),
    };
    assert!(isrc::submit(&client, &plan, &bad).is_err());
    assert!(svc.posts.lock().unwrap().is_empty());

    let good = Credentials {
        user: "tester".into(),
        password: "secret".into(),
    };
    assert_eq!(isrc::submit(&client, &plan, &good).unwrap(), 1);
    let posts = svc.posts.lock().unwrap();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].0, format!("{}/recording?client={}", mb::API, isrc::client_id()));
    let body = &posts[0].1;
    assert!(body.starts_with("<?xml"));
    for s in &plan.submissions {
        assert!(body.contains(&format!(
            "<recording id=\"{}\"><isrc-list count=\"1\"><isrc id=\"{}\"/>",
            s.recording, s.isrc
        )));
    }
    assert_eq!(body.matches("<recording id=").count(), plan.submissions.len());
}

#[test]
fn nothing_to_send_when_all_known() {
    let (d, a) = disc();
    let mut svc = service(&a);
    // Every recording already has its ISRC: rebuild the release with them.
    let url = svc.get.responses.keys().next().unwrap().clone();
    let mut v: serde_json::Value = serde_json::from_slice(&svc.get.responses[&url]).unwrap();
    for (i, t) in v["media"][0]["tracks"].as_array_mut().unwrap().iter_mut().enumerate() {
        t["recording"]["isrcs"] = json!(a.tracks[i].isrc.iter().collect::<Vec<_>>());
    }
    svc.get.responses.insert(url, v.to_string().into_bytes());
    let client = Client::new(&svc);
    let m = client.find_release(&d, &a, Some(RELEASE), false, 3.0).unwrap().unwrap();
    let plan = isrc::plan(&m, &a).unwrap();
    assert!(plan.submissions.is_empty());
    assert!(isrc::bodies(&plan.submissions).is_empty());
}

#[test]
fn replay_and_recorder_refuse_to_submit() {
    let r = Replay::default();
    let auth = Credentials {
        user: "u".into(),
        password: "p".into(),
    };
    let o = GetOptions {
        accept: "application/xml",
        limit: 100,
        deadline: std::time::Duration::from_secs(1),
        redirect_hosts: None,
    };
    assert!(r.post("https://musicbrainz.org/ws/2/recording", b"x", &auth, &o).is_err());
    assert!(format!("{auth:?}").contains("<hidden>"));
}
