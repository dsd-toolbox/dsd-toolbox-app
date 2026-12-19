//! DSD and PCM converter measurement: a port of the Python `dsd-measure` (0.1.4) to Rust.
//!
//! Layout follows the port stages: [`levels`], [`signals`], file I/O ([`dsd`], [`wav`], [`aiff`]),
//! the reference delta-sigma modulator ([`modulator`]) and the measurement stages. The numbers are
//! checked against vectors recorded from the Python original (see the `oracle/` directory of the
//! repository); each module states its tolerance.
#![forbid(unsafe_code)]

pub mod aiff;
pub mod analyse;
pub mod content;
pub mod control;
pub mod decode;
pub mod device;
pub mod dsd;
pub mod encodefile;
pub mod error;
pub mod fileanalysis;
pub mod floor;
pub mod levels;
pub mod modulator;
pub mod rng;
pub mod signals;
pub mod wav;

pub use error::{Error, Result};
