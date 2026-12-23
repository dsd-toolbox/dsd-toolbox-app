//! Copy SACDs from an ISO image or from a PS3 running SACD Ripper to DSF and DSDIFF files,
//! with the names and tags pysacd gives them. Rust only: this replaces pysacd in the app.
//!
//! - [`source`]: the disc ([`source::IsoSource`], [`source::Ps3Source`]) behind one trait.
//! - [`info`]: areas, tracks and their text.
//! - [`extract`]: [`extract::copy`] with its [`extract::Options`], events and cancel token.
//! - [`event`]: progress events, one JSON object each for `--progress-json`.
//! - [`ps3`]: the SACD Ripper protocol client and simulator.
//!
//! See `API.md`.

pub mod digest;
pub mod error;
pub mod event;
pub mod extract;
pub mod id3;
pub mod info;
pub mod isrc;
pub mod musicbrainz;
pub mod naming;
pub mod ps3;
pub mod sbcompat;
pub mod source;
pub mod tags;
pub mod text;

pub use error::{Error, Result};
pub use event::{Event, Gap};
pub use extract::{copy, lookup_areas, Areas, Container, Options, Prefetched, PrefetchedArea, Report};
pub use info::{read_info, DiscInfo};
pub use ps3::CancelToken;
pub use source::{from_spec, DiscSource, IsoSource, Ps3Source, Want};
