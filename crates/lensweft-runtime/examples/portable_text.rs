//! No paths, files, native actions or unmasked external output. See README.
use lensweft_editor::{workflow::MAX_WORKFLOW_BYTES, Id, Input};
use lensweft_runtime::{
    portable_text::{
        check_bindings, check_replace_result, execute, BindingIssue, Error, ReplaceCheckError,
        Request, MAX_TEXT_BYTES,
    },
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

#[derive(Clone, Copy)]
enum Locale {
    En,
    Vi,
}

impl Locale {
    fn message(self, en: &'static str, vi: &'static str) -> &'static str {
        match self {
            Self::En => en,
            Self::Vi => vi,
        }
    }
}

fn show_issues(issues: Vec<BindingIssue>, locale: Locale) {
    // Fixed keys from the supported descriptor only; never echo draft text or IDs.
    for issue in issues {
        match issue {
            BindingIssue::Missing(key) => eprintln!(
                "{key}: {}",
                locale.message(
                    "requires a host Text input. Stdin provides none.",
                    "cần đầu vào Text từ chương trình gọi. Stdin không cung cấp đầu vào này."
                )
            ),
            BindingIssue::NotText(key) => {
                eprintln!(
                    "{key}: {}",
                    locale.message("expected Text.", "cần kiểu Text.")
                )
            }
            BindingIssue::TooLarge(key) => match locale {
                Locale::En => eprintln!("{key}: exceeds {MAX_TEXT_BYTES} UTF-8 bytes."),
                Locale::Vi => eprintln!("{key}: vượt quá {MAX_TEXT_BYTES} byte UTF-8."),
            },
            BindingIssue::EmptyPattern => eprintln!(
                "from: {}",
                locale.message(
                    "Find cannot be empty. A space is valid.",
                    "Tìm không được để trống. Một dấu cách vẫn hợp lệ."
                )
            ),
            BindingIssue::UnexpectedInput => eprintln!(
                "{}",
                locale.message(
                    "Remove unreferenced host inputs.",
                    "Bỏ các đầu vào không được tham chiếu."
                )
            ),
        }
    }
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
        show_issues(error.issues, Locale::En);
        return Err("Portable Text: unresolved bindings. No step executed.");
    }
    println!("Portable Text: bindings checked. No step executed; result limits not checked.");
    Ok(())
}

fn check_replacement(request: Request<'_>, locale: Locale) -> Result<(), &'static str> {
    match check_replace_result(request) {
        Ok(()) => {
            println!(
                "{}",
                locale.message(
                    "Portable Replace: result limit checked. No step executed.",
                    "Replace: đã kiểm tra giới hạn kết quả. Chưa chạy bước nào."
                )
            );
            Ok(())
        }
        Err(ReplaceCheckError::ResultLimit) => Err(locale.message(
            "Portable Replace: result exceeds 8192 UTF-8 bytes. Reduce the replacement expansion.",
            "Replace: kết quả vượt quá 8192 byte UTF-8. Hãy giảm độ dài sau khi thay thế.",
        )),
        Err(ReplaceCheckError::Preflight(error)) if !error.issues.is_empty() => {
            show_issues(error.issues, locale);
            Err(locale.message(
                "Portable Replace: unresolved bindings. No step executed.",
                "Replace: liên kết chưa hợp lệ. Chưa chạy bước nào.",
            ))
        }
        Err(ReplaceCheckError::Preflight(error)) => Err(match error.reason {
            Error::Unsupported => locale.message(
                "Portable Replace result check expects exactly one root text.replace@1 step.",
                "Kiểm tra kết quả Replace cần đúng một bước text.replace@1 ở cấp gốc.",
            ),
            Error::InvalidBinding => locale.message(
                "Expected an editable v1 workflow. Check required keys, types and scopes.",
                "Cần workflow v1 có thể chỉnh sửa. Hãy kiểm tra khóa bắt buộc, kiểu và phạm vi.",
            ),
            _ => locale.message(
                "Portable Replace result check unavailable.",
                "Không thể kiểm tra giới hạn kết quả Replace.",
            ),
        }),
    }
}

fn read_workflow(locale: Locale) -> Result<Vec<u8>, &'static str> {
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take(MAX_WORKFLOW_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| locale.message("Cannot read the workflow", "Không đọc được workflow"))?;
    if bytes.len() > MAX_WORKFLOW_BYTES {
        return Err(locale.message(
            "Workflow too large",
            "Workflow vượt quá giới hạn kích thước",
        ));
    }
    Ok(bytes)
}

const USAGE: &str =
    "Usage: portable_text [--stdin | --check | --check-replace-result [--locale en|vi]]";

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
            let bytes = read_workflow(Locale::En)?;
            let inputs = HashMap::new();
            let step = request(&bytes, &inputs, &control, deadline());
            if arg == "--check" {
                return check(step);
            }
            run(step)?;
            println!("Portable Text: complete (one Text result, masked)");
        }
        (Some(arg), option) if arg == "--check-replace-result" => {
            let locale = match option.as_deref() {
                None => Locale::En,
                Some(flag) if flag == "--locale" => match (args.next(), args.next()) {
                    (Some(lang), None) if lang == "en" => Locale::En,
                    (Some(lang), None) if lang == "vi" => Locale::Vi,
                    _ => return Err(USAGE),
                },
                _ => return Err(USAGE),
            };
            let bytes = read_workflow(locale)?;
            return check_replacement(
                request(&bytes, &HashMap::new(), &control, deadline()),
                locale,
            );
        }
        _ => return Err(USAGE),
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
