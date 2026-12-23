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

/// Refuses anything but a plain host name or IP address, and port 0, before any network use: no URL,
/// path, user name or `host:port`. The message is for the user.
pub fn check_address(host: &str, port: u16) -> Result<(), String> {
    let label = |l: &str| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    if host.is_empty() {
        return Err("Enter the PS3 address.".into());
    }
    let name = host.strip_suffix('.').unwrap_or(host);
    if host.parse::<std::net::IpAddr>().is_err() && !(name.len() <= 253 && name.split('.').all(label)) {
        return Err("The PS3 address must be a plain host name or IP address, without a port, path or http://.".into());
    }
    if port == 0 {
        return Err("The port must be a number from 1 to 65535.".into());
    }
    Ok(())
}

/// Opens a TCP connection to the PS3 to prove it is reachable.
pub fn check_reachable(host: &str, port: u16) -> Result<(), String> {
    use std::net::ToSocketAddrs;
    check_address(host, port)?;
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
    check_address(&spec.host, spec.port).map_err(EngineError::Failed)?;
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

#[cfg(test)]
mod tests {
    use super::check_address;

    #[test]
    fn only_plain_hosts_and_addresses_are_accepted() {
        for h in ["192.0.2.7", "::1", "2001:db8::7", "ps3", "ps3.lan", "ps3.lan.", "my-ps3_1.example"] {
            assert_eq!(check_address(h, 2002), Ok(()), "{h}");
        }
        for h in [
            "",
            " ps3",
            "http://ps3",
            "ps3/disc",
            "/dev/sr0",
            "../ps3",
            "..",
            "ps3:2002",
            "[::1]",
            "user@ps3",
            "ps3 lan",
            "ps3\n",
            "ps3?x",
            "-ps3",
            "ps3-",
            "a..b",
            "caf\u{e9}",
        ] {
            assert!(check_address(h, 2002).is_err(), "{h:?}");
        }
        assert!(check_address(&"a".repeat(64), 2002).is_err());
        assert!(check_address(&["a"; 128].join("."), 2002).is_err());
        assert!(check_address("ps3", 0).is_err());
    }
}
