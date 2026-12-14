//! No paths, files, native actions or unmasked external output. See README.
use lensweft_editor::{workflow::MAX_WORKFLOW_BYTES, Id, Input};
use lensweft_runtime::{
    portable_text::{execute, Request},
    Bound,
};
use lensweft_wait::{Deadline, StopSignal, WaitControl};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    env,
    io::{self, Read},
    process::ExitCode,
    time::Duration,
};

fn run(
    workflow: &[u8],
    inputs: &HashMap<Id, Input>,
    control: &WaitControl,
    deadline: Deadline,
) -> Result<Bound<String>, &'static str> {
    let mut slot = None;
    execute(
        Request {
            workflow,
            revision_hash: Sha256::digest(workflow).into(),
            inputs,
            control,
            deadline,
        },
        &mut slot,
    )
    .map_err(|_| "Portable Text step refused; check schema, action, bindings and limits.")?;
    slot.ok_or("No output")
}

fn preview() -> Result<(), &'static str> {
    let mut args = env::args_os().skip(1);
    let deadline = || Deadline::after(Duration::from_secs(5)).expect("fixed preview budget");
    let control = StopSignal::default().control();
    match (args.next(), args.next()) {
        (None, None) => {
            let end = deadline();
            let trimmed = run(
                include_bytes!("text/trim.lwflow"),
                &HashMap::new(),
                &control,
                end,
            )?;
            let inputs = HashMap::from([(trimmed.destination, Input::Text(trimmed.value))]);
            let code = run(
                include_bytes!("text/replace.lwflow"),
                &inputs,
                &control,
                end,
            )?;
            if code.destination.as_str() != "code" || code.value != "Đơn-2026-08" {
                return Err("Unexpected synthetic sample result");
            }
            println!("Portable Text sample: {}", code.value);
        }
        (Some(arg), None) if arg == "--stdin" => {
            let mut bytes = Vec::new();
            io::stdin()
                .lock()
                .take(MAX_WORKFLOW_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| "Cannot read the workflow")?;
            if bytes.len() > MAX_WORKFLOW_BYTES {
                return Err("Workflow too large");
            }
            run(&bytes, &HashMap::new(), &control, deadline())?;
            println!("Portable Text: complete (one Text result, masked)");
        }
        _ => return Err("Usage: portable_text [--stdin]"),
    }
    Ok(())
}

fn main() -> ExitCode {
    if let Err(error) = preview() {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
