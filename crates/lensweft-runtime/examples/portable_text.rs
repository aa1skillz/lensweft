//! No paths, files, native actions or unmasked external output. See README.
use lensweft_editor::{workflow::MAX_WORKFLOW_BYTES, Id, Input};
use lensweft_runtime::{
    portable_text::{check_bindings, execute, BindingIssue, Error, Request, MAX_TEXT_BYTES},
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

fn request<'a>(
    workflow: &'a [u8],
    inputs: &'a HashMap<Id, Input>,
    control: &'a WaitControl,
    deadline: Deadline,
) -> Request<'a> {
    Request {
        workflow,
        revision_hash: Sha256::digest(workflow).into(),
        inputs,
        control,
        deadline,
    }
}

fn run(request: Request<'_>) -> Result<Bound<String>, &'static str> {
    let mut slot = None;
    execute(request, &mut slot)
        .map_err(|_| "Portable Text step refused; check schema, action, bindings and limits.")?;
    slot.ok_or("No output")
}

fn check(request: Request<'_>) -> Result<(), &'static str> {
    if let Err(error) = check_bindings(request) {
        // Only fixed keys from the supported descriptor; no draft text or IDs.
        if error.issues.is_empty() {
            return Err(match error.reason {
                Error::Unsupported => "Expected one root Text step: trim, replace or sanitize_filename v1.",
                Error::InvalidBinding => "Expected an editable v1 workflow. Check exact actions, required keys, types and scopes.",
                _ => "Portable Text check unavailable.",
            });
        }
        for issue in error.issues {
            match issue {
                BindingIssue::Missing(key) => {
                    eprintln!("{key}: requires a host Text input. Stdin provides none.")
                }
                BindingIssue::NotText(key) => eprintln!("{key}: expected Text."),
                BindingIssue::TooLarge(key) => {
                    eprintln!("{key}: exceeds {MAX_TEXT_BYTES} UTF-8 bytes.")
                }
                BindingIssue::EmptyPattern => {
                    eprintln!("from: Find cannot be empty. A space is valid.")
                }
                BindingIssue::UnexpectedInput => eprintln!("Remove unreferenced host inputs."),
            }
        }
        return Err("Portable Text: unresolved bindings. No step executed.");
    }
    println!("Portable Text: bindings checked. No step executed; result limits not checked.");
    Ok(())
}

fn preview() -> Result<(), &'static str> {
    let mut args = env::args_os().skip(1);
    let deadline = || Deadline::after(Duration::from_secs(5)).expect("fixed preview budget");
    let control = StopSignal::default().control();
    match (args.next(), args.next()) {
        (None, None) => {
            let end = deadline();
            let trimmed = run(request(
                include_bytes!("text/trim.lwflow"),
                &HashMap::new(),
                &control,
                end,
            ))?;
            let inputs = HashMap::from([(trimmed.destination, Input::Text(trimmed.value))]);
            let code = run(request(
                include_bytes!("text/replace.lwflow"),
                &inputs,
                &control,
                end,
            ))?;
            if code.destination.as_str() != "code" || code.value != "Đơn-2026-08" {
                return Err("Unexpected synthetic sample result");
            }
            println!("Portable Text sample: {}", code.value);
        }
        (Some(arg), None) if arg == "--stdin" || arg == "--check" => {
            let mut bytes = Vec::new();
            io::stdin()
                .lock()
                .take(MAX_WORKFLOW_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| "Cannot read the workflow")?;
            if bytes.len() > MAX_WORKFLOW_BYTES {
                return Err("Workflow too large");
            }
            let inputs = HashMap::new();
            let step = request(&bytes, &inputs, &control, deadline());
            if arg == "--check" {
                return check(step);
            }
            run(step)?;
            println!("Portable Text: complete (one Text result, masked)");
        }
        _ => return Err("Usage: portable_text [--stdin | --check]"),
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
