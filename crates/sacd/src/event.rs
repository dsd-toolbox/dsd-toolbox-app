//! Progress events: what a copy reports to its caller. Serialises to one JSON object per
//! event (`"event"` names the kind), which is the `--progress-json` stream of the CLI.

use serde::Serialize;

/// One gap in the audio: frames the image lacked or could not decode, written as filler.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Gap {
    pub area: String,
    pub track: u32,
    /// First and end frame (75 per second) of the area's timeline.
    pub first_frame: u32,
    pub end_frame: u32,
    /// `missing` (not on the image, silence), `invalid` (DST that does not decode) or
    /// `unreadable` (sectors the source could not read).
    pub kind: &'static str,
}

impl Gap {
    /// `area track N mm:ss:ff-mm:ss:ff (frame F, n frames, x s): kind`, the end being the last frame lost.
    pub fn describe(&self) -> String {
        let t = |f: u32| format!("{:02}:{:02}:{:02}", f / 4500, f / 75 % 60, f % 75);
        let n = self.end_frame.saturating_sub(self.first_frame);
        format!(
            "{} track {} {}-{} (frame {}, {} frames, {:.2} s): {}",
            self.area,
            self.track,
            t(self.first_frame),
            t(self.end_frame.saturating_sub(1).max(self.first_frame)),
            self.first_frame,
            n,
            f64::from(n) / 75.0,
            self.kind
        )
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    /// The network source is connecting, copying, or reconnecting (PS3 only).
    Network {
        stage: &'static str,
        done_sectors: u64,
        total_sectors: u64,
    },
    /// The plan: what will be written.
    Plan { area: String, tracks: usize, dirs: Vec<String> },
    /// A track is starting.
    TrackStart {
        index: usize,
        count: usize,
        number: u32,
        path: String,
    },
    /// Bytes written, over the whole run. `percent` is 0 to 100.
    Progress {
        done_bytes: u64,
        total_bytes: u64,
        percent: f64,
        message: String,
    },
    /// A track is finished and in place.
    TrackDone {
        number: u32,
        path: String,
        bytes: u64,
        missing_frames: u32,
        invalid_frames: u32,
    },
    /// A track was not written (exists, no audio, past the end of the image).
    Skipped { number: u32, path: String, reason: String },
    /// Audio was lost (salvage reporting).
    Gap { gap: Gap },
    /// Something worth telling the user: the MusicBrainz release that matched, a missing cover.
    Note { message: String },
    /// A warning that does not stop the copy.
    Warning { message: String },
    /// The run is over.
    Done {
        files: usize,
        gaps: usize,
        failed: usize,
        skipped: usize,
    },
}

impl Event {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{\"event\":\"error\"}".into())
    }
}
