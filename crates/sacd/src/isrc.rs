//! ISRC submission to MusicBrainz (the port of pysacd's `isrcsubmit.py`): the ISRCs a disc
//! carries, attached to the recordings of the release it matches. A submission is planned first
//! ([`plan`], which is also the `--dry-run` output) and sent in batches ([`submit`]).

use crate::musicbrainz::{AreaView, Client, Credentials, GetOptions, Match, MbError};
use std::time::Duration;

/// Recordings per request (the service takes a few hundred; a disc has far fewer).
const BATCH: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Submission {
    /// The track's number on the disc (1-based).
    pub track: usize,
    pub recording: String,
    pub isrc: String,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub release: String,
    pub submissions: Vec<Submission>,
    /// Tracks whose recording already has the disc's ISRC.
    pub already: usize,
    /// Tracks left out, each with the reason.
    pub skipped: Vec<String>,
}

/// An ISRC as the service takes it: 12 characters, two letters, three letters or digits, seven
/// digits; hyphens and case are normalised away.
pub fn normalise(isrc: &str) -> Option<String> {
    let s: String = isrc
        .chars()
        .filter(|c| *c != '-' && !c.is_whitespace())
        .collect::<String>()
        .to_ascii_uppercase();
    let b = s.as_bytes();
    (b.len() == 12
        && b[..2].iter().all(u8::is_ascii_uppercase)
        && b[2..5].iter().all(u8::is_ascii_alphanumeric)
        && b[5..].iter().all(u8::is_ascii_digit))
    .then_some(s)
}

/// What to submit for `area` against the matched medium: its tracks in order are the disc's.
pub fn plan(m: &Match, area: &AreaView) -> Result<Plan, MbError> {
    if m.medium.tracks.len() != area.tracks.len() {
        return Err(MbError::Msg(format!(
            "the release's medium has {} tracks, the disc area {}: not submitting",
            m.medium.tracks.len(),
            area.tracks.len()
        )));
    }
    let mut p = Plan {
        release: m.release.id.clone(),
        ..Plan::default()
    };
    for (i, (mt, at)) in m.medium.tracks.iter().zip(&area.tracks).enumerate() {
        let n = i + 1;
        let Some(raw) = &at.isrc else {
            p.skipped.push(format!("track {n}: the disc has no ISRC"));
            continue;
        };
        let Some(isrc) = normalise(raw) else {
            p.skipped.push(format!("track {n}: the disc's ISRC is not well formed"));
            continue;
        };
        let Some(rec) = mt.recording.as_ref().and_then(|r| r.id.as_ref().map(|id| (r, id))) else {
            p.skipped.push(format!("track {n}: the release has no recording here"));
            continue;
        };
        if rec.0.isrcs.iter().any(|x| x.eq_ignore_ascii_case(&isrc)) {
            p.already += 1;
        } else if p.submissions.iter().any(|s| s.recording == *rec.1 && s.isrc == isrc) {
            p.skipped.push(format!("track {n}: same recording and ISRC as an earlier track"));
        } else {
            p.submissions.push(Submission {
                track: n,
                recording: rec.1.clone(),
                isrc,
            });
        }
    }
    Ok(p)
}

/// The request bodies (XML, MusicBrainz web service 2), one per batch of recordings. Every value
/// was validated as an id or an ISRC, so none needs escaping.
pub fn bodies(subs: &[Submission]) -> Vec<String> {
    let mut by_rec: Vec<(&str, Vec<&str>)> = Vec::new();
    for s in subs {
        match by_rec.iter_mut().find(|(r, _)| *r == s.recording) {
            Some((_, v)) => v.push(&s.isrc),
            None => by_rec.push((&s.recording, vec![&s.isrc])),
        }
    }
    by_rec
        .chunks(BATCH)
        .map(|chunk| {
            let mut x = String::from(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<metadata xmlns=\"http://musicbrainz.org/ns/mmd-2.0#\"><recording-list>",
            );
            for (rec, isrcs) in chunk {
                x.push_str(&format!("<recording id=\"{rec}\"><isrc-list count=\"{}\">", isrcs.len()));
                for i in isrcs {
                    x.push_str(&format!("<isrc id=\"{i}\"/>"));
                }
                x.push_str("</isrc-list></recording>");
            }
            x.push_str("</recording-list></metadata>");
            x
        })
        .collect()
}

/// The client name MusicBrainz asks submissions to carry.
pub fn client_id() -> String {
    format!("dsd-toolbox-sacd-{}", env!("CARGO_PKG_VERSION"))
}

impl Client<'_> {
    /// Where submissions go.
    pub fn submit_url(&self) -> String {
        format!("{}/recording?client={}", self.api, client_id())
    }
}

/// Send the plan. Returns the number of requests made.
pub fn submit(client: &Client<'_>, plan: &Plan, auth: &Credentials) -> Result<usize, MbError> {
    let url = client.submit_url();
    let bodies = bodies(&plan.submissions);
    for b in &bodies {
        client.fetch.post(
            &url,
            b.as_bytes(),
            auth,
            &GetOptions {
                accept: "application/xml",
                limit: 1 << 16,
                deadline: Duration::from_secs(60),
                redirect_hosts: None,
            },
        )?;
    }
    Ok(bodies.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isrc_forms() {
        assert_eq!(normalise("us-abc-12-34567").as_deref(), Some("USABC1234567"));
        assert_eq!(normalise("usabc1234567").as_deref(), Some("USABC1234567"));
        assert_eq!(normalise("USABC123456"), None);
        assert_eq!(normalise("1SABC1234567"), None);
        assert_eq!(normalise("USABC12345X7"), None);
    }

    #[test]
    fn xml_groups_by_recording() {
        let s = |t, r: &str, i: &str| Submission {
            track: t,
            recording: r.into(),
            isrc: i.into(),
        };
        let b = bodies(&[s(1, "R1", "AA0000000001"), s(2, "R2", "AA0000000002"), s(3, "R1", "AA0000000003")]);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].matches("<recording id=").count(), 2);
        assert!(b[0].contains("<recording id=\"R1\"><isrc-list count=\"2\"><isrc id=\"AA0000000001\"/><isrc id=\"AA0000000003\"/>"));
    }
}
