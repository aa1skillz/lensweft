//! Disclosure and one-use authority for an immutable Python run.
use super::*;
use lensweft_editor::WorkflowDocument;
use lensweft_runtime::runtime_v1::{
    self, ConfirmedPython, PythonFailure, PythonHost, PythonInterpreter, PythonNeed, RunKey,
};
use std::{collections::HashSet, fmt::Write as _, sync::Arc};

pub(super) const CHANGED: Msg = Msg::Source(
    "The workflow or Python interpreter changed. Start again to review a new run.",
    "Quy trình hoặc trình thông dịch Python đã thay đổi. Hãy chạy lại để xem lượt chạy mới.",
);
pub(super) const PARTIAL: Msg = Msg::Source(
    "To run these Python steps, use Run for the whole workflow.",
    "Để chạy các bước Python này, hãy dùng lệnh Chạy cho cả quy trình.",
);
pub(super) const BAD_STEP: Msg = Msg::Source(
    "Review the code and bindings in the Python step before running.",
    "Hãy kiểm tra mã và liên kết dữ liệu của bước Python trước khi chạy.",
);

pub(super) type LocalHost = Arc<dyn PythonHost + Send + Sync>;

/// Used only to decide whether the Studio run needs Python setup. The engine
/// enumerates and validates every occurrence to build the actual consent list.
pub(super) fn contains(document: &WorkflowDocument) -> bool {
    let mut seen = HashSet::new();
    let mut pending: Vec<_> = document.body().iter().collect();
    while let Some(node) = pending.pop() {
        match node {
            Node::Action { action, .. }
                if runtime_v1::needs_python(action.id(), action.version()) =>
            {
                return true;
            }
            Node::Call { subflow, .. } if seen.insert(subflow) => {
                if let Some(subflow) = document.subflow(subflow) {
                    pending.extend(subflow.document.body());
                }
            }
            _ => pending.extend(node.arms().flat_map(|(_, arm)| arm)),
        }
    }
    false
}

pub(super) struct Run {
    key: RunKey,
    needs: Vec<PythonNeed>,
    host: LocalHost,
}

impl Run {
    pub(super) fn new(key: RunKey, needs: Vec<PythonNeed>, host: LocalHost) -> Option<Self> {
        (!needs.is_empty()
            && needs
                .iter()
                .all(|need| &need.interpreter == host.interpreter()))
        .then_some(Self { key, needs, host })
    }

    pub(super) fn matches(&self, key: &RunKey, current: Option<&PythonInterpreter>) -> bool {
        self.key == *key && current == Some(self.host.interpreter())
    }

    /// Only the affirmative answer transfers this value to the run worker.
    pub(super) fn confirmed(self) -> (ConfirmedPython, LocalHost) {
        (
            ConfirmedPython::after_consent(self.key, self.needs),
            self.host,
        )
    }
}

pub(super) fn pin(
    selected: PythonInterpreter,
    #[cfg(test)] fake: Option<LocalHost>,
) -> Result<LocalHost, PythonFailure> {
    #[cfg(test)]
    if let Some(fake) = fake {
        return if fake.interpreter() == &selected {
            Ok(fake)
        } else {
            Err(PythonFailure::Refused)
        };
    }
    #[cfg(windows)]
    {
        let pinned = python_choice::windows::pin(selected.path.clone())?;
        if pinned.interpreter() == &selected {
            return Ok(Arc::new(pinned));
        }
    }
    #[cfg(not(windows))]
    let _ = selected;
    Err(PythonFailure::Refused)
}

pub(super) fn details(draft: &Draft, needs: &[PythonNeed], locale: Locale) -> String {
    use runtime_v1::{PYTHON_NOTICE_EN, PYTHON_NOTICE_VI};
    let say = |en, vi| locale.label(Msg::Source(en, vi));
    let mut detail = say(PYTHON_NOTICE_EN, PYTHON_NOTICE_VI).to_owned();
    if let Some(first) = needs.first() {
        let _ = write!(
            detail,
            "\n\n{}",
            python_choice::description(&first.interpreter)
        );
        if let Some(folder) = first.interpreter.path.parent() {
            let label = say("Installation folder", "Thư mục cài đặt");
            let folder = run_results::readable(&folder.display().to_string());
            let _ = write!(detail, "\n\n{label}\n{folder}");
        }
    }
    detail.push_str("\n\n");
    detail.push_str(say(
        "Allow Python for this run only. A step in a loop may run more than once.",
        "Chỉ cho phép Python trong lượt chạy này. Bước trong vòng lặp có thể chạy nhiều lần.",
    ));
    for need in needs {
        let (step, document) = step_path(draft, need, locale);
        let _ = write!(detail, "\n\n{step}");
        if need.setting.inputs.is_empty() {
            let _ = write!(
                detail,
                "\n{}",
                say("No workflow data", "Không có dữ liệu quy trình")
            );
        }
        for input in &need.setting.inputs {
            let variable = document
                .variables()
                .iter()
                .find(|var| var.id == input.variable);
            let source = variable.map_or(input.variable.as_str(), |var| var.name.as_str());
            let kind = table_form::script_kind_words(input.ty, locale);
            let source = run_results::readable(source);
            let _ = write!(detail, "\n{} ← {source} ({kind})", input.name);
        }
    }
    detail
}

fn step_path<'a>(
    draft: &'a Draft,
    need: &PythonNeed,
    locale: Locale,
) -> (String, &'a WorkflowDocument) {
    let mut document = draft.document();
    let mut path = Vec::new();
    for id in need.calls.iter().chain([&need.node]) {
        let mut number = 0;
        let Some(node) = step_in(document.body(), id, &mut number) else {
            path.push(id.as_str().to_owned());
            break;
        };
        if let Node::Call { subflow, .. } = node
            && let Some(called) = draft.document().subflow(subflow)
        {
            path.push(format!("{number}. {}", run_results::readable(&called.name)));
            document = &called.document;
        } else {
            let title = if need.calls.is_empty() {
                draft.localized_title(node, locale)
            } else {
                locale.label(Msg::Source("Python script", "Mã Python"))
            };
            path.push(format!("{number}. {}", run_results::readable(title)));
        }
    }
    (path.join(" / "), document)
}

fn step_in<'a>(nodes: &'a [Node], target: &Id, number: &mut usize) -> Option<&'a Node> {
    for node in nodes {
        *number += 1;
        if node.id() == target {
            return Some(node);
        }
        if let Some(found) = node
            .arms()
            .find_map(|(_, arm)| step_in(arm, target, number))
        {
            return Some(found);
        }
    }
    None
}

pub(super) const UNCERTAIN: Msg = Msg::Source(
    "Studio could not verify the Python run’s outcome. Check any files, network requests or programs it may have affected before deciding whether to run again.",
    "Studio không thể xác minh kết quả chạy Python. Hãy kiểm tra tệp, yêu cầu mạng hoặc chương trình có thể đã bị tác động trước khi quyết định chạy lại.",
);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    Failure(PythonFailure),
    ScriptError,
}

impl Outcome {
    pub(super) fn uncertain(self) -> bool {
        self == Self::Failure(PythonFailure::Uncertain)
    }

    pub(super) fn detail(
        self,
        problem: Option<&lensweft_script::Problem>,
        locale: Locale,
    ) -> Option<String> {
        use lensweft_script::Problem;
        let label = match self {
            Self::Failure(PythonFailure::Uncertain) => UNCERTAIN,
            Self::Failure(failure) => python_choice::selection_problem(failure),
            Self::ScriptError => match problem? {
                Problem::InexactNumber(name) => {
                    let name = run_results::readable(name);
                    return Some(match locale {
                        Locale::En => format!(
                            "The number in \"{name}\" exceeds the exact integer range Studio can send to Python. Use text for it."
                        ),
                        Locale::Vi => format!(
                            "Số trong \"{name}\" vượt phạm vi số nguyên Studio có thể gửi chính xác sang Python. Hãy dùng văn bản cho số này."
                        ),
                    });
                }
                Problem::TimeLimit => Msg::Source(
                    "Python reached its time limit before starting.",
                    "Python đã hết thời gian cho phép trước khi bắt đầu.",
                ),
                Problem::NoResults => Msg::Source(
                    "The code did not give any outputs. Assign a dictionary to output with the declared names.",
                    "Code chưa tạo đầu ra. Hãy gán một từ điển cho output với các tên đã khai báo.",
                ),
                Problem::MissingColumn { .. } | Problem::UnknownColumn { .. } => Msg::Source(
                    "The Python table’s columns differ from the declared columns. Check the column names in the code and in Properties.",
                    "Các cột trong bảng Python khác với cột đã khai báo. Hãy kiểm tra tên cột trong code và Thuộc tính.",
                ),
                other => return Some(crate::script::words(other, locale)),
            },
        };
        Some(locale.label(label).to_owned())
    }
}

pub(super) fn outcome(
    draft: Option<&Draft>,
    report: &runtime_v1::RunReport,
    failure: Option<PythonFailure>,
) -> Option<Outcome> {
    if let Some(failure) = failure {
        return Some(Outcome::Failure(failure));
    }
    report.script_problem.as_ref()?;
    let failed = &report.events.last()?.node;
    subflow_steps::reached(draft?)
        .into_iter()
        .any(|node| {
            matches!(node, Node::Action { id, action } if id == failed
                && runtime_v1::needs_python(action.id(), action.version()))
        })
        .then_some(Outcome::ScriptError)
}
