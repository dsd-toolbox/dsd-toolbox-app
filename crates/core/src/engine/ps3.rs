//! Copy a disc from a PS3 running SACD Ripper, with the `dsd-toolbox-sacd` crate (pure Rust).
//! The [`Ps3Backend`] trait stays as the seam for tests and other clients.

use super::disc;
use super::{Ctx, EngineError, EngineOutput};
use crate::model::{DiscInfo, Ps3Spec, ToolStatus};
use dsd_toolbox_sacd::Ps3Source;
use std::time::Duration;

pub trait Ps3Backend: Send + Sync {
    /// Whether the backend can run, with its version or the reason it cannot.
    fn status(&self) -> ToolStatus;
    /// Lists the disc in the PS3.
    fn probe(&self, host: &str, port: u16) -> Result<DiscInfo, EngineError>;
    /// Copies the disc, reporting through `ctx` and stopping when it is cancelled.
    fn copy(&self, spec: &Ps3Spec, ctx: &Ctx) -> Result<EngineOutput, EngineError>;
}

/// The built-in backend.
pub struct SacdPs3;

impl Ps3Backend for SacdPs3 {
    fn status(&self) -> ToolStatus {
        ToolStatus {
            installed: true,
            path: String::new(),
            version: format!("dsd-toolbox-sacd {}", env!("CARGO_PKG_VERSION")),
            problem: String::new(),
        }
    }
    fn probe(&self, host: &str, port: u16) -> Result<DiscInfo, EngineError> {
        disc::probe(&Ps3Source::new(host, port))
    }
    fn copy(&self, spec: &Ps3Spec, ctx: &Ctx) -> Result<EngineOutput, EngineError> {
        disc::copy(
            &Ps3Source::new(&spec.host, spec.port),
            &disc::CopyArgs {
                out_dir: &spec.out_dir,
                area: spec.area,
                tracks: &spec.tracks,
                container: spec.container,
                lookup: spec.lookup,
                existing: spec.existing,
                key: &super::lookup::key_ps3(&spec.host, spec.port),
            },
            true,
            ctx,
        )
    }
}

/// Opens a TCP connection to the PS3 to prove it is reachable.
pub fn check_reachable(host: &str, port: u16) -> Result<(), String> {
    use std::net::ToSocketAddrs;
    let addrs = (host, port).to_socket_addrs().map_err(|e| format!("cannot resolve {host}: {e}"))?;
    let mut last = String::from("no address");
    for a in addrs {
        match std::net::TcpStream::connect_timeout(&a, Duration::from_secs(3)) {
            Ok(_) => return Ok(()),
            Err(e) => last = e.to_string(),
        }
    }
    Err(format!("cannot connect to {host}:{port}: {last}"))
}

/// The files a copy of the disc in the PS3 would write.
pub fn plan(spec: &Ps3Spec) -> Result<Vec<std::path::PathBuf>, EngineError> {
    let (ctx, _) = Ctx::detached();
    disc::plan(
        &Ps3Source::new(&spec.host, spec.port),
        &disc::CopyArgs {
            out_dir: &spec.out_dir,
            area: spec.area,
            tracks: &spec.tracks,
            container: spec.container,
            lookup: spec.lookup,
            existing: spec.existing,
            key: &super::lookup::key_ps3(&spec.host, spec.port),
        },
        &ctx,
    )
}
