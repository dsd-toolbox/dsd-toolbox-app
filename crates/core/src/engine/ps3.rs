//! Copy a disc from a PS3 running SACD Ripper. Not in this beta: the Rust client
//! (`crates/sacd`) is being written, and the app ships no Python. The trait is the seam it
//! will plug into; until then the backend is [`NotYet`], which says so.

use super::{Ctx, EngineError, EngineOutput};
use crate::model::{Ps3Spec, ToolStatus};
use std::time::Duration;

pub const COMING_LATER: &str = "Copying from a PS3 is coming in a later beta";

pub trait Ps3Backend: Send + Sync {
    /// Whether the backend can run, with its version or the reason it cannot.
    fn status(&self) -> ToolStatus;
    /// Copies the disc, reporting through `ctx` and stopping when it is cancelled.
    fn copy(&self, spec: &Ps3Spec, ctx: &Ctx) -> Result<EngineOutput, EngineError>;
}

/// The beta's backend: no PS3 copy yet.
pub struct NotYet;

impl Ps3Backend for NotYet {
    fn status(&self) -> ToolStatus {
        ToolStatus {
            installed: false,
            path: String::new(),
            version: String::new(),
            problem: COMING_LATER.into(),
        }
    }
    fn copy(&self, _spec: &Ps3Spec, _ctx: &Ctx) -> Result<EngineOutput, EngineError> {
        Err(EngineError::failed(COMING_LATER))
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
