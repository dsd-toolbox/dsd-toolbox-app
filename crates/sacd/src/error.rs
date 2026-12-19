//! Errors of the crate.

use crate::ps3::RemoteError;
use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// Reading or writing a file.
    Io(std::io::Error),
    /// The image is not a readable SACD, or a request does not fit the disc.
    Disc(String),
    /// The PS3 server or the network.
    Ps3(RemoteError),
    /// The caller cancelled; partial files are removed.
    Cancelled,
    /// A rule stopped the copy (names, silence limit, existing disc).
    Refused(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Disc(m) | Error::Refused(m) => f.write_str(m),
            Error::Ps3(e) => write!(f, "{e}"),
            Error::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
impl From<RemoteError> for Error {
    fn from(e: RemoteError) -> Self {
        match e {
            RemoteError::Cancelled => Error::Cancelled,
            e => Error::Ps3(e),
        }
    }
}
impl From<scarletbook::Error> for Error {
    fn from(e: scarletbook::Error) -> Self {
        Error::Disc(e.to_string())
    }
}
