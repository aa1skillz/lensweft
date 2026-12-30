//! Consent belongs to a particular host run and never to the saved step.
#[allow(dead_code, reason = "shared fixtures")]
#[path = "support/tables.rs"]
mod tables;

use lensweft_editor::workflow::{decode, OpenedWorkflow};
use lensweft_runtime::runtime_v1::*;
use lensweft_script::{Data, Kind, Problem, Report};
use lensweft_wait::{Deadline, StopSignal};
use serde_json::{json, Value as Json};
use std::{cell::Cell, collections::HashMap, time::Duration};
use tables::*;

fn python() -> Json {
    let setting = json!({"code":"output['out'] = input['value'].upper()", "seconds":5,
        "inputs":[{"name":"value","id":"source","type":"Text"}],
        "results":[{"name":"out","type":"Text"}]});
    let mut step = step(
        "py",
        "script.python",
        json!({"script":literal("JSON", setting)}),
        json!({"out":"result"}),
    );
    step["version"] = json!(2);
    step
}

fn source(step: Json) -> Vec<u8> {
    wire(
        &[("source", "Text", "input"), ("result", "Text", "output")],
        vec![step],
    )
}

fn interpreter() -> PythonInterpreter {
    PythonInterpreter {
        path: std::env::current_exe()
            .unwrap()
            .with_file_name("python.exe"),
        version: [3, 12, 3],
        file_id: [1; 24],
    }
}

fn needs(wire: &[u8]) -> Vec<PythonNeed> {
    let OpenedWorkflow::Editable(draft) = decode(wire).unwrap() else {
        panic!("editable")
    };
    python_needs(draft.editor().document(), &interpreter()).unwrap()
}

fn request<T>(wire: &[u8], run: impl FnOnce(Request<'_>) -> T) -> T {
    let key = run_key(wire);
    run(Request {
        workflow: wire,
        workflow_id: &key.workflow_id,
        revision: key.revision,
        revision_hash: key.revision_hash,
        generation: key.generation,
        inputs: &HashMap::from([(id("source"), Value::Text("hello".into()))]),
        control: &StopSignal::default().control(),
        deadline: Deadline::after(Duration::from_secs(10)).unwrap(),
    })
}

struct Fake {
    selected: PythonInterpreter,
    changed: PythonInterpreter,
    swap: Cell<bool>,
    calls: Cell<usize>,
    answer: fn(PythonDispatch<'_>) -> Result<Report, PythonFailure>,
}
fn report(outcome: Result<Vec<Data>, Problem>) -> Report {
    Report {
        outcome,
        logs: vec!["local".into()],
        logs_cut: false,
    }
}
impl Default for Fake {
    fn default() -> Self {
        Self {
            selected: interpreter(),
            changed: PythonInterpreter {
                file_id: [2; 24],
                ..interpreter()
            },
            swap: Cell::new(false),
            calls: Cell::new(0),
            answer: |read| {
                assert_eq!(read.run.generation, 3);
                assert_eq!(read.node.as_str(), "py");
                assert_eq!(read.script.time, Duration::from_secs(5));
                assert_eq!(
                    read.script.inputs,
                    [("value".into(), Data::Text("hello".into()))]
                );
                assert_eq!(read.script.results, [("out".into(), Kind::Text)]);
                Ok(report(Ok(vec![Data::Text("HELLO".into())])))
            },
        }
    }
}
impl PythonHost for Fake {
    fn interpreter(&self) -> &PythonInterpreter {
        if self.swap.get() {
            &self.changed
        } else {
            &self.selected
        }
    }
    fn execute(
        &self,
        read: PythonDispatch<'_>,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Report, PythonFailure> {
        assert!(!stopped());
        self.calls.set(self.calls.get() + 1);
        (self.answer)(read)
    }
}

fn confirmed(wire: &[u8], python: &dyn PythonHost) -> PythonRun {
    let consent = ConfirmedPython::after_consent(run_key(wire), needs(wire));
    request(wire, |r| {
        run_with_python(r, Host::default(), consent, python, &|_| {})
    })
}

#[test]
fn only_the_confirmed_entry_point_can_dispatch() {
    let wire = source(python());
    let list = needs(&wire);
    assert!(list[0].sends_data() && list[0].calls.is_empty());
    assert!(needs_python("script.python", 2) && !needs_python("script.python", 1));
    assert!(!needs_script("script.python", 2) && !is_supported("script.python", 2));
    let OpenedWorkflow::Editable(draft) = decode(&wire).unwrap() else {
        panic!("editable")
    };
    assert!(!check(draft.editor().document(), &[], true).is_empty());
    let js = ScriptRunner::this_program().unwrap();
    let host = Host {
        script: Some(&js),
        ..Host::default()
    };
    for report in [
        request(&wire, run),
        request(&wire, |r| run_with_waits(r, host, &|_| {})),
        request(&wire, |r| {
            preview_step(r, host, &id("py"), 0, &mut StepPreview::default(), &|_| {}).report
        }),
    ] {
        assert!(matches!(report.terminal, Terminal::Rejected(_)));
        assert!(report.events.is_empty());
    }
    let fake = Fake::default();
    let done = confirmed(&wire, &fake);
    assert_eq!(done.failure, None);
    assert_eq!(done.report.terminal, Terminal::Succeeded);
    assert_eq!(fake.calls.get(), 1);
    assert!(
        matches!(&done.report.outputs[..],[(name,Value::Text(s))] if name == &id("result") && s=="HELLO")
    );
    assert_eq!(done.report.log.entries.len(), 1);
}

#[test]
fn mismatched_or_incomplete_consent_is_refused_before_step_one() {
    let wire = source(python());
    let fake = Fake::default();
    for field in 0..16 {
        let mut list = needs(&wire);
        let mut key = run_key(&wire);
        match field {
            0 => key.generation += 1,
            1 => key.revision_hash[0] ^= 1,
            2 => key.workflow_id = id("another"),
            3 => key.revision += 1,
            4 => list[0].node = id("another"),
            5 => list[0].calls.push(id("call")),
            6 => list[0].setting.code.push(' '),
            7 => list[0].setting.seconds += 1,
            8 => list[0].setting.inputs.clear(),
            9 => list[0].interpreter.path.set_file_name("other.exe"),
            10 => list[0].interpreter.version[2] += 1,
            11 => list[0].interpreter.file_id[23] ^= 1,
            12 => list.clear(),
            13 => list[0].limits.job_bytes += 1,
            14 => list[0].interpreter.path.set_file_name("./python.exe"),
            _ => list.push(list[0].clone()),
        }
        let consent = ConfirmedPython::after_consent(key, list);
        let done = request(&wire, |r| {
            run_with_python(r, Host::default(), consent, &fake, &|_| {})
        });
        assert_eq!(done.failure, Some(PythonFailure::Refused), "{field}");
        assert!(done.report.events.is_empty());
        assert_eq!(fake.calls.get(), 0);
    }
}

#[test]
fn recheck_at_dispatch_even_after_preflight_passed() {
    let wire = source(python());
    for field in 0..3 {
        let mut fake = Fake {
            changed: interpreter(),
            ..Fake::default()
        };
        match field {
            0 => fake.changed.path.set_file_name("other.exe"),
            1 => fake.changed.version[2] += 1,
            _ => fake.changed.file_id[23] ^= 1,
        }
        let consent = ConfirmedPython::after_consent(run_key(&wire), needs(&wire));
        let done = request(&wire, |r| {
            run_with_python(r, Host::default(), consent, &fake, &|_| fake.swap.set(true))
        });
        assert_eq!(done.failure, Some(PythonFailure::Refused));
        assert_eq!(done.report.terminal, Terminal::Failed(Failure::NoScripts));
        assert_eq!(fake.calls.get(), 0);
    }
}

fn tried(attempts: u32) -> Vec<u8> {
    source(
        json!({"id":"attempt","kind":"try","version":1,"attempts":attempts,
        "wait_seconds":0,"body":[python()],"catch":[]}),
    )
}

#[test]
fn uncertain_is_terminal_even_in_try_and_retry_is_never_admitted() {
    for case in 0..5 {
        let fake = Fake {
            answer: match case {
                0 => |_| Err(PythonFailure::Uncertain),
                1 => |_| Ok(report(Err(Problem::Broken))),
                2 => |_| Ok(report(Ok(vec![]))),
                3 => |_| Ok(report(Ok(vec![Data::YesNo(false)]))),
                _ => |_| Ok(report(Ok(vec![Data::Text("extra".into()); 2]))),
            },
            ..Fake::default()
        };
        let done = confirmed(&tried(1), &fake);
        assert_eq!(done.failure, Some(PythonFailure::Uncertain));
        assert_eq!(done.report.terminal, Terminal::Failed(Failure::Script));
        assert!(done.report.outputs.is_empty() && done.report.caught.is_empty());
        assert_eq!(fake.calls.get(), 1);
    }
    let fake = Fake::default();
    let done = confirmed(&tried(2), &fake);
    assert_eq!(
        done.report.terminal,
        Terminal::Rejected(Failure::NotRepeatable)
    );
    assert_eq!(fake.calls.get(), 0);
}

#[test]
fn no_data_and_two_distinct_calls_of_one_step() {
    let mut nothing = python();
    nothing["inputs"]["script"] = literal(
        "JSON",
        json!({"code":"pass","inputs":[],"results":[],"seconds":1}),
    );
    nothing["outputs"] = json!({});
    let mut doc: Json = serde_json::from_slice(&wire(&[], vec![])).unwrap();
    doc["subflows"] = json!([{"id":"sub","name":"sub","variables":[],"layout":{"positions":{}},"body":[nothing]}]);
    let call = |name: &str| json!({"id":name,"kind":"call","version":1,"subflow":"sub","inputs":{},"outputs":{}});
    doc["body"] = json!([call("first"), call("second")]);
    let wire = serde_json::to_vec(&doc).unwrap();
    let mut list = needs(&wire);
    assert_eq!(list.len(), 2);
    assert!(list.iter().all(|n| !n.sends_data()));
    assert_eq!(list[0].calls, [id("first")]);
    assert_eq!(list[1].calls, [id("second")]);
    let fake = Fake {
        answer: |read| {
            assert!(read.script.inputs.is_empty() && read.script.results.is_empty());
            assert!(matches!(read.calls, [one] if ["first","second"].contains(&one.as_str())));
            Ok(report(Ok(vec![])))
        },
        ..Fake::default()
    };
    let run_empty = |list| {
        let consent = ConfirmedPython::after_consent(run_key(&wire), list);
        request(&wire, |r| {
            run_with_python(
                Request {
                    inputs: &HashMap::new(),
                    ..r
                },
                Host::default(),
                consent,
                &fake,
                &|_| {},
            )
        })
    };
    let mode = PythonMode::UpTo(id("first"));
    let consent = ConfirmedPython::for_mode(run_key(&wire), mode.clone(), vec![list[0].clone()]);
    let part = request(&wire, |r| {
        run_python(
            Request {
                inputs: &HashMap::new(),
                ..r
            },
            Host::default(),
            mode,
            consent,
            &fake,
            &|_| {},
        )
    });
    assert!(part.part.unwrap().reached);
    assert_eq!(fake.calls.replace(0), 1);
    let done = run_empty(vec![list.remove(0)]);
    assert_eq!(done.failure, Some(PythonFailure::Refused));
    assert_eq!(done.report.rejected_node, Some(id("py")));
    assert_eq!(fake.calls.get(), 0);
    let done = run_empty(needs(&wire));
    assert_eq!(done.report.terminal, Terminal::Succeeded);
    assert_eq!(fake.calls.get(), 2);
}

#[test]
fn invalid_interpreter_or_wrong_type_gives_no_output() {
    let wire = source(python());
    let OpenedWorkflow::Editable(draft) = decode(&wire).unwrap() else {
        panic!("editable")
    };
    for bad in [
        PythonInterpreter {
            path: "python.exe".into(),
            ..interpreter()
        },
        PythonInterpreter {
            version: [3, 10, 0],
            ..interpreter()
        },
        PythonInterpreter {
            file_id: [0; 24],
            ..interpreter()
        },
    ] {
        assert!(python_needs(draft.editor().document(), &bad).is_err());
    }
    let fake = Fake {
        answer: |_| Ok(report(Ok(vec![Data::YesNo(true)]))),
        ..Fake::default()
    };
    let done = confirmed(&wire, &fake);
    assert!(matches!(done.report.terminal, Terminal::Failed(_)));
    assert!(done.report.outputs.is_empty());
}

#[cfg(any(windows, target_os = "linux"))]
fn release(path: &std::path::Path) -> [u8; 3] {
    // Test fixture only. Production never starts a probe on selection.
    let output = std::process::Command::new(path)
        .args([
            "-I",
            "-S",
            "-c",
            "import sys; print(list(sys.version_info[:3]))",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).unwrap()
}

#[cfg(windows)]
#[test]
fn selected_windows_image_runs_the_confirmed_workflow_under_the_job() {
    let path = std::fs::canonicalize(
        std::env::var_os("LENSWEFT_TEST_PYTHON").expect("trusted interpreter"),
    )
    .unwrap();
    let path = std::path::PathBuf::from(path.to_str().unwrap().trim_start_matches(r"\\?\"));
    let version = release(&path);
    let host = PinnedPython::select(path, version, &|| false).unwrap();
    let wire = source(python());
    let OpenedWorkflow::Editable(draft) = decode(&wire).unwrap() else {
        panic!("editable")
    };
    let list = python_needs(draft.editor().document(), host.interpreter()).unwrap();
    let consent = ConfirmedPython::after_consent(run_key(&wire), list);
    let done = request(&wire, |r| {
        run_with_python(r, Host::default(), consent, &host, &|_| {})
    });
    assert_eq!(done.failure, None);
    assert_eq!(done.report.terminal, Terminal::Succeeded);
    assert!(matches!(&done.report.outputs[..],[(_,Value::Text(s))] if s=="HELLO"));

    let mut step = python();
    step["inputs"]["script"]["value"]["value"]["code"] =
        json!("import os\nchunk = b'x' * 65536\nwhile True: os.write(1, chunk)");
    let wire = source(inside_try(step));
    let OpenedWorkflow::Editable(draft) = decode(&wire).unwrap() else {
        panic!("editable")
    };
    let list = python_needs(draft.editor().document(), host.interpreter()).unwrap();
    let consent = ConfirmedPython::after_consent(run_key(&wire), list);
    let done = request(&wire, |r| {
        run_with_python(r, Host::default(), consent, &host, &|_| {})
    });
    assert_eq!(done.failure, Some(PythonFailure::Uncertain));
    assert_eq!(done.report.terminal, Terminal::Failed(Failure::Script));
    assert!(done.report.outputs.is_empty() && done.report.caught.is_empty());
}

#[cfg(windows)]
#[test]
fn selection_and_confirmed_launch_both_refuse_virtual_environments() {
    use std::fs;
    use windows_sys::Win32::Foundation::ERROR_PRIVILEGE_NOT_HELD;
    let source = std::path::PathBuf::from(std::env::var_os("LENSWEFT_TEST_PYTHON").unwrap());
    let version = release(&source);
    let install = source.parent().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temp.path()).unwrap();
    let root = std::path::Path::new(root.to_str().unwrap().trim_start_matches(r"\\?\"));
    let scripts = root.join("Scripts");
    fs::create_dir(&scripts).unwrap();
    let path = scripts.join("python.exe");
    fs::write(&path, "This fixture is not a Windows executable.").unwrap();
    let select = || PinnedPython::select(path.clone(), version, &|| false);
    assert!(matches!(select(), Err(PythonFailure::Refused)));
    assert!(matches!(
        PinnedPython::select(scripts.join("py.exe"), version, &|| false),
        Err(PythonFailure::Shortcut)
    ));
    fs::copy(&source, &path).unwrap();
    for entry in fs::read_dir(install).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name.starts_with("python") && name.ends_with(".dll") {
            fs::copy(entry.path(), scripts.join(entry.file_name())).unwrap();
        }
    }

    for folder in [root, &scripts] {
        let host = select().unwrap();
        let bytes = self::source(inside_try(python()));
        let mut list = needs(&bytes);
        list[0].interpreter = host.interpreter().clone();
        let consent = ConfirmedPython::after_consent(run_key(&bytes), list);
        let cfg = folder.join("pyvenv.cfg");
        fs::write(&cfg, format!("home = {}\r\n", install.display())).unwrap();
        assert!(matches!(select(), Err(PythonFailure::VirtualEnvironment)));
        let done = request(&bytes, |r| {
            run_with_python(r, Host::default(), consent, &host, &|_| {})
        });
        assert_eq!(done.failure, Some(PythonFailure::VirtualEnvironment));
        assert_eq!(done.report.terminal, Terminal::Failed(Failure::NoScripts));
        assert!(done.report.caught.is_empty() && done.report.outputs.is_empty());
        assert!(done.report.log.entries.is_empty());
        fs::remove_file(cfg).unwrap();
    }

    let library = path.with_file_name(lensweft_script::python::check_base(&path).unwrap());
    let moved = scripts.join("renamed.dll");
    let host = select().unwrap();
    assert!(fs::OpenOptions::new().write(true).open(&library).is_err());
    assert!(fs::rename(&library, &moved).is_err());
    drop(host);
    assert!(fs::OpenOptions::new().write(true).open(&library).is_ok());
    fs::rename(&library, &moved).unwrap();

    fs::remove_file(&path).unwrap();
    let cfg = root.join("pyvenv.cfg");
    fs::write(&cfg, "").unwrap();
    match std::os::windows::fs::symlink_file(&source, &path) {
        Ok(()) => assert!(matches!(select(), Err(PythonFailure::VirtualEnvironment))),
        Err(e) if e.raw_os_error() == Some(ERROR_PRIVILEGE_NOT_HELD as i32) => {
            eprintln!("Creating a symbolic link requires a Windows privilege this test user lacks");
        }
        Err(e) => panic!("Cannot create synthetic Python symlink: {e}"),
    }
}

#[cfg(target_os = "linux")]
#[test]
fn linux_protocol_fixture_runs_the_selected_code_and_returns_a_typed_value() {
    use std::process::{Command, Stdio};
    let path = std::path::Path::new("/usr/bin/python3");
    let version = release(path);
    let fake = Fake {
        selected: PythonInterpreter {
            path: path.into(),
            version,
            ..interpreter()
        },
        answer: |read| {
            // Only this fixed synthetic case uses a process outside a Windows Job.
            let mut child = Command::new("/usr/bin/python3")
                .env_clear()
                .args([
                    "-I",
                    "-S",
                    "-X",
                    "utf8",
                    "-u",
                    "-c",
                    include_str!("../../lensweft-script/src/python_worker.py"),
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let version = read.interpreter.version;
            serde_json::to_writer(child.stdin.take().unwrap(), &(version, read.script)).unwrap();
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success());
            let reply: Result<Vec<(String, Data)>, Problem> =
                serde_json::from_slice(&output.stdout).unwrap();
            let results = reply.unwrap();
            assert_eq!(results[0].0, "out");
            Ok(report(Ok(results
                .into_iter()
                .map(|(_, data)| data)
                .collect())))
        },
        ..Fake::default()
    };
    assert!(version >= [3, 11, 0]);
    let wire = source(python());
    let mut plan = needs(&wire);
    plan[0].interpreter = fake.selected.clone();
    let consent = ConfirmedPython::after_consent(run_key(&wire), plan);
    let done = request(&wire, |r| {
        run_with_python(r, Host::default(), consent, &fake, &|_| {})
    });
    assert_eq!(done.report.terminal, Terminal::Succeeded);
    assert!(matches!(&done.report.outputs[..],[(_,Value::Text(s))] if s=="HELLO"));
}

#[test]
fn dispatch_refusals_are_never_caught() {
    type Dispatch = fn(PythonDispatch<'_>) -> Result<Report, PythonFailure>;
    let attempts: [(Dispatch, PythonFailure); 4] = [
        (
            |_| Ok(report(Err(Problem::CannotStart))),
            PythonFailure::Refused,
        ),
        (|_| Err(PythonFailure::Refused), PythonFailure::Refused),
        (|_| Err(PythonFailure::Shortcut), PythonFailure::Shortcut),
        (
            |_| Err(PythonFailure::VirtualEnvironment),
            PythonFailure::VirtualEnvironment,
        ),
    ];
    for (answer, failure) in attempts {
        let fake = Fake {
            answer,
            ..Fake::default()
        };
        let done = confirmed(&tried(1), &fake);
        assert_eq!(done.failure, Some(failure));
        assert_eq!(done.report.terminal, Terminal::Failed(Failure::NoScripts));
        assert!(done.report.outputs.is_empty() && done.report.caught.is_empty());
        assert!(done.report.log.entries.is_empty());
        assert_eq!(fake.calls.get(), 1);
    }
}

fn one_second() -> Json {
    let mut step = python();
    step["inputs"]["script"]["value"]["value"]["seconds"] = json!(1);
    step
}

fn inside_try(body: Json) -> Json {
    json!({"id":"attempt","kind":"try","version":1,"attempts":1,
        "wait_seconds":0,"body":[body],"catch":[]})
}

fn late(read: PythonDispatch<'_>) -> Result<Report, PythonFailure> {
    assert_eq!(read.script.time, Duration::from_secs(1));
    std::thread::sleep(read.script.time);
    Ok(report(Ok(vec![Data::Text("late".into())])))
}

fn check_uncertain(bytes: &[u8], fake: Fake) {
    let done = confirmed(bytes, &fake);
    assert_eq!(done.failure, Some(PythonFailure::Uncertain));
    assert_eq!(done.report.terminal, Terminal::Failed(Failure::Script));
    assert!(done.report.outputs.is_empty() && done.report.caught.is_empty());
    assert_eq!(fake.calls.get(), 1);
}

#[test]
fn late_success_in_try_stops_for_each_before_the_second_item() {
    let split = step(
        "split",
        "text.split",
        json!({"text":literal("Text",json!("a,b")),
        "delimiter":literal("Text",json!(","))}),
        json!({"parts":"parts"}),
    );
    let bytes = wire(
        &[
            ("source", "Text", "input"),
            ("result", "Text", "output"),
            ("parts", "List", "local"),
            ("word", "Text", "local"),
        ],
        vec![
            split,
            inside_try(each("loop", "parts", "word", vec![one_second()])),
        ],
    );
    check_uncertain(
        &bytes,
        Fake {
            answer: late,
            ..Fake::default()
        },
    );
}

#[test]
fn late_error_in_subflow_escapes_callers_try() {
    let mut doc: Json = serde_json::from_slice(&source(one_second())).unwrap();
    let mut inner = one_second();
    inner["inputs"]["script"]["value"]["value"]["inputs"][0]["id"] = json!("arg");
    inner["outputs"]["out"] = json!("answer");
    doc["subflows"] = json!([{"id":"sub","name":"sub","variables":[
        {"id":"arg","name":"arg","type":"Text","scope":"input"},
        {"id":"answer","name":"answer","type":"Text","scope":"output"}],
        "layout":{"positions":{}},"body":[inner]}]);
    doc["body"] = json!([inside_try(json!({"id":"call","kind":"call","version":1,
        "subflow":"sub","inputs":{"arg":from("source")},"outputs":{"answer":"result"}}))]);
    check_uncertain(
        &serde_json::to_vec(&doc).unwrap(),
        Fake {
            answer: |read| {
                assert_eq!(read.calls, [id("call")]);
                std::thread::sleep(read.script.time);
                Ok(report(Err(Problem::NoResults)))
            },
            ..Fake::default()
        },
    );
}

#[test]
fn only_an_in_time_script_error_is_caught() {
    let fake = Fake {
        answer: |_| Ok(report(Err(Problem::TooMuchData))),
        ..Fake::default()
    };
    let done = confirmed(&tried(1), &fake);
    assert_eq!(done.failure, None);
    assert_eq!(done.report.caught.len(), 1);
    check_uncertain(
        &source(inside_try(one_second())),
        Fake {
            answer: |read| {
                std::thread::sleep(read.script.time);
                Ok(report(Err(Problem::TooMuchData)))
            },
            ..Fake::default()
        },
    );
}

#[test]
fn returned_column_never_enters_the_error() {
    let mut step = python();
    step["inputs"]["script"]["value"]["value"]["results"] =
        json!([{"name":"out","type":"DataTable","columns":["expected"]}]);
    let bytes = wire(
        &[
            ("source", "Text", "input"),
            ("result", "DataTable", "output"),
        ],
        vec![step],
    );
    let fake = Fake {
        answer: |_| {
            Ok(report(Ok(vec![Data::Table(lensweft_script::Table {
                columns: vec!["private".into()],
                rows: vec![vec![lensweft_script::Cell::Whole(1)]],
            })])))
        },
        ..Fake::default()
    };
    assert_eq!(
        confirmed(&bytes, &fake).report.script_problem,
        Some(Problem::UnknownColumn {
            result: "out".into(),
            column: "<undeclared>".into()
        })
    );
}

fn bounded(bytes: &[u8], mode: PythonMode, grant: PythonMode, fake: &Fake) -> PythonRun {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("editable")
    };
    let list = grant
        .needs(draft.editor().document(), &interpreter())
        .unwrap();
    let consent = ConfirmedPython::for_mode(run_key(bytes), grant, list);
    request(bytes, |r| {
        let empty = HashMap::new();
        let r = if matches!(mode, PythonMode::Try(_)) {
            Request {
                inputs: &empty,
                ..r
            }
        } else {
            r
        };
        run_python(r, Host::default(), mode, consent, fake, &|_| {})
    })
}

#[test]
fn identical_needs_do_not_authorize_another_mode_or_target() {
    let bytes = tried(1);
    let fake = Fake::default();
    for grant in [
        PythonMode::Whole,
        PythonMode::UpTo(id("attempt")),
        PythonMode::Try(id("py")),
    ] {
        let done = bounded(&bytes, PythonMode::UpTo(id("py")), grant, &fake);
        assert_eq!(done.failure, Some(PythonFailure::Refused));
        assert!(done.report.events.is_empty());
    }
    assert_eq!(fake.calls.get(), 0);
    let mode = PythonMode::UpTo(id("attempt"));
    let fake = Fake {
        answer: |_| Err(PythonFailure::Uncertain),
        ..Fake::default()
    };
    let done = bounded(&bytes, mode.clone(), mode.clone(), &fake);
    assert_eq!(done.failure, Some(PythonFailure::Uncertain));
    assert!(done.report.caught.is_empty() && !done.part.unwrap().reached);
    let done = bounded(&tried(2), mode.clone(), mode, &fake);
    assert_eq!(
        done.report.terminal,
        Terminal::Rejected(Failure::NotRepeatable)
    );
    assert_eq!(fake.calls.get(), 1);
}

#[test]
fn bounded_branch_in_loop_runs_only_the_first_round_and_trial_uses_examples() {
    let split = step(
        "split",
        "text.split",
        json!({"text":literal("Text",json!("a,b")),
        "delimiter":literal("Text",json!(","))}),
        json!({"parts":"parts"}),
    );
    let other = |name: &str| {
        let mut node = python();
        node["id"] = json!(name);
        node
    };
    let branch = json!({"id":"choice","kind":"if","version":2,"condition":literal("Boolean",json!(true)),
        "then":[python(),other("later")],"else":[other("skipped")]});
    let bytes = wire(
        &[
            ("source", "Text", "input"),
            ("result", "Text", "output"),
            ("parts", "List", "local"),
            ("word", "Text", "local"),
        ],
        vec![
            split,
            each("loop", "parts", "word", vec![branch, other("tail")]),
            other("outside"),
        ],
    );
    let all = needs(&bytes);
    assert_eq!(all.len(), 5);
    assert!(all[..4].iter().all(|need| need.may_run) && !all[4].may_run);
    let fake = Fake::default();
    let mode = PythonMode::UpTo(id("py"));
    let done = bounded(&bytes, mode.clone(), mode, &fake);
    let part = done.part.unwrap();
    assert_eq!(done.report.terminal, Terminal::Succeeded);
    assert!(part.reached);
    assert_eq!(part.rounds, [(id("loop"), 2)]);
    assert_eq!(fake.calls.get(), 1);
    let fake = Fake {
        answer: |read| {
            assert_eq!(read.node, &id("skipped"));
            assert_eq!(
                read.script.inputs,
                [("value".into(), Data::Text("Sample".into()))]
            );
            Ok(report(Ok(vec![Data::Text("SAMPLE".into())])))
        },
        ..Fake::default()
    };
    let mode = PythonMode::Try(id("skipped"));
    let done = bounded(&bytes, mode.clone(), mode, &fake);
    assert_eq!(done.report.terminal, Terminal::Succeeded);
    assert!(done
        .report
        .events
        .iter()
        .all(|event| event.node == id("skipped")));
    assert_eq!(fake.calls.get(), 1);
}

#[test]
fn python_integer_range_survives_catch_without_dispatch() {
    let mut node = python();
    node["inputs"]["script"]["value"]["value"]["inputs"][0]["type"] = json!("Integer");
    let bytes = wire(
        &[("source", "Integer", "input"), ("result", "Text", "output")],
        vec![inside_try(node)],
    );
    let fake = Fake::default();
    let consent = ConfirmedPython::after_consent(run_key(&bytes), needs(&bytes));
    let done = request(&bytes, |r| {
        run_with_python(
            Request {
                inputs: &HashMap::from([(id("source"), Value::Integer(i64::MAX))]),
                ..r
            },
            Host::default(),
            consent,
            &fake,
            &|_| {},
        )
    });
    assert_eq!(fake.calls.get(), 0);
    assert_eq!(
        done.report.caught[0].script_problem,
        Some(Problem::PythonInexactNumber("value".into()))
    );
}
