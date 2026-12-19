//! Measure. Not in this beta: the app ships no Python, so it does not call the
//! `dsd-measure` command line, and nothing is faked.

use super::{Ctx, EngineError, EngineOutput};
use crate::model::{ConverterInfo, MeasureSpec, MeasureStatus, ToolStatus};

pub const COMING_LATER: &str = "Measure is coming in a later beta";

pub fn status() -> MeasureStatus {
    MeasureStatus {
        tool: ToolStatus {
            installed: false,
            path: String::new(),
            version: String::new(),
            problem: COMING_LATER.into(),
        },
        converters: Vec::<ConverterInfo>::new(),
    }
}

pub fn run(_spec: &MeasureSpec, _ctx: &Ctx) -> Result<EngineOutput, EngineError> {
    Err(EngineError::failed(COMING_LATER))
}
