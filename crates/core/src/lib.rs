//! DSD Toolbox core: the engines and the job queue behind every shell (Tauri, terminal).
//!
//! No UI types. Work runs on worker threads and reports through [`Event`]s; a cancel flag
//! stops a job at its next progress call. See `API.md`.

pub mod core;
pub mod engine;
pub mod model;

pub use crate::core::{default_output_dir, Core};
pub use crate::engine::ps3::{check_address as check_ps3_address, Ps3Backend, SacdPs3};
pub use crate::engine::tags::Tags;
pub use crate::engine::{Ctx, EngineError, EngineOutput};
pub use crate::model::*;
