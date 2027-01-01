//! Mounted Studio coverage with a synthetic, in-process Python host.
use super::*;
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use in_memory_run::{ExecutionStatus, Reach};
use lensweft_editor::{
    Bindings, EditorSession, Input, Scalar, Scope, Variable, WorkflowDocument,
    script::{Given, PYTHON_STEP, Returned, ScriptSetting},
    workflow::WorkflowDraft,
};
use lensweft_runtime::runtime_v1::{
    Failure, PYTHON_NOTICE_EN, PYTHON_NOTICE_VI, PythonDispatch, PythonFailure, PythonHost,
    PythonInterpreter, Terminal, Value,
};
use lensweft_script::{Data, Problem, Report};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const PYTHON: &str = "/example/Python313/python.exe";
const CODE: &str = "print(input['item'])\noutput = {'count': len(input['item'])}\n";

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn script_setting(code: &str) -> ScriptSetting {
    ScriptSetting {
        code: code.into(),
        inputs: vec![Given {
            name: "item".into(),
            variable: id("item_name"),
            ty: Scalar::Text,
        }],
        results: vec![Returned {
            name: "count".into(),
            ty: Scalar::Integer,
            columns: vec![],
        }],
        seconds: 10,
    }
}

fn script_action(script: ScriptSetting) -> Action {
    Action::catalog(
        PYTHON_STEP.0,
        PYTHON_STEP.1,
        Bindings {
            inputs: [("script".into(), Input::Json(script.setting().unwrap()))].into(),
            outputs: [("count".into(), id("character_count"))].into(),
        },
    )
    .unwrap()
}

fn fixture() -> Draft {
    fixture_with_script(script_setting(CODE), Scalar::Integer)
}

fn fixture_with_script(script: ScriptSetting, output: Scalar) -> Draft {
    let workflow = WorkflowDocument::with_variables(
        id("workshop_labels"),
        0,
        vec![
            Node::Action {
                id: id("trim"),
                action: Action::catalog(
                    "text.trim",
                    1,
                    Bindings {
                        inputs: [("text".into(), Input::Text("  Paper  ".into()))].into(),
                        outputs: [("text".into(), id("item_name"))].into(),
                    },
                )
                .unwrap(),
            },
            Node::Action {
                id: id("count"),
                action: script_action(script),
            },
        ],
        vec![
            Variable {
                id: id("item_name"),
                name: "Item name".into(),
                ty: Scalar::Text,
                scope: Scope::Local,
            },
            Variable {
                id: id("character_count"),
                name: "Character count".into(),
                ty: output,
                scope: Scope::Output,
            },
        ],
    )
    .unwrap();
    let mut draft = Draft::new(WorkflowDraft::new(
        "Workshop labels",
        EditorSession::new(workflow),
    ));
    draft.view = View::Steps;
    draft.selected = Some(id("count"));
    draft
}

#[derive(Clone, Copy)]
enum Answer {
    Success,
    Table,
    Stop,
    LineError,
    Shortcut,
    Uncertain,
    Crash,
}

struct Started {
    interpreter: PythonInterpreter,
    code: String,
    inputs: Vec<(String, Data)>,
    seconds: u64,
    generation: u64,
}

struct Fake {
    interpreter: PythonInterpreter,
    answer: Answer,
    started: Mutex<Vec<Started>>,
    release: Mutex<()>,
}

impl Fake {
    fn new(answer: Answer) -> Arc<Self> {
        Arc::new(Self {
            interpreter: PythonInterpreter {
                path: PYTHON.into(),
                version: [3, 13, 7],
                file_id: [7; 24],
            },
            answer,
            started: Mutex::default(),
            release: Mutex::default(),
        })
    }
}

impl PythonHost for Fake {
    fn interpreter(&self) -> &PythonInterpreter {
        &self.interpreter
    }

    fn execute(
        &self,
        request: PythonDispatch<'_>,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Report, PythonFailure> {
        assert_eq!(request.node, &id("count"));
        assert!(request.calls.is_empty());
        self.started.lock().unwrap().push(Started {
            interpreter: request.interpreter.clone(),
            code: request.script.code.clone(),
            inputs: request.script.inputs.clone(),
            seconds: request.script.time.as_secs(),
            generation: request.run.generation,
        });
        let _release = self.release.lock().unwrap();
        let outcome = match self.answer {
            Answer::Success => Ok(vec![Data::Whole(5)]),
            Answer::Table => {
                let column = match request.script.inputs.as_slice() {
                    [(_, Data::Text(text))] if text == "Sample" => "example",
                    [(_, Data::Text(text))] if text == "Paper" => "sku",
                    _ => panic!("unexpected input to the table fixture"),
                };
                Ok(vec![Data::Table(lensweft_script::Table {
                    columns: vec![column.into()],
                    rows: vec![vec![lensweft_script::Cell::Text("P-24".into())]],
                })])
            }

            Answer::Stop => {
                let limit = Instant::now() + Duration::from_secs(5);
                while !stopped() {
                    if Instant::now() >= limit {
                        return Err(PythonFailure::Uncertain);
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(Problem::Stopped)
            }
            Answer::LineError => Err(Problem::Threw {
                message: "ValueError: sample label".into(),
                line: Some(2),
            }),
            Answer::Shortcut => return Err(PythonFailure::Shortcut),
            Answer::Crash => panic!("worker disconnected"),
            Answer::Uncertain => return Err(PythonFailure::Uncertain),
        };
        Ok(Report {
            logs: vec!["Paper".into()],
            logs_cut: false,
            outcome,
        })
    }
}

fn init(cx: &mut App) {
    crate::ui::init_studio_kit(cx);
    crate::ui::prompt::install(cx);
    bind_keys(cx);
    crate::input::bind_keys(cx);
}

fn configure(
    studio: &mut Studio,
    host: &Arc<Fake>,
    locale: Locale,
    dark: bool,
    w: &mut Window,
    cx: &mut Context<Studio>,
) {
    studio.locale = locale;
    studio.apply_theme(dark, cx);
    studio.replace_document(Document::Editable(Box::new(fixture())), "", w, cx);
    studio.fake_python = Some(host.clone());
    studio.python_choice.selected = Some(host.interpreter.clone());
    w.activate_window();
    w.focus(&studio.focus, cx);
    cx.notify();
}

fn mounted(app: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(init);
    let (studio, test) = app.add_window_view(|w, cx| Studio::with_preferences(w, cx, Err(())));
    test.simulate_resize(size(px(1440.), px(900.)));
    test.simulate_accessibility_activation();
    (studio, test)
}

fn draw(test: &mut VisualTestContext) {
    test.run_until_parked();
    test.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });
}

fn wait_for(test: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let limit = Instant::now() + Duration::from_secs(5);
    loop {
        test.executor().advance_clock(Duration::from_millis(20));
        draw(test);
        if done(test) {
            return;
        }
        assert!(
            Instant::now() < limit,
            "Python run did not reach its expected state"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn prompt(test: &mut VisualTestContext) {
    test.simulate_keystrokes("ctrl-f5");
    draw(test);
    assert!(test.debug_bounds("prompt-card").is_some());
}

fn result(test: &mut VisualTestContext) {
    wait_for(test, |test| {
        test.debug_bounds("run-results-status").is_some()
    });
}

#[gpui::test]
fn python_studio_consent_matches_dispatch_and_is_never_saved(app: &mut TestAppContext) {
    let (studio, test) = mounted(app);
    for (locale, dark, warning) in [
        (Locale::En, false, PYTHON_NOTICE_EN),
        (Locale::Vi, true, PYTHON_NOTICE_VI),
    ] {
        let host = Fake::new(Answer::Success);
        studio.update_in(test, |s, w, cx| {
            configure(s, &host, locale, dark, w, cx);
            s.refresh_check(w, cx);
        });
        draw(test);
        let before = studio.read_with(test, |s, _| s.document.editable().unwrap().workflow_bytes());
        assert!(host.started.lock().unwrap().is_empty());

        prompt(test);
        test.update(|w, _| {
            let tree = w.debug_a11y_tree_json().unwrap();
            let folder_label = locale.label(Msg::Source("Installation folder", "Thư mục cài đặt"));
            let folder = format!("{folder_label}\\n/example/Python313");
            for text in [
                PYTHON,
                "CPython 3.13.7",
                "item ← Item name",
                warning,
                &folder,
            ] {
                assert!(tree.contains(text), "missing consent text {text}");
            }
        });
        assert!(host.started.lock().unwrap().is_empty());
        test.simulate_keystrokes("enter");
        draw(test);
        assert!(test.debug_bounds("prompt-card").is_none());
        assert!(host.started.lock().unwrap().is_empty());
        studio.read_with(test, |s, _| assert!(s.last_report().is_none()));

        prompt(test);
        crate::ui::prompt::arm_for_test(test);
        test.simulate_keystrokes("tab enter");
        result(test);
        {
            let calls = host.started.lock().unwrap();
            assert_eq!(calls.len(), 1);
            let call = &calls[0];
            assert!(call.interpreter == host.interpreter);
            assert_eq!(call.code, CODE);
            assert_eq!(call.inputs, [("item".into(), Data::Text("Paper".into()))]);
            assert_eq!(call.seconds, 10);
            assert!(call.generation > 0);
        }
        studio.read_with(test, |s, _| {
            let report = s.last_report().unwrap();
            assert_eq!(report.terminal, Terminal::Succeeded);
            assert_eq!(report.log.entries.len(), 1);
            assert_eq!(report.log.entries[0].text, "Paper");
            assert!(matches!(
                report.outputs.as_slice(),
                [(name, Value::Integer(5))] if name == &id("character_count")
            ));
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
            assert!(!String::from_utf8_lossy(&before).contains(PYTHON));
        });

        test.simulate_keystrokes("escape");
        studio.update_in(test, |s, w, cx| {
            let reopened = predicate_test::fresh_document(&before);
            s.replace_document(reopened, "", w, cx);
        });
        draw(test);
        prompt(test);
        assert_eq!(host.started.lock().unwrap().len(), 1);
        test.simulate_keystrokes("enter");
        draw(test);
    }
}

#[gpui::test]
fn python_studio_rejects_stale_workflow_and_interpreter(app: &mut TestAppContext) {
    let (studio, test) = mounted(app);
    let host = Fake::new(Answer::Success);
    for edit_workflow in [true, false] {
        studio.update_in(test, |s, w, cx| {
            configure(s, &host, Locale::En, false, w, cx)
        });
        draw(test);
        prompt(test);
        studio.update_in(test, |s, _, _| {
            if edit_workflow {
                let draft = s.document.editable_mut().unwrap();
                let target = draft.binding_target().unwrap();
                let Action::Catalog(action) =
                    script_action(script_setting("output = {'count': 1}"))
                else {
                    unreachable!();
                };
                assert!(
                    draft
                        .set_saved_step(&target, lensweft_editor::Binding::Catalog(action))
                        .unwrap()
                );
            } else {
                s.python_choice.selected.as_mut().unwrap().file_id = [8; 24];
            }
        });
        crate::ui::prompt::arm_for_test(test);
        test.simulate_keystrokes("tab enter");
        draw(test);
        assert!(host.started.lock().unwrap().is_empty());
        studio.read_with(test, |s, _| assert!(s.last_report().is_none()));
    }

    studio.update_in(test, |s, w, cx| {
        configure(s, &host, Locale::En, false, w, cx);
        s.run_as(Reach::UpTo(id("count")), None, w, cx);
    });
    draw(test);
    assert!(test.debug_bounds("prompt-card").is_some());
    test.update(|w, _| {
        assert!(
            w.debug_a11y_tree_json()
                .unwrap()
                .contains("Run up to this step")
        )
    });
    assert!(host.started.lock().unwrap().is_empty());
    crate::ui::prompt::arm_for_test(test);
    test.simulate_keystrokes("tab enter");
    result(test);
    assert_eq!(host.started.lock().unwrap().len(), 1);
}

#[gpui::test]
fn python_studio_stop_line_error_and_uncertain_have_distinct_results(app: &mut TestAppContext) {
    let (studio, test) = mounted(app);
    for answer in [Answer::Stop, Answer::LineError, Answer::Uncertain] {
        let host = Fake::new(answer);
        studio.update_in(test, |s, w, cx| {
            configure(s, &host, Locale::En, false, w, cx)
        });
        draw(test);
        prompt(test);
        crate::ui::prompt::arm_for_test(test);
        test.simulate_keystrokes("tab enter");
        if matches!(answer, Answer::Stop) {
            wait_for(test, |_| !host.started.lock().unwrap().is_empty());
            let stop = test.debug_bounds("runtime-v1-toolbar-stop").unwrap();
            test.simulate_click(stop.center(), Modifiers::default());
        }
        result(test);
        test.update(|w, cx| {
            let s = studio.read(cx);
            let report = s.last_report().unwrap();
            assert!(report.outputs.is_empty());
            match answer {
                Answer::Stop => assert_eq!(report.terminal, Terminal::Stopped),
                Answer::LineError => {
                    assert_eq!(report.terminal, Terminal::Failed(Failure::Script));
                    assert_eq!(report.log.entries[0].text, "Paper");
                    let tree = w.debug_a11y_tree_json().unwrap();
                    assert!(tree.contains("Line 2") && tree.contains("sample label"));
                }
                Answer::Uncertain => {
                    assert!(s.results.as_ref().unwrap().status() == ExecutionStatus::Uncertain);
                    assert!(
                        w.debug_a11y_tree_json()
                            .unwrap()
                            .contains(Locale::En.label(python_run::UNCERTAIN))
                    );
                }
                Answer::Success | Answer::Table | Answer::Shortcut | Answer::Crash => {
                    unreachable!()
                }
            }
        });
        assert_eq!(host.started.lock().unwrap().len(), 1);
        test.simulate_keystrokes("escape");
        draw(test);
    }
}

#[gpui::test]
fn python_studio_logs_one_localized_launch_refusal(app: &mut TestAppContext) {
    use lensweft_script::python::{SHORTCUT_EN, SHORTCUT_VI};
    let (studio, test) = mounted(app);
    for (locale, expected) in [(Locale::En, SHORTCUT_EN), (Locale::Vi, SHORTCUT_VI)] {
        let host = Fake::new(Answer::Shortcut);
        studio.update_in(test, |s, w, cx| configure(s, &host, locale, false, w, cx));
        draw(test);
        prompt(test);
        crate::ui::prompt::arm_for_test(test);
        test.simulate_keystrokes("tab enter");
        result(test);
        test.update(|w, cx| {
            let report = studio.read(cx).last_report().unwrap();
            assert_eq!(report.terminal, Terminal::Failed(Failure::NoScripts));
            assert_eq!(report.log.entries.len(), 1);
            assert_eq!(report.log.entries[0].text, expected);
            assert!(crate::ui::spoken(w.debug_a11y_tree_json()).contains(expected));
        });
        assert_eq!(host.started.lock().unwrap().len(), 1);
        test.simulate_keystrokes("escape");
        draw(test);
    }
}

#[test]
#[ignore = "renders native GPUI frames with the local GPU lane"]
fn python_studio_capture_native() {
    let output = std::path::PathBuf::from(
        std::env::var_os("LENSWEFT_CAPTURE_DIR").expect("set evidence directory"),
    );
    std::fs::create_dir_all(&output).unwrap();
    let platform = gpui_platform::current_platform(true);
    let mut cx = gpui::HeadlessAppContext::with_platform(
        platform.text_system(),
        Arc::new(crate::style::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(init);

    fn frame(
        cx: &mut gpui::HeadlessAppContext,
        window: gpui::WindowHandle<Studio>,
        output: &Path,
        name: &str,
        dimensions: (u32, u32),
    ) {
        cx.run_until_parked();
        cx.update_window(window.into(), |_, w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
            w.simulate_next_frame(cx);
        })
        .unwrap();
        let png = cx
            .capture_screenshot(window.into())
            .expect("native GPUI screenshot");
        assert_eq!(png.dimensions(), dimensions);
        let first = *png.get_pixel(0, 0);
        assert!(png.pixels().any(|pixel| *pixel != first));
        png.save(output.join(format!("{name}.png"))).unwrap();
    }

    let host = Fake::new(Answer::Success);
    for (width, height) in [(1440, 900), (1280, 720)] {
        for (locale, dark, theme) in [
            (Locale::En, false, "en-light"),
            (Locale::Vi, true, "vi-dark"),
        ] {
            let name = format!("{theme}-{width}x{height}");
            let window = cx
                .open_window(size(px(width as f32), px(height as f32)), |w, cx| {
                    cx.new(|cx| Studio::with_preferences(w, cx, Err(())))
                })
                .unwrap();
            cx.simulate_window_scale_factor_change(window.into(), 1.0);
            window
                .update(&mut cx, |s, w, cx| configure(s, &host, locale, dark, w, cx))
                .unwrap();
            cx.run_until_parked();
            window
                .update(&mut cx, |s, w, cx| {
                    let pin = DraftPin::current(s).unwrap();
                    s.reopen_script_form(&pin, &id("count"), s.edit_all_focus.clone(), w, cx);
                    assert!(
                        s.picker
                            .as_ref()
                            .is_some_and(|picker| picker.table_form.is_some())
                    );
                })
                .unwrap();
            frame(
                &mut cx,
                window,
                &output,
                &format!("{name}-form"),
                (width, height),
            );
            window
                .update(&mut cx, |s, w, cx| {
                    s.close_picker(w, cx);
                    s.run_as(Reach::All, None, w, cx);
                })
                .unwrap();
            frame(
                &mut cx,
                window,
                &output,
                &format!("{name}-consent"),
                (width, height),
            );
        }
    }
    assert!(host.started.lock().unwrap().is_empty());
}

#[gpui::test]
fn python_history_survives_stop_then_escape(app: &mut TestAppContext) {
    leave_before_report(app, Answer::Stop);
}

#[gpui::test]
fn python_history_late_uncertain(app: &mut TestAppContext) {
    leave_before_report(app, Answer::Uncertain);
}

fn leave_before_report(app: &mut TestAppContext, answer: Answer) {
    use crate::run_log::{End, Keeper};
    let (studio, test) = mounted(app);
    let dir = tempfile::tempdir().unwrap();
    let log = Rc::new(Keeper::open(dir.path().into()));
    let host = Fake::new(answer);
    let hold = host.release.lock().unwrap();
    studio.update_in(test, |s, w, c| {
        configure(s, &host, Locale::En, false, w, c);
        s.run_log = Some(log.clone());
    });
    draw(test);
    prompt(test);
    crate::ui::prompt::arm_for_test(test);
    test.simulate_keystrokes("tab enter");
    wait_for(test, |_| !host.started.lock().unwrap().is_empty());
    test.simulate_keystrokes("shift-f5");
    draw(test);
    test.simulate_keystrokes("escape");
    draw(test);
    studio.read_with(test, |s, _| assert!(s.in_memory.is_none()));
    assert!(log.flush(Duration::from_secs(3)));
    let runs = log.snapshot().runs;
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].end, End::Failed);
    assert_eq!(runs[0].error, Some(crate::run_log::Error::PythonUncertain));
    assert!(runs[0].pending.is_some());
    drop(hold);
    wait_for(test, |_| {
        let runs = log.snapshot().runs;
        matches!(runs.as_slice(),[run] if run.end == if matches!(answer, Answer::Stop) { End::Stopped } else { End::Failed } && run.pending.is_none())
    });
}

#[test]
fn python_integer_range_message_names_the_correct_language() {
    let problem = Problem::InexactNumber("count".into());
    for locale in [Locale::En, Locale::Vi] {
        let detail = python_run::Outcome::ScriptError
            .detail(Some(&problem), locale)
            .unwrap();
        assert!(
            detail.contains("count") && detail.contains("Python") && !detail.contains("JavaScript")
        );
        assert!(crate::script::words(&problem, locale).contains("JavaScript"));
    }
}

#[gpui::test]
fn python_history_is_on_disk_before_window_close(app: &mut TestAppContext) {
    use crate::run_log::{Error, Keeper};
    let (studio, test) = mounted(app);
    let dir = tempfile::tempdir().unwrap();
    let host = Fake::new(Answer::Uncertain);
    let hold = host.release.lock().unwrap();
    studio.update_in(test, |s, w, c| {
        configure(s, &host, Locale::En, false, w, c);
        s.run_log = Some(Rc::new(Keeper::open(dir.path().into())));
    });
    draw(test);
    prompt(test);
    crate::ui::prompt::arm_for_test(test);
    test.simulate_keystrokes("tab enter");
    wait_for(test, |_| !host.started.lock().unwrap().is_empty());
    let before = Instant::now();
    test.update(|w, _| w.remove_window());
    drop(studio);
    test.run_until_parked();
    assert!(before.elapsed() < Duration::from_secs(3));
    let log = Keeper::open(dir.path().into());
    assert!(log.flush(Duration::from_secs(3)));
    assert!(
        matches!(log.snapshot().runs.as_slice(), [run] if run.error == Some(Error::PythonUncertain))
    );
    drop(hold);
}

#[gpui::test]
fn python_history_late_verified_success(app: &mut TestAppContext) {
    held_report(app, Answer::Success);
}

#[gpui::test]
fn python_history_worker_crash(app: &mut TestAppContext) {
    held_report(app, Answer::Crash);
}

fn held_report(app: &mut TestAppContext, answer: Answer) {
    use crate::run_log::{End, Error, Keeper};
    let (studio, test) = mounted(app);
    let dir = tempfile::tempdir().unwrap();
    let log = Rc::new(Keeper::open(dir.path().into()));
    let host = Fake::new(answer);
    studio.update_in(test, |s, w, c| {
        configure(s, &host, Locale::En, false, w, c);
        s.run_log = Some(log.clone());
    });
    draw(test);
    studio.update_in(test, |s, w, c| {
        s.run_and_hold(w, c);
    });
    draw(test);
    crate::ui::prompt::arm_for_test(test);
    test.simulate_keystrokes("tab enter");
    wait_for(test, |_| !host.started.lock().unwrap().is_empty());
    wait_for(test, |test| {
        let runs = log.snapshot().runs;
        if runs.first().is_some_and(|run| run.pending.is_none()) {
            return true;
        }
        studio.read_with(test, |s, _| {
            s.running_mark(&id("count"))
                .is_some_and(|mark| matches!(mark, in_memory_run::RunningMark::Done))
        })
    });
    test.simulate_keystrokes("shift-f5");
    draw(test);
    test.simulate_keystrokes("escape");
    draw(test);
    wait_for(test, |_| {
        matches!(log.snapshot().runs.as_slice(),[run] if run.pending.is_none() && match answer {
            Answer::Success => run.end == End::Finished,
            _ => run.error == Some(Error::PythonUncertain),
        })
    });
}

fn press(test: &mut VisualTestContext, name: &'static str) {
    // The chosen step shows its form already; this goes into it.
    if name == "saved-script-edit" {
        let studio = test.update(|w, _| w.root::<Studio>().flatten());
        let studio = studio.expect("Studio window");
        studio.update_in(test, |s, w, c| s.edit_step(w, c));
        draw(test);
        draw(test);
        return;
    }
    let button = test
        .debug_bounds(name)
        .unwrap_or_else(|| panic!("missing {name}"));
    test.simulate_click(button.center(), Modifiers::default());
    for _ in 0..3 {
        draw(test);
        test.update(|w, c| w.simulate_next_frame(c));
    }
}

fn open_trial(studio: &Entity<Studio>, test: &mut VisualTestContext, host: &Arc<Fake>) {
    studio.update_in(test, |s, w, c| configure(s, host, Locale::En, false, w, c));
    draw(test);
    press(test, "saved-script-edit");
    assert!(host.started.lock().unwrap().is_empty());
    press(test, "script-try");
    assert!(test.debug_bounds("prompt-card").is_some());
}

#[gpui::test]
fn python_try_discloses_samples_and_needs_fresh_consent(app: &mut TestAppContext) {
    let (studio, test) = mounted(app);
    let host = Fake::new(Answer::Success);
    open_trial(&studio, test, &host);
    let before = studio.read_with(test, |s, _| s.document.editable().unwrap().workflow_bytes());
    test.update(|w, _| {
        let tree = w.debug_a11y_tree_json().unwrap();
        assert!(tree.contains("Try only this step"));
        assert!(tree.contains("item ← \\\"Sample\\\""));
        assert!(tree.contains(PYTHON_NOTICE_EN));
    });
    press(test, "prompt-answer-0");
    assert!(test.debug_bounds("prompt-card").is_none());
    assert!(host.started.lock().unwrap().is_empty());
    for generation in 1..=2 {
        press(test, "script-try");
        crate::ui::prompt::arm_for_test(test);
        press(test, "prompt-answer-1");
        assert!(test.debug_bounds("prompt-card").is_none());
        studio.read_with(test, |s, _| {
            assert_eq!(
                s.in_memory_generation, generation as u64,
                "a confirmed trial starts"
            )
        });
        wait_for(test, |test| {
            test.debug_bounds("script-answer").is_some()
                && host.started.lock().unwrap().len() == generation
        });
        let calls = host.started.lock().unwrap();
        let call = &calls[generation - 1];
        assert_eq!(call.generation, generation as u64);
        assert_eq!(call.code, CODE);
        assert_eq!(call.inputs, [("item".into(), Data::Text("Sample".into()))]);
    }
    studio.read_with(test, |s, _| {
        assert_eq!(s.document.editable().unwrap().workflow_bytes(), before)
    });
}

#[gpui::test]
fn python_try_apply_preserves_the_real_table_schema(app: &mut TestAppContext) {
    let (studio, test) = mounted(app);
    for (locale, sample_label) in [
        (Locale::En, "From sample data"),
        (Locale::Vi, "Từ dữ liệu mẫu"),
    ] {
        let host = Fake::new(Answer::Table);
        studio.update_in(test, |s, w, c| {
            configure(s, &host, locale, false, w, c);
            let mut script = script_setting(
                "column = 'example' if input['item'] == 'Sample' else 'sku'\noutput = {'count': {'columns': [column], 'rows': [['P-24']]}}",
            );
            script.results[0].ty = Scalar::DataTable;
            script.results[0].columns = vec!["sku".into()];
            let draft = fixture_with_script(script, Scalar::DataTable);
            s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
            w.focus(&s.focus, c);
        });
        draw(test);
        press(test, "saved-script-edit");
        press(test, "script-try");
        crate::ui::prompt::arm_for_test(test);
        press(test, "prompt-answer-1");
        wait_for(test, |test| {
            test.debug_bounds("script-table-total").is_some()
        });
        test.update(|w, _| {
            let tree = w.debug_a11y_tree_json().unwrap();
            assert!(tree.contains(sample_label));
        });
        // The sample gave another column. That is no change of the step.
        assert!(test.debug_bounds("table-form-apply").is_none());
        studio.read_with(test, |s, _| {
            assert!(s.no_open_form());
            let draft = s.document.editable().unwrap();
            let Node::Action {
                action: Action::Catalog(node),
                ..
            } = &draft.document().body()[1]
            else {
                panic!("saved Python step");
            };
            let saved =
                lensweft_editor::script::script_step_for(PYTHON_STEP, node.bindings()).unwrap();
            assert_eq!(saved.results[0].columns, ["sku"]);
        });
        studio.update_in(test, |s, w, c| s.run_as(Reach::All, None, w, c));
        wait_for(test, |test| test.debug_bounds("prompt-card").is_some());
        crate::ui::prompt::arm_for_test(test);
        test.simulate_keystrokes("tab enter");
        result(test);
        studio.read_with(test, |s, _| {
            let report = s.last_report().unwrap();
            assert_eq!(report.terminal, Terminal::Succeeded);
            let Some((_, Value::Table(table))) = report.outputs.first() else {
                panic!("real Python table output");
            };
            assert_eq!(table.columns().next().unwrap().name, "sku");
        });
    }
}

#[gpui::test]
fn python_try_stop_keeps_late_uncertain(app: &mut TestAppContext) {
    let (studio, test) = mounted(app);
    let host = Fake::new(Answer::Uncertain);
    let hold = host.release.lock().unwrap();
    open_trial(&studio, test, &host);
    crate::ui::prompt::arm_for_test(test);
    press(test, "prompt-answer-1");
    assert!(test.debug_bounds("prompt-card").is_none());
    studio.read_with(test, |s, _| {
        assert!(s.in_memory_generation > 0, "a confirmed trial starts")
    });
    wait_for(test, |_| !host.started.lock().unwrap().is_empty());
    press(test, "table-form-rows-stop");
    drop(hold);
    wait_for(test, |test| {
        test.update(|w, _| {
            w.debug_a11y_tree_json()
                .unwrap()
                .contains(Locale::En.label(python_run::UNCERTAIN))
        })
    });
    assert_eq!(host.started.lock().unwrap().len(), 1);
}

#[gpui::test]
fn python_history_stop_after_success_keeps_results_and_list_in_sync(app: &mut TestAppContext) {
    use crate::run_log::{End, Keeper};
    let (studio, test) = mounted(app);
    let dir = tempfile::tempdir().unwrap();
    let log = Rc::new(Keeper::open(dir.path().into()));
    let host = Fake::new(Answer::Success);
    studio.update_in(test, |s, w, c| {
        configure(s, &host, Locale::En, false, w, c);
        s.run_log = Some(log.clone());
    });
    draw(test);
    studio.update_in(test, |s, w, c| s.run_and_hold(w, c));
    draw(test);
    crate::ui::prompt::arm_for_test(test);
    test.simulate_keystrokes("tab enter");
    wait_for(test, |test| {
        studio.read_with(test, |s, _| s.terminal_sent())
    });
    studio.update(test, |s, _| {
        s.hold_answer(run_results::SentInput::capture(
            id("answer"),
            "Answer",
            "Text",
            "Paper",
        ))
    });
    test.simulate_keystrokes("shift-f5");
    draw(test);
    studio.read_with(test, |s, _| s.let_run_end());
    result(test);
    studio.read_with(test, |s, _| {
        assert!(s.results.as_ref().unwrap().status() == ExecutionStatus::Succeeded);
        assert_eq!(s.last_report().unwrap().outputs.len(), 1);
        assert_eq!(s.last_answer(&id("answer")), Some("Paper"));
    });
    assert!(log.flush(Duration::from_secs(3)));
    assert!(matches!(log.snapshot().runs.as_slice(), [run] if run.end == End::Finished));
}

#[gpui::test]
fn python_history_write_failure_warns_without_blocking_dispatch(app: &mut TestAppContext) {
    use crate::run_log::Keeper;
    let (studio, test) = mounted(app);
    let dir = tempfile::tempdir().unwrap();
    let host = Fake::new(Answer::Success);
    std::fs::write(dir.path().join("run-log.json"), b"damaged").unwrap();
    studio.update_in(test, |s, w, c| {
        configure(s, &host, Locale::Vi, false, w, c);
        s.run_log = Some(Rc::new(Keeper::open(dir.path().into())));
    });
    draw(test);
    prompt(test);
    crate::ui::prompt::arm_for_test(test);
    test.simulate_keystrokes("tab enter");
    result(test);
    assert_eq!(host.started.lock().unwrap().len(), 1);
    test.update(|w, _| {
        assert!(
            w.debug_a11y_tree_json()
                .unwrap()
                .contains(Locale::Vi.label(python_run::UNSAVED))
        )
    });
}

#[gpui::test]
fn python_try_refuses_a_changed_interpreter_before_dispatch(app: &mut TestAppContext) {
    let (studio, test) = mounted(app);
    let host = Fake::new(Answer::Success);
    open_trial(&studio, test, &host);
    studio.update(test, |s, _| {
        s.python_choice.selected.as_mut().unwrap().file_id = [9; 24]
    });
    crate::ui::prompt::arm_for_test(test);
    press(test, "prompt-answer-1");
    assert!(test.debug_bounds("prompt-card").is_none());
    draw(test);
    assert!(host.started.lock().unwrap().is_empty());
    test.update(|w, _| {
        assert!(
            w.debug_a11y_tree_json()
                .unwrap()
                .contains(Locale::En.label(python_run::CHANGED))
        )
    });
}

#[gpui::test]
fn python_try_stop_reaches_the_bound_host(app: &mut TestAppContext) {
    let (studio, test) = mounted(app);
    let host = Fake::new(Answer::Stop);
    open_trial(&studio, test, &host);
    crate::ui::prompt::arm_for_test(test);
    press(test, "prompt-answer-1");
    assert!(test.debug_bounds("prompt-card").is_none());
    studio.read_with(test, |s, _| {
        assert!(s.in_memory_generation > 0, "a confirmed trial starts")
    });
    wait_for(test, |_| !host.started.lock().unwrap().is_empty());
    press(test, "table-form-rows-stop");
    wait_for(test, |test| {
        test.debug_bounds("table-form-stopped").is_some()
    });
    assert_eq!(host.started.lock().unwrap().len(), 1);
}
