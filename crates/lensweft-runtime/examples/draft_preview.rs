//! Masked simulation of a supplied draft, optionally asking how to reach a step.
//! Reads workflow bytes from stdin only. No save path, run authority or external Log.
#[path = "draft_preview/engine.rs"]
mod engine;

use engine::preview;
use lensweft_wait::StopSignal;
use std::{
    env,
    io::{self, Write},
    process::ExitCode,
};

const USAGE: &str = "Usage: draft_preview [--reach NODE_NUMBER] < draft.lwflow";

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    let target = match (args.next(), args.next(), args.next()) {
        (None, None, None) => Ok(None),
        (Some(flag), Some(value), None) if flag == "--reach" => value
            .to_str()
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|&n| n > 0)
            .map(Some)
            .ok_or(USAGE),
        _ => Err(USAGE),
    };
    match target.and_then(|target| preview(io::stdin().lock(), target, &StopSignal::default())) {
        Ok(report) if writeln!(io::stdout().lock(), "{report}").is_ok() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(reason) => {
            eprintln!("Simulation unavailable: {reason}");
            ExitCode::FAILURE
        }
    }
}
