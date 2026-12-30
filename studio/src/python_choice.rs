//! An interpreter choice belongs to this Studio instance. A workflow carries
//! code and bindings only. Choosing an interpreter never starts it.
use super::*;
use crate::ui::parts::{Button, Density, Parts};
use lensweft_runtime::runtime_v1::{PythonFailure, PythonInterpreter};

#[cfg(windows)]
#[path = "python_choice_windows.rs"]
pub(super) mod windows;

pub(super) const WINDOWS_ONLY: Msg = Msg::Source(
    "Python steps run in Windows Studio.",
    "Bước Python chạy trong Studio trên Windows.",
);

pub(super) const CHOOSE_BASE: Msg = Msg::Source(
    "Choose a base installation of 64-bit CPython 3.11 or later.",
    "Chọn bản cài đặt gốc CPython 64 bit từ phiên bản 3.11 trở lên.",
);

pub(super) fn selection_problem(failure: PythonFailure) -> Msg {
    match failure {
        PythonFailure::VirtualEnvironment => Msg::Source(
            lensweft_script::python::VIRTUAL_ENV_EN,
            lensweft_script::python::VIRTUAL_ENV_VI,
        ),
        PythonFailure::Shortcut => Msg::Source(
            lensweft_script::python::SHORTCUT_EN,
            lensweft_script::python::SHORTCUT_VI,
        ),
        _ => Msg::Source(
            "This Python could not be verified. Choose a base python.exe from a 64-bit CPython 3.11 or later installation.",
            "Không xác minh được Python này. Hãy chọn python.exe gốc từ bản cài đặt CPython 64 bit từ 3.11 trở lên.",
        ),
    }
}

pub(super) fn description(interpreter: &PythonInterpreter) -> String {
    let [major, minor, patch] = interpreter.version;
    let path = run_results::readable(&interpreter.path.display().to_string());
    format!("CPython {major}.{minor}.{patch} · {path}")
}

pub(super) struct Choice {
    pub(super) selected: Option<PythonInterpreter>,
    pub(super) problem: Option<Msg>,
    pub(super) busy: bool,
    focus: FocusHandle,
}

impl Choice {
    pub(super) fn new(cx: &mut Context<Studio>) -> Self {
        Self {
            selected: None,
            problem: None,
            busy: false,
            focus: cx.focus_handle().tab_stop(true),
        }
    }
}

impl Studio {
    pub(super) fn python_available(&self) -> bool {
        #[cfg(test)]
        if self.fake_python.is_some() {
            return true;
        }
        cfg!(windows)
    }

    pub(super) fn python_interpreter_field(
        &self,
        focus: Option<&FocusHandle>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let parts = Parts::new(theme, Density::Compact);
        let label = say(
            "Python interpreter on this computer",
            "Trình thông dịch Python trên máy này",
        );
        let choice = &self.python_choice;
        let detail = match &choice.selected {
            Some(interpreter) => description(interpreter),
            None if self.python_available() => locale.label(CHOOSE_BASE).into(),
            None => locale.label(WINDOWS_ONLY).into(),
        };
        let can_choose = self.python_available() && !choice.busy && self.in_memory.is_none();
        let button = parts
            .button(
                "python-interpreter-choose",
                Button::Secondary,
                say("Choose interpreter…", "Chọn trình thông dịch…"),
                None,
            )
            .debug_selector(|| "python-interpreter-choose".into())
            .track_focus(focus.unwrap_or(&choice.focus));
        div()
            .id("python-interpreter")
            .debug_selector(|| "python-interpreter".into())
            .role(Role::Group)
            .aria_label(label)
            .flex()
            .flex_col()
            .flex_none()
            .items_start()
            .gap_2()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
            .child(parts.note(detail).whitespace_normal())
            .children(choice.problem.map(|problem| {
                let words = locale.label(problem);
                div()
                    .id("python-interpreter-problem")
                    .debug_selector(|| "python-interpreter-problem".into())
                    .role(Role::Status)
                    .aria_label(words)
                    .text_color(rgb(theme.danger))
                    .whitespace_normal()
                    .child(words)
            }))
            .when(can_choose, |group| {
                group.child(in_memory_run::pressed(
                    button,
                    cx,
                    Self::choose_python_interpreter,
                ))
            })
            .when(choice.busy, |group| {
                group.child(parts.note(say("Looking for Python…", "Đang tìm Python…")))
            })
    }

    #[cfg(not(windows))]
    fn choose_python_interpreter(&mut self, _: &mut Window, _: &mut Context<Self>) {}

    #[cfg(windows)]
    fn choose_python_interpreter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use std::fmt::Write as _;

        if self.python_choice.busy || self.in_memory.is_some() || !window.is_window_active() {
            return;
        }
        self.python_choice.busy = true;
        cx.notify();
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let found = executor.spawn(async { windows::installed() }).await;
            let answer = this.update_in(cx, |studio, window, cx| {
                let locale = studio.locale;
                let say = |en, vi| locale.label(Msg::Source(en, vi));
                let mut labels = vec![
                    PromptButton::cancel(locale.label(Msg::Cancel)),
                    PromptButton::new(say("Browse…", "Chọn tệp…")),
                ];
                let mut detail = locale.label(CHOOSE_BASE).to_owned();
                for (at, interpreter) in found.iter().enumerate() {
                    let number = at + 1;
                    let _ = write!(detail, "\n\n{number}. {}", description(interpreter));
                    let [major, minor, patch] = interpreter.version;
                    labels.push(PromptButton::new(format!(
                        "{number}. {major}.{minor}.{patch}"
                    )));
                }
                window.prompt(
                    PromptLevel::Info,
                    say("Choose Python", "Chọn Python"),
                    Some(&detail),
                    &labels,
                    cx,
                )
            });
            let answer = match answer {
                Ok(answer) => answer.await.ok(),
                Err(_) => return,
            };
            let selected = match answer {
                Some(1) => {
                    let file = this.update_in(cx, |studio, window, cx| {
                        cx.stop_active_drag(window);
                        cx.prompt_for_paths(PathPromptOptions {
                            files: true,
                            directories: false,
                            multiple: false,
                            prompt: Some(
                                studio
                                    .locale
                                    .label(Msg::Source(
                                        "Choose a base python.exe",
                                        "Chọn python.exe gốc",
                                    ))
                                    .into(),
                            ),
                        })
                    });
                    match file {
                        Ok(file) => match file.await {
                            Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                                Some(path) => Some(
                                    executor.spawn(async move { windows::inspect(path) }).await,
                                ),
                                None => None,
                            },
                            Ok(Ok(None)) => None,
                            _ => Some(Err(PythonFailure::Refused)),
                        },
                        Err(_) => return,
                    }
                }
                Some(index) if index >= 2 => found.into_iter().nth(index - 2).map(Ok),
                _ => None,
            };
            let _ = this.update_in(cx, |studio, _, cx| {
                let choice = &mut studio.python_choice;
                choice.busy = false;
                match selected {
                    Some(Ok(interpreter)) => {
                        choice.selected = Some(interpreter);
                        choice.problem = None;
                    }
                    Some(Err(failure)) => {
                        choice.selected = None;
                        choice.problem = Some(selection_problem(failure));
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
}
