//! SACD ISO: list areas and tracks, and extract tracks to DSF or DSDIFF, through the
//! `dsd-toolbox-sacd` crate (pysacd's names and tags).

use super::disc;
use super::{Ctx, EngineError, EngineOutput};
use crate::model::{DiscInfo, IsoSpec};
use dsd_toolbox_sacd::IsoSource;
use std::path::Path;

/// The areas and tracks of an ISO.
pub fn probe(path: &Path) -> Result<DiscInfo, EngineError> {
    disc::probe(&IsoSource(path.to_path_buf())).map_err(|e| match e {
        EngineError::Failed(_) if !is_sacd_image(path) => EngineError::failed("This ISO is not an SACD image."),
        e => e,
    })
}

/// Sector 510 of an SACD image holds the master TOC, which starts with `SACDMTOC`.
pub fn is_sacd_image(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let mut mark = [0u8; 8];
    std::fs::File::open(path)
        .and_then(|mut f| {
            f.seek(SeekFrom::Start(510 * 2048))?;
            f.read_exact(&mut mark)
        })
        .is_ok()
        && &mark == b"SACDMTOC"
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
            existing: spec.existing,
            key: &super::lookup::key_iso(&spec.iso),
        },
        false,
        ctx,
    )
}

/// The files a copy of the ISO would write.
pub fn plan(spec: &IsoSpec) -> Result<Vec<std::path::PathBuf>, EngineError> {
    let (ctx, _) = Ctx::detached();
    disc::plan(
        &IsoSource(spec.iso.clone()),
        &disc::CopyArgs {
            out_dir: &spec.out_dir,
            area: spec.area,
            tracks: &spec.tracks,
            container: spec.container,
            lookup: spec.lookup,
            existing: spec.existing,
            key: &super::lookup::key_iso(&spec.iso),
        },
        &ctx,
    )
}
