//! MusicBrainz and Cover Art Archive: find the release (and the medium) of a disc by barcode or
//! catalogue number, check it against the disc's track count, lengths and ISRCs, and fetch the
//! front cover. A port of pysacd's `musicbrainz.py`, including its validation of third-party JSON
//! (every field of the right type, anything else dropped) and its choice of the best medium.
//!
//! Network access goes through the [`Fetch`] trait: [`Live`] is the real client (rustls, a User-Agent
//! naming this project, at most one MusicBrainz request a second, redirects only to the Cover Art
//! Archive's hosts, responses capped in size and time); tests give [`Replay`] recorded responses.

use crate::tags::Tags;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const API: &str = "https://musicbrainz.org/ws/2";
pub const CAA: &str = "https://coverartarchive.org";
const RELEASE_INC: &str = "artist-credits+labels+recordings+release-groups+isrcs";

const MAX_JSON: usize = 8 << 20;
const MAX_COVER: usize = 25 << 20;
const SOCKET_TIMEOUT: Duration = Duration::from_secs(30);
const JSON_DEADLINE: Duration = Duration::from_secs(60);
const COVER_DEADLINE: Duration = Duration::from_secs(60); // a cover is optional: never hold a copy for minutes
const MAX_REDIRECTS: usize = 5;
/// The only hosts a cover download may be redirected to (subdomains included).
pub const COVER_HOSTS: [&str; 2] = ["coverartarchive.org", "archive.org"];
/// The pause between two MusicBrainz requests (the service allows about one a second).
const MIN_INTERVAL: Duration = Duration::from_millis(1100);

/// A downloaded cover: JPEG or PNG bytes.
#[derive(Clone, Debug)]
pub struct Picture {
    pub data: Vec<u8>,
    pub mime: &'static str,
}

/// An error of the lookup. None of them stops a copy: the disc's own text is used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MbError {
    Msg(String),
    /// A redirect to a host outside the request's allowed hosts.
    RedirectHost(String),
}

impl std::fmt::Display for MbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MbError::Msg(s) | MbError::RedirectHost(s) => f.write_str(s),
        }
    }
}

impl std::error::Error for MbError {}

fn err<T>(s: impl Into<String>) -> Result<T, MbError> {
    Err(MbError::Msg(s.into()))
}

/// What a request needs beyond its URL.
#[derive(Clone, Copy, Debug)]
pub struct GetOptions<'a> {
    pub accept: &'a str,
    pub limit: usize,
    pub deadline: Duration,
    /// Redirects must stay on these hosts (or their subdomains); `None`: any https host.
    pub redirect_hosts: Option<&'a [&'a str]>,
}

/// HTTP GET of a URL: the body. Implemented by [`Live`] and, for tests, [`Replay`].
pub trait Fetch: Send + Sync {
    fn get(&self, url: &str, o: &GetOptions<'_>) -> Result<Vec<u8>, MbError>;

    /// HTTP POST of an XML body with the account's digest authentication (a submission to the
    /// service). Only [`Live`] and test doubles do this; recorders and replays refuse, so that a
    /// password never reaches a recording.
    fn post(&self, _url: &str, _body: &[u8], _auth: &Credentials, _o: &GetOptions<'_>) -> Result<Vec<u8>, MbError> {
        err("this client cannot submit")
    }
}

/// A MusicBrainz account, held in memory only. `Debug` hides the password.
#[derive(Clone)]
pub struct Credentials {
    pub user: String,
    pub password: String,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Credentials {{ user: {:?}, password: <hidden> }}", self.user)
    }
}

// DEDUP: the HTTP client here is the only one in the workspace; any future network code (updates,
// other metadata services) should share `Fetch`/`Live`, not add another HTTP stack.
/// The User-Agent: the project, never a person.
pub fn user_agent() -> String {
    format!("dsd-toolbox-sacd/{} ( https://github.com/dsd-toolbox )", env!("CARGO_PKG_VERSION"))
}

static LAST_REQUEST: Mutex<Option<Instant>> = Mutex::new(None);

fn is_musicbrainz(url: &str) -> bool {
    host_of(url).is_some_and(|h| h == "musicbrainz.org" || h.ends_with(".musicbrainz.org"))
}

/// MusicBrainz allows about one request a second per client.
fn throttle(url: &str) {
    let mut last = LAST_REQUEST.lock().unwrap_or_else(|e| e.into_inner());
    if is_musicbrainz(url) {
        if let Some(t) = *last {
            let wait = (t + MIN_INTERVAL).saturating_duration_since(Instant::now());
            if !wait.is_zero() {
                std::thread::sleep(wait);
            }
        }
    }
    *last = Some(Instant::now());
}

/// The host of an https URL as the request would connect to it, lower-cased; `None` for any URL
/// that is not a plain `https://host[:443]/...` with a plain host name.
pub fn host_of(url: &str) -> Option<String> {
    if url.chars().any(|c| c <= ' ' || c == '\u{7f}') {
        return None;
    }
    let uri: http::Uri = url.parse().ok()?;
    if !uri.scheme().is_some_and(|s| s.as_str().eq_ignore_ascii_case("https")) {
        return None;
    }
    let authority = uri.authority()?;
    if authority.as_str().contains('@') || authority.port_u16().is_some_and(|p| p != 443) {
        return None;
    }
    let host = authority.host().to_ascii_lowercase();
    let name_ok = !host.is_empty()
        && host.split('.').enumerate().all(|(i, l)| {
            (!l.is_empty() || (i > 0 && host.ends_with('.')))
                && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        });
    name_ok.then(|| host.trim_end_matches('.').to_string())
}

/// Whether `url` is an https URL on one of `hosts` or a subdomain of one.
pub fn host_allowed(url: &str, hosts: &[&str]) -> bool {
    host_of(url).is_some_and(|h| hosts.iter().any(|x| h == *x || h.ends_with(&format!(".{x}"))))
}

/// The real client.
pub struct Live {
    agent: ureq::Agent,
}

impl Default for Live {
    fn default() -> Self {
        Self::new()
    }
}

impl Live {
    pub fn new() -> Live {
        let config = ureq::Agent::config_builder()
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .https_only(true)
            .timeout_connect(Some(SOCKET_TIMEOUT))
            .user_agent(user_agent())
            .build();
        Live { agent: config.into() }
    }

    fn once(&self, url: &str, o: &GetOptions<'_>) -> Result<Result<Vec<u8>, u16>, MbError> {
        let end = Instant::now() + o.deadline;
        let mut url = url.to_string();
        for _ in 0..=MAX_REDIRECTS {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return err(format!("{url}: no response in time"));
            }
            let mut resp = self
                .agent
                .get(&url)
                .config()
                .timeout_global(Some(left))
                .build()
                .header("Accept", o.accept)
                .call()
                .map_err(|e| MbError::Msg(format!("{url}: {}", short(&e.to_string()))))?;
            let status = resp.status().as_u16();
            if (300..400).contains(&status) {
                let Some(next) = resp.headers().get("location").and_then(|v| v.to_str().ok()).map(str::to_string) else {
                    return err(format!("{url}: HTTP {status} without a location"));
                };
                let next = absolute(&url, &next);
                if !next.starts_with("https://") {
                    return err(format!("{url}: HTTP {status}: redirect to a non-https or malformed URL refused"));
                }
                if let Some(hosts) = o.redirect_hosts {
                    if !host_allowed(&next, hosts) {
                        return Err(MbError::RedirectHost(format!(
                            "redirect to {} refused: only {} hosts are followed here",
                            crate::text::for_terminal(host_of(&next).as_deref().unwrap_or("an unreadable address")),
                            hosts.join(" and ")
                        )));
                    }
                }
                url = next;
                continue;
            }
            if !(200..300).contains(&status) {
                return Ok(Err(status));
            }
            return resp
                .body_mut()
                .with_config()
                .limit(o.limit as u64)
                .read_to_vec()
                .map(Ok)
                .map_err(|e| MbError::Msg(format!("{url}: {}", short(&e.to_string()))));
        }
        err(format!("{url}: too many redirects"))
    }
}

impl Live {
    /// One POST; the status, the `WWW-Authenticate` header and the (capped) body.
    fn post_once(&self, url: &str, body: &[u8], authorization: Option<&str>, o: &GetOptions<'_>) -> Result<PostAnswer, MbError> {
        let mut req = self
            .agent
            .post(url)
            .config()
            .timeout_global(Some(o.deadline))
            .build()
            .header("Accept", o.accept)
            .header("Content-Type", "application/xml; charset=UTF-8");
        if let Some(a) = authorization {
            req = req.header("Authorization", a);
        }
        let mut resp = req
            .send(body)
            .map_err(|e| MbError::Msg(format!("{url}: {}", short(&e.to_string()))))?;
        let status = resp.status().as_u16();
        let challenge = resp
            .headers()
            .get("www-authenticate")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let text = resp
            .body_mut()
            .with_config()
            .limit(o.limit as u64)
            .read_to_vec()
            .unwrap_or_default();
        Ok((status, challenge, text))
    }
}

fn short(s: &str) -> String {
    s.chars().take(200).collect()
}

/// `next` (a Location header) against the URL it answered.
fn absolute(base: &str, next: &str) -> String {
    if next.starts_with("http://") || next.starts_with("https://") {
        next.to_string()
    } else if let Some(p) = next.strip_prefix("//") {
        format!("https://{p}")
    } else if next.starts_with('/') {
        let rest = &base["https://".len().min(base.len())..];
        let host_end = rest.find('/').unwrap_or(rest.len());
        format!("https://{}{next}", &rest[..host_end])
    } else {
        next.to_string()
    }
}

impl Live {
    fn get_with_retries(&self, url: &str, o: &GetOptions<'_>) -> Result<Vec<u8>, MbError> {
        const RETRIES: u32 = 7; // a busy service (503) is waited out: 2+4+8+16+32+64 s
        for attempt in 0..RETRIES {
            throttle(url);
            match self.once(url, o) {
                Ok(Ok(body)) => return Ok(body),
                Ok(Err(404)) => return err(format!("not found: {url}")),
                Ok(Err(code)) if (code == 429 || code == 503) && attempt + 1 < RETRIES => {
                    std::thread::sleep(Duration::from_secs(1 << (attempt + 1)));
                }
                Ok(Err(code)) => return err(format!("HTTP {code} for {url}")),
                Err(e @ MbError::RedirectHost(_)) => return Err(e),
                Err(e) => {
                    if attempt + 1 < RETRIES {
                        std::thread::sleep(Duration::from_secs(2));
                        continue;
                    }
                    return Err(e);
                }
            }
        }
        err(format!("giving up on {url}"))
    }
}

impl Fetch for Live {
    fn get(&self, url: &str, o: &GetOptions<'_>) -> Result<Vec<u8>, MbError> {
        Live::get_with_retries(self, url, o)
    }

    fn post(&self, url: &str, body: &[u8], auth: &Credentials, o: &GetOptions<'_>) -> Result<Vec<u8>, MbError> {
        // Credentials go to MusicBrainz over https and nowhere else.
        if !is_musicbrainz(url) || host_of(url).is_none() {
            return err("refusing to send credentials to a host that is not musicbrainz.org");
        }
        post_exchange(url, auth, |authorization| {
            throttle(url);
            self.post_once(url, body, authorization, o)
        })
    }
}

/// The answer to one POST: the status, the `WWW-Authenticate` header and the body.
type PostAnswer = (u16, Option<String>, Vec<u8>);

/// The requests of one submission: the first without credentials, then, after a 401 with a digest
/// challenge, the same again with the `Authorization` header; 429 and 503 are waited out. `send`
/// makes one POST with the header it is given.
fn post_exchange(
    url: &str,
    auth: &Credentials,
    mut send: impl FnMut(Option<&str>) -> Result<PostAnswer, MbError>,
) -> Result<Vec<u8>, MbError> {
    let uri = url
        .strip_prefix("https://")
        .and_then(|r| r.find('/').map(|i| &r[i..]))
        .unwrap_or("/");
    const RETRIES: u32 = 4;
    for attempt in 0..RETRIES {
        let (status, challenge, text) = send(None)?;
        let (status, text) = if status == 401 {
            let Some(ch) = challenge else {
                return err("MusicBrainz asked for a login without a digest challenge");
            };
            let header = crate::digest::authorization(&ch, auth, "POST", uri)?;
            let (s, _, t) = send(Some(&header))?;
            (s, t)
        } else {
            (status, text)
        };
        match status {
            200..=299 => return Ok(text),
            401 => return err("MusicBrainz refused the user name or password"),
            429 | 503 if attempt + 1 < RETRIES => {
                std::thread::sleep(Duration::from_secs(1 << (attempt + 1)));
            }
            code => {
                let why = String::from_utf8_lossy(&text);
                return err(format!("HTTP {code} from MusicBrainz: {}", short(why.trim())));
            }
        }
    }
    err("giving up on the submission")
}

/// Recorded responses by URL, for tests; and the record of what a client asked for. A URL that was
/// not recorded is "not found", as the service says of an unknown release.
#[derive(Default)]
pub struct Replay {
    pub responses: HashMap<String, Vec<u8>>,
    pub asked: Mutex<Vec<String>>,
}

impl Fetch for Replay {
    fn get(&self, url: &str, _: &GetOptions<'_>) -> Result<Vec<u8>, MbError> {
        self.asked.lock().unwrap().push(url.to_string());
        self.responses
            .get(url)
            .cloned()
            .ok_or_else(|| MbError::Msg(format!("not found: {url}")))
    }
}

/// Wraps a client and records every body it returns, to make [`Replay`] fixtures from the live
/// service (the file name is the URL, percent-encoded as a name).
pub struct Recorder<F: Fetch> {
    pub inner: F,
    pub dir: std::path::PathBuf,
}

/// A URL as a file name: letters, digits and `._-` stay, everything else is `%XX`.
pub fn url_file_name(url: &str) -> String {
    let mut s = String::new();
    for b in url.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-') {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

impl<F: Fetch> Fetch for Recorder<F> {
    fn get(&self, url: &str, o: &GetOptions<'_>) -> Result<Vec<u8>, MbError> {
        let body = self.inner.get(url, o)?;
        let _ = std::fs::create_dir_all(&self.dir);
        let _ = std::fs::write(self.dir.join(url_file_name(url)), &body);
        Ok(body)
    }
}

impl Replay {
    /// The recordings of a directory made by [`Recorder`].
    pub fn from_dir(dir: &std::path::Path) -> std::io::Result<Replay> {
        let mut r = Replay::default();
        for e in std::fs::read_dir(dir)? {
            let e = e?;
            let name = e.file_name().to_string_lossy().into_owned();
            let mut url = Vec::new();
            let b = name.as_bytes();
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'%' && i + 3 <= b.len() {
                    let h = std::str::from_utf8(&b[i + 1..i + 3])
                        .ok()
                        .and_then(|h| u8::from_str_radix(h, 16).ok());
                    if let Some(h) = h {
                        url.push(h);
                        i += 3;
                        continue;
                    }
                }
                url.push(b[i]);
                i += 1;
            }
            r.responses
                .insert(String::from_utf8_lossy(&url).into_owned(), std::fs::read(e.path())?);
        }
        Ok(r)
    }
}

// ---------------------------------------------------------------- requests

/// Python's `urllib.parse.urlencode`: `quote_plus` of keys and values.
pub fn urlencode(pairs: &[(&str, &str)]) -> String {
    fn q(s: &str) -> String {
        let mut o = String::new();
        for b in s.bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => o.push(b as char),
                b' ' => o.push('+'),
                _ => o.push_str(&format!("%{b:02X}")),
            }
        }
        o
    }
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", q(k), q(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn lucene_quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A MusicBrainz client over a [`Fetch`].
pub struct Client<'a> {
    pub fetch: &'a dyn Fetch,
    pub api: String,
}

impl<'a> Client<'a> {
    pub fn new(fetch: &'a dyn Fetch) -> Client<'a> {
        Client {
            fetch,
            api: API.to_string(),
        }
    }

    fn json(&self, path: &str, params: &[(&str, &str)]) -> Result<Value, MbError> {
        let mut p: Vec<(&str, &str)> = params.to_vec();
        p.push(("fmt", "json"));
        let url = format!("{}/{path}?{}", self.api, urlencode(&p));
        let body = self.fetch.get(
            &url,
            &GetOptions {
                accept: "application/json",
                limit: MAX_JSON,
                deadline: JSON_DEADLINE,
                redirect_hosts: None,
            },
        )?;
        match serde_json::from_slice::<Value>(&body) {
            Ok(v @ Value::Object(_)) => Ok(v),
            Ok(_) => err(format!("{path}: response is not a JSON object")),
            Err(_) => err(format!("{path}: response is not JSON")),
        }
    }

    /// (release id, method) candidates, best methods first.
    pub fn candidate_ids(&self, disc: &DiscView, text_search: bool) -> Result<Vec<(String, &'static str)>, MbError> {
        let mut out: Vec<(String, &'static str)> = Vec::new();
        fn add(releases: Option<&Value>, method: &'static str, out: &mut Vec<(String, &'static str)>) {
            for r in dicts(releases) {
                if let Some(id) = mbid(r.get("id")) {
                    if !out.iter().any(|(x, _)| *x == id) {
                        out.push((id, method));
                    }
                }
            }
        }
        if let Some(barcode) = &disc.barcode {
            let v = self.json("release", &[("query", &format!("barcode:{barcode}")), ("limit", "25")])?;
            add(v.get("releases"), "barcode", &mut out);
        }
        let mut catnos: Vec<&str> = Vec::new();
        for c in [disc.disc_catno.as_str(), disc.album_catno.as_str()] {
            if !c.is_empty() && !catnos.contains(&c) {
                catnos.push(c);
            }
        }
        for catno in catnos {
            let zeros = {
                let s = catno.replace(' ', "");
                !s.is_empty() && s.bytes().all(|b| b == b'0')
            };
            if !zeros && Some(catno) != disc.barcode.as_deref() {
                let v = self.json("release", &[("query", &format!("catno:{}", lucene_quote(catno))), ("limit", "25")])?;
                add(v.get("releases"), "catno", &mut out);
            }
        }
        if text_search && out.is_empty() {
            let title = disc
                .album_title
                .clone()
                .filter(|s| !s.is_empty())
                .or_else(|| disc.disc_title.clone().filter(|s| !s.is_empty()));
            let artist = disc
                .album_artist
                .clone()
                .filter(|s| !s.is_empty())
                .or_else(|| disc.disc_artist.clone().filter(|s| !s.is_empty()));
            if let Some(title) = title {
                let mut q = format!("release:{}", lucene_quote(&title));
                if let Some(a) = artist {
                    q += &format!(" AND artist:{}", lucene_quote(&a));
                }
                let v = self.json("release", &[("query", &q), ("limit", "10")])?;
                add(v.get("releases"), "text", &mut out);
            }
        }
        Ok(out)
    }

    pub fn lookup_release(&self, id: &str) -> Result<Release, MbError> {
        if !is_mbid(id) {
            return err("release id is not a MusicBrainz id");
        }
        let v = self.json(&format!("release/{id}"), &[("inc", RELEASE_INC)])?;
        clean_release(&v).map_or_else(|| err(format!("release {id}: malformed response")), Ok)
    }

    /// The release and medium for `area`, or `None` without a confident match. See pysacd's
    /// `find_release`.
    pub fn find_release(
        &self,
        disc: &DiscView,
        area: &AreaView,
        release_id: Option<&str>,
        text_search: bool,
        max_mean_diff: f64,
    ) -> Result<Option<Match>, MbError> {
        let cands: Vec<(String, &'static str)> = match release_id {
            Some(r) => vec![(release_id_arg(r)?, "release-id")],
            None => self.candidate_ids(disc, text_search)?,
        };
        let mut releases = Vec::new();
        for (rid, method) in cands {
            releases.push((self.lookup_release(&rid)?, method));
        }
        let mut best = best_medium(&releases, disc, area).filter(|m| confident(m, area, max_mean_diff));
        if best.is_none() && area.multichannel {
            best = via_stereo(&releases, disc, area, max_mean_diff);
        }
        let Some(mut best) = best else { return Ok(None) };
        let f = best.medium.format.clone().unwrap_or_default();
        if !f.contains("SACD") || f.contains("(CD layer") {
            best.warnings.push(format!(
                "matched medium format is {}, not SACD",
                py_repr(best.medium.format.as_deref())
            ));
        }
        if best.method == "text" {
            best.warnings
                .push("matched by title search: release-level data (date, label, catalog) may be a different pressing".into());
        }
        Ok(Some(best))
    }

    /// The front cover from the Cover Art Archive (the release, then its release group), as the
    /// bytes and the MIME type; `None` when there is none. A redirect elsewhere than the archive's
    /// hosts is an error when no cover was found, so that the user is told why covers stopped.
    pub fn fetch_cover(&self, release: &Release, size: &str) -> Result<Option<(Vec<u8>, &'static str)>, MbError> {
        let suffix = if size == "full" {
            "front".to_string()
        } else {
            format!("front-{size}")
        };
        let mut urls = vec![format!("{CAA}/release/{}/{suffix}", release.id)];
        if let Some(rg) = release.release_group.as_ref().and_then(|g| g.id.as_ref()) {
            urls.push(format!("{CAA}/release-group/{rg}/{suffix}"));
        }
        let mut refused: Option<MbError> = None;
        for url in urls {
            let r = self.fetch.get(
                &url,
                &GetOptions {
                    accept: "image/*",
                    limit: MAX_COVER,
                    deadline: COVER_DEADLINE,
                    redirect_hosts: Some(&COVER_HOSTS),
                },
            );
            match r {
                Err(e @ MbError::RedirectHost(_)) => {
                    refused = refused.or(Some(e));
                }
                Err(_) => {}
                Ok(data) => {
                    if let Some(m) = image_type(&data) {
                        return Ok(Some((data, m)));
                    }
                }
            }
        }
        match refused {
            Some(e) => err(format!(
                "the Cover Art Archive sent the download to a host this program does not follow ({e}). If the archive has moved its images, this needs a newer version; no cover was fetched"
            )),
            None => Ok(None),
        }
    }
}

/// `'image/jpeg'` or `'image/png'` from the magic bytes.
pub fn image_type(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else {
        None
    }
}

fn py_repr(s: Option<&str>) -> String {
    match s {
        None => "None".into(),
        Some(s) => {
            if s.contains('\'') && !s.contains('"') {
                format!("\"{s}\"")
            } else {
                format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
            }
        }
    }
}

// ---------------------------------------------------------------- the disc, as the lookup sees it

#[derive(Clone, Debug)]
pub struct TrackView {
    pub seconds: f64,
    pub isrc: Option<String>,
}

#[derive(Clone, Debug)]
pub struct AreaView {
    pub multichannel: bool,
    pub tracks: Vec<TrackView>,
}

#[derive(Clone, Debug, Default)]
pub struct DiscView {
    pub barcode: Option<String>,
    pub disc_catno: String,
    pub album_catno: String,
    pub album_title: Option<String>,
    pub disc_title: Option<String>,
    pub album_artist: Option<String>,
    pub disc_artist: Option<String>,
    pub album_set_size: u32,
    pub album_sequence_number: u32,
    /// The disc's stereo area, if it has one.
    pub stereo: Option<AreaView>,
}

pub fn area_view(area: &scarletbook::toc::Area) -> AreaView {
    AreaView {
        multichannel: area.slot != scarletbook::Slot::TwoChannel,
        tracks: area
            .tracks
            .iter()
            .map(|t| TrackView {
                seconds: f64::from(t.duration_frames) / 75.0,
                isrc: t.isrc.clone().filter(|s| !s.is_empty()),
            })
            .collect(),
    }
}

pub fn disc_view(toc: &scarletbook::toc::Toc) -> DiscView {
    let m = &toc.master;
    DiscView {
        barcode: crate::tags::barcode_of(toc),
        disc_catno: m.disc_catalog_number.clone(),
        album_catno: m.album_catalog_number.clone(),
        album_title: m.text.album_title.clone(),
        disc_title: m.text.disc_title.clone(),
        album_artist: m.text.album_artist.clone(),
        disc_artist: m.text.disc_artist.clone(),
        album_set_size: u32::from(m.album_set_size),
        album_sequence_number: u32::from(m.album_sequence_number),
        stereo: toc.areas.iter().find(|a| a.slot == scarletbook::Slot::TwoChannel).map(area_view),
    }
}

// ---------------------------------------------------------------- validated releases

fn is_mbid(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => *c == b'-',
            _ => c.is_ascii_digit() || (b'a'..=b'f').contains(c),
        })
}

fn mbid(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).filter(|s| is_mbid(s)).map(str::to_string)
}

fn string(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).map(str::to_string)
}

fn num(v: Option<&Value>) -> Option<f64> {
    match v {
        Some(Value::Number(n)) => n.as_f64().filter(|x| (0.0..1e12).contains(x)),
        _ => None,
    }
}

fn int(v: Option<&Value>) -> Option<i64> {
    match v {
        Some(Value::Number(n)) => n.as_i64().filter(|x| (0..1 << 31).contains(x)),
        Some(Value::String(s)) if s.is_ascii() && !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && s.len() <= 10 => {
            s.parse::<i64>().ok().filter(|x| *x < 1 << 31)
        }
        _ => None,
    }
}

fn dicts(v: Option<&Value>) -> Vec<&serde_json::Map<String, Value>> {
    match v {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_object).collect(),
        _ => Vec::new(),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Credit {
    pub name: String,
    pub joinphrase: String,
    pub artist_id: String,
    pub artist_name: String,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Recording {
    pub id: Option<String>,
    pub title: Option<String>,
    pub length: Option<f64>,
    pub isrcs: Vec<String>,
    pub credits: Vec<Credit>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct MbTrack {
    pub id: Option<String>,
    pub title: Option<String>,
    pub number: Option<String>,
    pub length: Option<f64>,
    pub position: Option<i64>,
    pub credits: Vec<Credit>,
    pub recording: Option<Recording>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Medium {
    pub format: Option<String>,
    pub position: Option<i64>,
    pub tracks: Vec<MbTrack>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct ReleaseGroup {
    pub id: Option<String>,
    pub first_release_date: Option<String>,
    pub primary_type: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct LabelInfo {
    pub label_name: Option<String>,
    pub catalog_number: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Release {
    pub id: String,
    pub title: Option<String>,
    pub date: Option<String>,
    pub barcode: Option<String>,
    pub country: Option<String>,
    pub status: Option<String>,
    pub credits: Vec<Credit>,
    pub release_group: Option<ReleaseGroup>,
    pub label_info: Vec<LabelInfo>,
    pub media: Vec<Medium>,
}

fn credits(v: Option<&Value>) -> Vec<Credit> {
    let mut out = Vec::new();
    for c in dicts(v) {
        let Some(artist) = c.get("artist").and_then(Value::as_object) else {
            continue;
        };
        let (Some(id), Some(aname)) = (mbid(artist.get("id")), string(artist.get("name"))) else {
            continue;
        };
        let name = string(c.get("name")).filter(|s| !s.is_empty()).unwrap_or_else(|| aname.clone());
        out.push(Credit {
            name,
            joinphrase: string(c.get("joinphrase")).unwrap_or_default(),
            artist_id: id,
            artist_name: aname,
        });
    }
    out
}

fn recording(v: Option<&Value>) -> Option<Recording> {
    let o = v?.as_object()?;
    Some(Recording {
        id: mbid(o.get("id")),
        title: string(o.get("title")),
        length: num(o.get("length")),
        isrcs: match o.get("isrcs") {
            Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
            _ => Vec::new(),
        },
        credits: credits(o.get("artist-credit")),
    })
}

fn track(o: &serde_json::Map<String, Value>) -> MbTrack {
    MbTrack {
        id: mbid(o.get("id")),
        title: string(o.get("title")),
        number: string(o.get("number")),
        length: num(o.get("length")),
        position: int(o.get("position")),
        credits: credits(o.get("artist-credit")),
        recording: recording(o.get("recording")),
    }
}

/// A release with only well-typed fields, or `None` without an MBID (pysacd's `clean_release`).
pub fn clean_release(v: &Value) -> Option<Release> {
    let o = v.as_object()?;
    let id = mbid(o.get("id"))?;
    Some(Release {
        id,
        title: string(o.get("title")),
        date: string(o.get("date")),
        barcode: string(o.get("barcode")),
        country: string(o.get("country")),
        status: string(o.get("status")),
        credits: credits(o.get("artist-credit")),
        release_group: o.get("release-group").and_then(Value::as_object).map(|g| ReleaseGroup {
            id: mbid(g.get("id")),
            first_release_date: string(g.get("first-release-date")),
            primary_type: string(g.get("primary-type")),
        }),
        label_info: dicts(o.get("label-info"))
            .into_iter()
            .map(|li| LabelInfo {
                label_name: li.get("label").and_then(Value::as_object).and_then(|l| string(l.get("name"))),
                catalog_number: string(li.get("catalog-number")),
            })
            .collect(),
        media: dicts(o.get("media"))
            .into_iter()
            .map(|m| Medium {
                format: string(m.get("format")),
                position: int(m.get("position")),
                tracks: dicts(m.get("tracks")).into_iter().map(track).collect(),
            })
            .collect(),
    })
}

pub fn credit_name(credits: &[Credit]) -> String {
    credits.iter().map(|c| format!("{}{}", c.name, c.joinphrase)).collect()
}

/// A user-supplied release id in canonical form.
pub fn release_id_arg(value: &str) -> Result<String, MbError> {
    let rid = value.trim().to_lowercase();
    if !is_mbid(&rid) {
        let shown: String = crate::text::for_terminal(&value.chars().take(80).collect::<String>());
        return err(format!(
            "--mb-release '{shown}' is not a MusicBrainz release id (expected the 36-character id from the release's URL, like 0a1b2c3d-...-...)"
        ));
    }
    Ok(rid)
}

// ---------------------------------------------------------------- matching

/// The physical disc number of each medium: MusicBrainz lists each layer of a disc as a medium.
pub fn physical_discs(media: &[Medium]) -> Vec<u32> {
    let (mut out, mut n) = (Vec::new(), 0u32);
    let mut base: Option<String> = None;
    let mut seen: Vec<String> = Vec::new();
    for m in media {
        let f = m.format.clone().unwrap_or_default();
        let b = f.split(" (").next().unwrap_or("").to_string();
        let layered = f.contains('(') && (f.contains("layer") || f.contains("channel"));
        let new_disc =
            !layered || base.as_deref() != Some(b.as_str()) || seen.contains(&f) || (f.contains("(CD layer") && !seen.is_empty());
        if new_disc {
            n += 1;
            base = Some(b);
            seen.clear();
        }
        seen.push(f);
        out.push(n);
    }
    out
}

#[derive(Clone, Debug)]
pub struct Match {
    pub release: Release,
    pub medium: Medium,
    /// Mean absolute difference of the track lengths in seconds.
    pub score: f64,
    pub isrc_hits: usize,
    /// `barcode`, `catno`, `text` or `release-id`.
    pub method: &'static str,
    pub warnings: Vec<String>,
    pub via_stereo: bool,
}

/// CPython's `sum()` of floats (3.12 and later): Neumaier's compensated sum.
fn py_sum(xs: &[f64]) -> f64 {
    let (mut s, mut c) = (0.0f64, 0.0f64);
    for &x in xs {
        let t = s + x;
        if !t.is_finite() {
            return xs.iter().fold(0.0, |a, b| a + b);
        }
        if s.abs() >= x.abs() {
            c += (s - t) + x;
        } else {
            c += (x - t) + s;
        }
        s = t;
    }
    s + c
}

fn score_medium(medium: &Medium, area: &AreaView) -> Option<(f64, usize)> {
    if medium.tracks.len() != area.tracks.len() {
        return None;
    }
    let mut diffs = Vec::new();
    let mut hits = 0;
    for (mt, at) in medium.tracks.iter().zip(&area.tracks) {
        if let Some(l) = mt.length.filter(|l| *l != 0.0) {
            diffs.push((l / 1000.0 - at.seconds).abs());
        }
        if let Some(isrc) = &at.isrc {
            if mt.recording.as_ref().is_some_and(|r| r.isrcs.contains(isrc)) {
                hits += 1;
            }
        }
    }
    let score = if diffs.is_empty() {
        99.0
    } else {
        py_sum(&diffs) / diffs.len() as f64
    };
    Some((score, hits))
}

fn best_medium(releases: &[(Release, &'static str)], disc: &DiscView, area: &AreaView) -> Option<Match> {
    let mut best: Option<(Match, f64)> = None;
    for (rel, method) in releases {
        for medium in &rel.media {
            let Some((score, hits)) = score_medium(medium, area) else {
                continue;
            };
            let fmt = medium.format.clone().unwrap_or_default();
            let mut rank = score - hits as f64 * 0.2;
            if fmt.contains("SACD") && !fmt.contains("(CD layer") {
                rank -= 0.5;
            }
            if fmt.contains("(CD layer") {
                rank += 0.5;
            }
            if fmt.contains("multichannel") == area.multichannel && fmt.contains("channel") {
                rank -= 0.5;
            }
            if disc.album_set_size > 1 {
                // pysacd finds the medium's index by equality: the first of equal media
                let idx = rel.media.iter().position(|m| m == medium).unwrap_or(0);
                if physical_discs(&rel.media)[idx] == disc.album_sequence_number {
                    rank -= 1.0;
                }
            }
            if best.as_ref().is_none_or(|(_, r)| rank < *r) {
                best = Some((
                    Match {
                        release: rel.clone(),
                        medium: medium.clone(),
                        score,
                        isrc_hits: hits,
                        method,
                        warnings: Vec::new(),
                        via_stereo: false,
                    },
                    rank,
                ));
            }
        }
    }
    best.map(|(m, _)| m)
}

fn confident(m: &Match, area: &AreaView, max_mean_diff: f64) -> bool {
    m.score <= max_mean_diff || m.isrc_hits >= (area.tracks.len() / 2).max(1) || m.method == "release-id"
}

fn via_stereo(releases: &[(Release, &'static str)], disc: &DiscView, area: &AreaView, max_mean_diff: f64) -> Option<Match> {
    let stereo = disc.stereo.as_ref()?;
    let sm = best_medium(releases, disc, stereo)?;
    if !confident(&sm, stereo, max_mean_diff) {
        return None;
    }
    let rel = &sm.release;
    let fmt = sm.medium.format.clone().unwrap_or_default();
    if !fmt.contains("SACD") || fmt.contains("(CD layer") || fmt.contains("multichannel") {
        return None;
    }
    let discs = physical_discs(&rel.media);
    let discno = rel.media.iter().zip(&discs).find(|(m, _)| **m == sm.medium).map(|(_, n)| *n)?;
    let mc: Vec<&Medium> = rel
        .media
        .iter()
        .zip(&discs)
        .filter(|(m, n)| {
            **n == discno && {
                let f = m.format.clone().unwrap_or_default();
                f.contains("SACD") && f.contains("multichannel") && m.tracks.len() == area.tracks.len()
            }
        })
        .map(|(m, _)| m)
        .collect();
    if mc.len() != 1 {
        return None;
    }
    let (score, hits) = score_medium(mc[0], area)?;
    let warning = format!(
        "multichannel track lengths differ from MusicBrainz's by {score:.1} s on average (limit {max_mean_diff:.1} s); matched through the disc's stereo area, which matches this release by {:.1} s",
        sm.score
    );
    Some(Match {
        release: rel.clone(),
        medium: mc[0].clone(),
        score,
        isrc_hits: hits,
        method: sm.method,
        warnings: vec![warning],
        via_stereo: true,
    })
}

// ---------------------------------------------------------------- tags

/// Overlays MusicBrainz data on a track's tags (pysacd's `apply_musicbrainz`); the disc's own
/// fields (composer, ISRC, ...) stay. `number` is the track's number on the disc. A release whose
/// medium lacks the track leaves the tags as they are.
pub fn apply_musicbrainz(t: &mut Tags, m: &Match, number: u32, track_has_isrc: bool) {
    let Some(mt) = (number as usize).checked_sub(1).and_then(|i| m.medium.tracks.get(i)) else {
        return;
    };
    let (rel, med) = (&m.release, &m.medium);
    let rec = mt.recording.clone().unwrap_or_default();
    let rg = rel.release_group.clone().unwrap_or_default();
    let nonempty = |s: &Option<String>| s.clone().filter(|s| !s.is_empty());
    let mut new = t.clone();
    new.put("ALBUM", nonempty(&rel.title));
    new.put("ALBUMARTIST", [credit_name(&rel.credits)]);
    new.put("TITLE", nonempty(&mt.title).or_else(|| nonempty(&rec.title)));
    let credits: &[Credit] = if !mt.credits.is_empty() {
        &mt.credits
    } else if !rec.credits.is_empty() {
        &rec.credits
    } else {
        &rel.credits
    };
    new.put("ARTIST", [credit_name(credits)]);
    new.put("DATE", nonempty(&rel.date));
    new.put("ORIGINALDATE", nonempty(&rg.first_release_date));
    let discs = physical_discs(&rel.media);
    if let Some(i) = rel.media.iter().position(|x| x == med) {
        new.put("DISCNUMBER", [discs[i].to_string()]);
    }
    new.put("DISCTOTAL", [discs.iter().max().copied().unwrap_or(0).to_string()]);
    new.put("TRACKNUMBER", mt.position.map(|p| p.to_string()));
    let mut labels: Vec<String> = Vec::new();
    for l in rel.label_info.iter().filter_map(|li| li.label_name.clone()) {
        if !labels.contains(&l) {
            labels.push(l);
        }
    }
    new.put("LABEL", labels);
    let mut catnos: Vec<String> = Vec::new();
    for c in rel
        .label_info
        .iter()
        .filter_map(|li| li.catalog_number.clone())
        .filter(|c| !c.is_empty())
    {
        if !catnos.contains(&c) {
            catnos.push(c);
        }
    }
    new.put("CATALOGNUMBER", catnos);
    new.put("BARCODE", nonempty(&rel.barcode));
    new.put("MEDIA", nonempty(&med.format));
    new.put("RELEASECOUNTRY", nonempty(&rel.country));
    new.put(
        "RELEASESTATUS",
        rel.status.clone().map(|s| s.to_lowercase()).filter(|s| !s.is_empty()),
    );
    new.put(
        "RELEASETYPE",
        rg.primary_type.clone().map(|s| s.to_lowercase()).filter(|s| !s.is_empty()),
    );
    new.put("MUSICBRAINZ_ALBUMID", [rel.id.clone()]);
    new.put("MUSICBRAINZ_RELEASEGROUPID", rg.id.clone());
    new.put("MUSICBRAINZ_RELEASETRACKID", mt.id.clone());
    new.put("MUSICBRAINZ_TRACKID", rec.id.clone());
    new.put(
        "MUSICBRAINZ_ARTISTID",
        credits.iter().map(|c| c.artist_id.clone()).collect::<Vec<_>>(),
    );
    new.put(
        "MUSICBRAINZ_ALBUMARTISTID",
        rel.credits.iter().map(|c| c.artist_id.clone()).collect::<Vec<_>>(),
    );
    if !track_has_isrc {
        new.put("ISRC", rec.isrcs.iter().take(1).cloned().collect::<Vec<_>>());
    }
    *t = new;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_are_checked_like_pysacd() {
        let h = &COVER_HOSTS;
        assert!(host_allowed("https://coverartarchive.org/release/x/front", h));
        assert!(host_allowed("https://ia800000.us.archive.org/1/items/x.jpg", h));
        assert!(host_allowed("https://archive.org:443/x", h));
        assert!(!host_allowed("https://evil.example/x", h));
        assert!(!host_allowed("https://archive.org.evil.example/x", h));
        assert!(!host_allowed("https://evilarchive.org/x", h));
        assert!(!host_allowed("https://user@archive.org/x", h));
        assert!(!host_allowed("https://archive.org:8443/x", h));
        assert!(!host_allowed("http://archive.org/x", h));
        assert!(!host_allowed("https://archive.org\\@evil/x", h));
    }

    const OPTIONS: GetOptions<'static> = GetOptions {
        accept: "application/xml",
        limit: 1 << 16,
        deadline: Duration::from_secs(5),
        redirect_hosts: None,
    };
    const POST_URL: &str = "https://musicbrainz.org/ws/2/recording/?client=test-1";

    fn tester() -> Credentials {
        Credentials {
            user: "tester".into(),
            password: "hunter2".into(),
        }
    }

    /// Runs [`post_exchange`] against canned answers: its result and the `Authorization` header of
    /// each request made. A request beyond the canned answers fails the test.
    fn exchange(answers: &[(u16, Option<&str>, &str)]) -> (Result<Vec<u8>, MbError>, Vec<Option<String>>) {
        let mut sent = Vec::new();
        let r = post_exchange(POST_URL, &tester(), |authorization| {
            let (status, challenge, body) = answers[sent.len()];
            sent.push(authorization.map(str::to_string));
            Ok((status, challenge.map(str::to_string), body.as_bytes().to_vec()))
        });
        (r, sent)
    }

    #[test]
    fn credentials_are_refused_to_any_other_host() {
        // Every one of these returns before a request is made: nothing here reaches the network.
        for url in [
            "https://example.org/ws/2/recording/",
            "http://musicbrainz.org/ws/2/recording/",
            "https://musicbrainz.org.example/ws/2/recording/",
            "https://evilmusicbrainz.org/ws/2/recording/",
            "https://user@musicbrainz.org/ws/2/recording/",
            "https://musicbrainz.org@example.org/ws/2/recording/",
            "https://musicbrainz.org:8443/ws/2/recording/",
            "https://example.org/musicbrainz.org/",
            "musicbrainz.org/ws/2/recording/",
            "",
        ] {
            let e = Live::new().post(url, b"<x/>", &tester(), &OPTIONS).unwrap_err().to_string();
            assert_eq!(e, "refusing to send credentials to a host that is not musicbrainz.org", "{url}");
        }
        assert!(is_musicbrainz(POST_URL));
        assert!(is_musicbrainz("https://beta.musicbrainz.org/ws/2/recording/"));
    }

    #[test]
    fn a_digest_challenge_is_answered_with_a_second_request() {
        let (r, sent) = exchange(&[
            (401, Some("Digest realm=\"musicbrainz.org\", nonce=\"abc\""), "login"),
            (200, None, "OK"),
        ]);
        assert_eq!(r.unwrap(), b"OK");
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0], None, "the first request carries no credentials");
        let header = sent[1].as_deref().unwrap();
        let uri = "/ws/2/recording/?client=test-1";
        let response = crate::digest::response(&tester(), "musicbrainz.org", "POST", uri, "abc", None, "", "");
        assert!(header.starts_with("Digest username=\"tester\""), "{header}");
        assert!(header.contains(&format!("uri=\"{uri}\"")), "{header}");
        assert!(header.contains(&format!("response=\"{response}\"")), "{header}");
        assert!(!header.contains("hunter2"), "{header}");
    }

    #[test]
    fn a_second_401_is_a_refused_login() {
        let ch = Some("Digest realm=\"musicbrainz.org\", nonce=\"abc\", qop=\"auth\"");
        let (r, sent) = exchange(&[(401, ch, ""), (401, ch, "")]);
        assert_eq!(r.unwrap_err().to_string(), "MusicBrainz refused the user name or password");
        assert_eq!(sent.len(), 2);
    }

    #[test]
    fn no_credentials_without_a_digest_challenge() {
        for challenge in [None, Some("Basic realm=\"musicbrainz.org\"")] {
            let (r, sent) = exchange(&[(401, challenge, "")]);
            assert!(r.is_err(), "{challenge:?}");
            assert_eq!(sent, [None], "{challenge:?}");
        }
    }

    #[test]
    fn a_redirect_answer_is_an_error() {
        let (r, sent) = exchange(&[(302, None, "moved")]);
        assert_eq!(r.unwrap_err().to_string(), "HTTP 302 from MusicBrainz: moved");
        assert_eq!(sent, [None]);
    }

    #[test]
    fn urlencode_is_quote_plus() {
        assert_eq!(
            urlencode(&[("query", "catno:\"A B\""), ("limit", "25"), ("fmt", "json")]),
            "query=catno%3A%22A+B%22&limit=25&fmt=json"
        );
    }

    #[test]
    fn the_user_agent_names_the_project_only() {
        let ua = user_agent();
        assert!(ua.starts_with("dsd-toolbox-sacd/"));
        assert!(!ua.contains('@'));
    }

    #[test]
    fn python_sum_is_compensated() {
        // plain addition gives 0.30000000000000004 here, CPython 3.12+ gives 0.3
        assert_eq!(py_sum(&[0.1, 0.2]), 0.30000000000000004_f64.min(0.1 + 0.2));
        assert_eq!(py_sum(&[0.1; 10]), 1.0);
    }

    #[test]
    fn physical_discs_group_layers() {
        let m = |f: &str| Medium {
            format: Some(f.into()),
            ..Medium::default()
        };
        let media = [
            m("Hybrid SACD (CD layer)"),
            m("Hybrid SACD (SACD layer, 2 channels)"),
            m("Hybrid SACD (SACD layer, multichannel)"),
            m("Hybrid SACD (CD layer)"),
            m("CD"),
        ];
        assert_eq!(physical_discs(&media), vec![1, 1, 1, 2, 3]);
    }

    #[test]
    fn validation_drops_what_is_not_well_typed() {
        let v: Value = serde_json::json!({
            "id": "0a1b2c3d-0000-4000-8000-000000000001", "title": ["x"], "date": "2024-01-01",
            "artist-credit": [{"name": "", "joinphrase": 5, "artist": {"id": "0a1b2c3d-0000-4000-8000-000000000002", "name": "Ann"}},
                              {"artist": {"id": "bad", "name": "No"}}],
            "media": [{"format": "SACD", "position": "2", "tracks": [{"length": -1, "position": 3.5, "title": "T"}]}]
        });
        let r = clean_release(&v).unwrap();
        assert_eq!(r.title, None);
        assert_eq!(r.credits.len(), 1);
        assert_eq!((r.credits[0].name.as_str(), r.credits[0].joinphrase.as_str()), ("Ann", ""));
        assert_eq!(r.media[0].position, Some(2));
        assert_eq!((r.media[0].tracks[0].length, r.media[0].tracks[0].position), (None, None));
        assert!(clean_release(&serde_json::json!({"id": "nope"})).is_none());
    }
}
