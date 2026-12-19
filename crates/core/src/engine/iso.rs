//! SACD ISO: list areas and tracks, and extract tracks to DSF or DSDIFF, through the
//! `dsd-toolbox-sacd` crate (pysacd's names and tags).

use super::disc;
use super::{Ctx, EngineError, EngineOutput};
use crate::model::{DiscInfo, IsoSpec};
use dsd_toolbox_sacd::IsoSource;
use std::path::Path;

/// The areas and tracks of an ISO.
pub fn probe(path: &Path) -> Result<DiscInfo, EngineError> {
    disc::probe(&IsoSource(path.to_path_buf()))
}

pub fn run(spec: &IsoSpec, ctx: &Ctx) -> Result<EngineOutput, EngineError> {
    disc::copy(
        &IsoSource(spec.iso.clone()),
        &disc::CopyArgs {
            out_dir: &spec.out_dir,
            area: spec.area,
            tracks: &spec.tracks,
            container: spec.container,
            lookup: spec.lookup,
        },
        false,
        ctx,
    )
}
