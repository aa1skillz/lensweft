//! Disclosure and one-use authority for an immutable Python run.
use super::*;
use lensweft_editor::WorkflowDocument;
use lensweft_runtime::runtime_v1::{
    self, ConfirmedPython, PythonFailure, PythonHost, PythonInterpreter, PythonMode, PythonNeed,
    RunKey,
};
use std::{collections::HashSet, fmt::Write as _, sync::Arc};

pub(super) const CHANGED: Msg = Msg::Source(
    "The workflow or Python interpreter changed. Start again to review a new run.",
    "Quy trình hoặc trình thông dịch Python đã thay đổi. Hãy chạy lại để xem lượt chạy mới.",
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
    mode: PythonMode,
    key: RunKey,
    needs: Vec<PythonNeed>,
    host: LocalHost,
}

impl Run {
    pub(super) fn new(
        mode: PythonMode,
        key: RunKey,
        needs: Vec<PythonNeed>,
        host: LocalHost,
    ) -> Option<Self> {
        (!needs.is_empty()
            && needs
                .iter()
                .all(|need| &need.interpreter == host.interpreter()))
        .then_some(Self {
            mode,
            key,
            needs,
            host,
        })
    }

    pub(super) fn matches(
        &self,
        mode: &PythonMode,
        key: &RunKey,
        current: Option<&PythonInterpreter>,
    ) -> bool {
        self.mode == *mode && self.key == *key && current == Some(self.host.interpreter())
    }

    /// Only the affirmative answer transfers this value to the run worker.
    pub(super) fn confirmed(self) -> (ConfirmedPython, LocalHost) {
        (
            ConfirmedPython::for_mode(self.key, self.mode, self.needs),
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

pub(super) struct Review {
    key: RunKey,
    mode: PythonMode,
    selected: PythonInterpreter,
    needs: Vec<PythonNeed>,
    title: Msg,
    detail: String,
}

impl Review {
    pub(super) fn new(
        studio: &Studio,
        draft: &Draft,
        key: RunKey,
        mode: PythonMode,
    ) -> Result<Self, Msg> {
        if !studio.python_available() {
            return Err(python_choice::WINDOWS_ONLY);
        }
        let selected = studio
            .python_choice
            .selected
            .clone()
            .filter(|_| !studio.python_choice.busy)
            .ok_or(python_choice::CHOOSE_BASE)?;
        Self::from_draft(draft, key, mode, selected, studio.locale)
    }

    pub(super) fn from_draft(
        draft: &Draft,
        key: RunKey,
        mode: PythonMode,
        selected: PythonInterpreter,
        locale: Locale,
    ) -> Result<Self, Msg> {
        let needs = mode
            .needs(draft.document(), &selected)
            .map_err(|_| BAD_STEP)?;
        if needs.is_empty() {
            return Err(BAD_STEP);
        }
        let detail = details(draft, &mode, &needs, locale);
        Ok(Self {
            key,
            mode,
            selected,
            needs,
            title: Msg::Source("Allow Python to run?", "Cho phép chạy Python?"),
            detail,
        })
    }

    pub(super) fn with_web(mut self, web: &str) -> Self {
        self.title = Msg::Source(
            "Allow Python and web requests?",
            "Cho phép chạy Python và gửi yêu cầu web?",
        );
        self.detail.push_str("\n\n");
        self.detail.push_str(web);
        self
    }

    pub(super) fn ask(
        self,
        studio: &mut Studio,
        w: &mut Window,
        c: &mut Context<Studio>,
        current: impl Fn(&Studio, &Window, &App) -> bool + 'static,
        finish: impl FnOnce(&mut Studio, Result<Option<Run>, Msg>, &mut Window, &mut Context<Studio>)
        + 'static,
    ) {
        let Self {
            key,
            mode,
            selected,
            needs,
            title,
            detail,
        } = self;
        #[cfg(test)]
        let fake = studio.fake_python.clone();
        #[cfg(not(test))]
        let _ = studio;
        let work = c.background_spawn(async move {
            pin(
                selected,
                #[cfg(test)]
                fake,
            )
        });
        c.spawn_in(w, async move |this, cx| {
            let pinned = work.await;
            let prompt = this.update_in(cx, |s, w, c| {
                if !current(s, w, c) {
                    return Err(CHANGED);
                }
                let pinned = pinned.map_err(|failure| {
                    let reason = python_choice::selection_problem(failure);
                    s.python_choice.problem = Some(reason);
                    reason
                })?;
                let run = Run::new(mode.clone(), key.clone(), needs, pinned)
                    .filter(|run| run.matches(&mode, &key, s.python_choice.selected.as_ref()))
                    .ok_or(CHANGED)?;
                let title = s.locale.label(title);
                Ok((
                    run,
                    crate::ui::dialog::confirm_run(s.locale, title, &detail, w, c),
                ))
            });
            let answer = match prompt {
                Ok(Ok((run, answer))) => Ok(answer.await.then_some(run)),
                Ok(Err(reason)) => Err(reason),
                Err(_) => return,
            };
            let _ = this.update_in(cx, |s, w, c| {
                let answer = match answer {
                    Ok(Some(run))
                        if !current(s, w, c)
                            || s.python_choice.busy
                            || !run.matches(&mode, &key, s.python_choice.selected.as_ref()) =>
                    {
                        Err(CHANGED)
                    }
                    other => other,
                };
                finish(s, answer, w, c);
            });
        })
        .detach();
    }
}

fn details(draft: &Draft, mode: &PythonMode, needs: &[PythonNeed], locale: Locale) -> String {
    use runtime_v1::{PYTHON_NOTICE_EN, PYTHON_NOTICE_VI};
    let say = |en, vi| locale.label(Msg::Source(en, vi));
    let mut detail = say(PYTHON_NOTICE_EN, PYTHON_NOTICE_VI).to_owned();
    let scope = match mode {
        PythonMode::Whole => say("Run the whole workflow", "Chạy cả quy trình").to_owned(),
        PythonMode::UpTo(id) | PythonMode::Try(id) => {
            let label = if matches!(mode, PythonMode::Try(_)) {
                say(
                    "Try only this step with sample inputs",
                    "Chỉ chạy thử bước này với dữ liệu mẫu",
                )
            } else {
                say("Run up to this step", "Chạy đến bước này")
            };
            let mut number = 0;
            let title = step_in(draft.document().body(), id, &mut number)
                .map(|node| draft.localized_title(node, locale))
                .unwrap_or(id.as_str());
            format!("{label} · {number}. {}", run_results::readable(title))
        }
    };
    let _ = write!(detail, "\n\n{scope}");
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
        if need.may_run {
            let _ = write!(detail, " · {}", say("may run", "có thể chạy"));
        }
        if matches!(mode, PythonMode::Try(_)) && !need.setting.inputs.is_empty() {
            for (name, data) in
                runtime_v1::python_examples(&need.setting).expect("validated script")
            {
                use lensweft_script::Data;
                let sample = match data {
                    Data::Text(text) | Data::Date(text) => format!("{text:?}"),
                    Data::Json(text) => text,
                    Data::Whole(n) => n.to_string(),
                    Data::YesNo(b) => b.to_string(),
                    Data::List(items) => format!("{items:?}"),
                    Data::Table(table) => {
                        let rows: Vec<Vec<_>> = table
                            .rows
                            .iter()
                            .map(|row| {
                                row.iter()
                                    .map(|cell| match cell {
                                        lensweft_script::Cell::Text(text) => text,
                                        _ => unreachable!("text sample"),
                                    })
                                    .collect()
                            })
                            .collect();
                        serde_json::json!({"columns":table.columns,"rows":rows}).to_string()
                    }
                };
                let _ = write!(detail, "\n{name} ← {sample}");
            }
            continue;
        }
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

pub(super) const UNSAVED: Msg = Msg::Source(
    "Studio could not save this run in the run list.",
    "Studio không thể lưu lượt chạy này vào danh sách lượt chạy.",
);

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
                    return Some(crate::script::python_integer(name, locale));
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
