use super::*;
use lensweft_connections::{
    Connection, ConnectionId, ConnectionStore, Host as Server, MemoryStore, Method,
    SavedConnection, Secret,
};
use lensweft_editor::script::{Given, Returned, SCRIPT_STEP, ScriptSetting};
use lensweft_web::{Address, Answer, Limits, WebError, WireAnswer};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

const WEB_SERVER: &str = "orders.example.invalid";
const WEB_OTHER_SERVER: &str = "stock.example.invalid";
const WEB_ACCOUNT: &str = "Workshop service";
const WEB_STATIC_PATH: &str = "/orders?month=December";
const WEB_NEXT_PATH: &str = "/stock?item=paper";
const WEB_OUTPUT: &str = r#"[{"item":"Paper","stock":24}]"#;
static WEB_REQUESTS: Mutex<Vec<(String, String, bool)>> = Mutex::new(Vec::new());

fn web_id(raw: &str) -> Id {
    Id::new(raw).unwrap()
}

fn fake_connection() -> SavedConnection {
    SavedConnection::new(
        Connection::new(
            ConnectionId::new("workshop").unwrap(),
            Server::read(WEB_SERVER).unwrap(),
            Method::Bearer,
        )
        .unwrap(),
        WEB_ACCOUNT.into(),
    )
    .unwrap()
}

fn fake_sign_in() -> Zeroizing<String> {
    Zeroizing::new(["fixture", "opaque", "value"].join("_"))
}

fn fake_get<'a>(
    address: &Address,
    auth: Option<(&'a Connection, &'a Secret)>,
    _: Limits,
    stopped: &dyn Fn() -> bool,
) -> Result<WireAnswer<'a>, WebError> {
    let target = address.target();
    WEB_REQUESTS
        .lock()
        .unwrap()
        .push((address.host().to_string(), target.clone(), auth.is_some()));
    if target == "/hold" {
        let end = std::time::Instant::now() + Duration::from_secs(3);
        while !stopped() && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(2));
        }
        return Err(if stopped() {
            WebError::Stopped
        } else {
            WebError::TimedOut
        });
    }
    let bytes = if auth.is_some() {
        // Fake a service echo. The bound runtime sanitizes it before publication.
        format!("{WEB_NEXT_PATH}?echo={}", fake_sign_in().as_str()).into_bytes()
    } else {
        WEB_OUTPUT.as_bytes().to_vec()
    };
    Ok(WireAnswer::new(
        Answer {
            status: 200,
            content_type: None,
            redirect: None,
            bytes,
        },
        auth,
    ))
}

fn web_host() -> web_run::FakeWeb {
    let connection = fake_connection();
    let store = Arc::new(MemoryStore::default());
    store
        .save(&connection, Some(&Secret::new(fake_sign_in()).unwrap()))
        .unwrap();
    web_run::FakeWeb {
        store,
        send: fake_get,
    }
}

fn http_action(host: &str, path: Input, connection: bool, output: &str) -> Action {
    let mut bindings = Bindings {
        inputs: [
            ("host".into(), Input::Text(host.into())),
            ("path".into(), path),
        ]
        .into(),
        outputs: [("text".into(), web_id(output))].into(),
    };
    if connection {
        bindings
            .inputs
            .insert("connection".into(), Input::Text("workshop".into()));
    }
    Action::catalog(
        lensweft_catalog::HTTP_REQUEST_ID,
        lensweft_catalog::HTTP_GET_VERSION,
        bindings,
    )
    .unwrap()
}

fn web_fixture(held: bool) -> Draft {
    let mut body = vec![Node::Action {
        id: web_id("read_orders"),
        action: http_action(
            WEB_SERVER,
            Input::Text(if held { "/hold" } else { WEB_STATIC_PATH }.into()),
            !held,
            "response_path",
        ),
    }];
    if !held {
        body.push(Node::Action {
            id: web_id("record_path"),
            action: Action::catalog(
                "system.log",
                1,
                Bindings {
                    inputs: [("message".into(), Input::Variable(web_id("response_path")))].into(),
                    ..Bindings::default()
                },
            )
            .unwrap(),
        });
        body.push(Node::Action {
            id: web_id("read_stock"),
            action: http_action(
                WEB_OTHER_SERVER,
                Input::Variable(web_id("response_path")),
                false,
                "response_text",
            ),
        });
        body.push(Node::Action {
            id: web_id("parse_stock"),
            action: Action::catalog(
                "data.parse_json",
                1,
                Bindings {
                    inputs: [("text".into(), Input::Variable(web_id("response_text")))].into(),
                    outputs: [("value".into(), web_id("response_json"))].into(),
                },
            )
            .unwrap(),
        });
        let script = ScriptSetting {
            code: "return { table: input.rows };".into(),
            inputs: vec![Given {
                name: "rows".into(),
                variable: web_id("response_json"),
                ty: Scalar::Json,
            }],
            results: vec![Returned {
                name: "table".into(),
                ty: Scalar::DataTable,
                columns: vec!["item".into(), "stock".into()],
            }],
            seconds: 10,
        };
        body.push(Node::Action {
            id: web_id("stock_as_table"),
            action: Action::catalog(
                SCRIPT_STEP.0,
                SCRIPT_STEP.1,
                Bindings {
                    inputs: [("script".into(), Input::Json(script.setting().unwrap()))].into(),
                    outputs: [("table".into(), web_id("response_table"))].into(),
                },
            )
            .unwrap(),
        });
    }
    let vars = [
        ("response_path", "Request path", Scalar::Text),
        ("response_text", "Response text", Scalar::Text),
        ("response_json", "Response JSON", Scalar::Json),
        ("response_table", "Stock table", Scalar::DataTable),
    ]
    .into_iter()
    .map(|(id, name, ty)| Variable {
        id: web_id(id),
        name: name.into(),
        scope: Scope::Output,
        ty,
    })
    .collect();
    let workflow =
        WorkflowDocument::with_variables(web_id("workshop_orders"), 0, body, vars).unwrap();
    let mut draft = Draft::new(WorkflowDraft::new(
        "Workshop orders",
        EditorSession::new(workflow),
    ));
    draft.view = View::Steps;
    draft.selected = Some(web_id("read_orders"));
    draft
}

fn configure_web(
    studio: &mut Studio,
    held: bool,
    locale: Locale,
    dark: bool,
    w: &mut Window,
    cx: &mut Context<Studio>,
) {
    studio.locale = locale;
    studio.apply_theme(dark, cx);
    studio.replace_document(Document::Editable(Box::new(web_fixture(held))), "", w, cx);
    studio.fake_web = Some(web_host());
    w.activate_window();
    w.focus(&studio.focus, cx);
    cx.notify();
}

fn web_draw(test: &mut VisualTestContext) {
    test.run_until_parked();
    test.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });
}

#[track_caller]
fn web_wait(test: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let end = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        test.executor().advance_clock(Duration::from_millis(20));
        web_draw(test);
        if done(test) {
            return;
        }
        assert!(
            std::time::Instant::now() < end,
            "HTTP run did not reach its expected state"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[gpui::test]
fn web_studio_refuses_replacement_during_consent(app: &mut TestAppContext) {
    app.update(|cx| {
        crate::ui::init_studio_kit(cx);
        crate::ui::prompt::install(cx);
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, test) = app.add_window_view(|w, cx| Studio::with_preferences(w, cx, Err(())));
    test.simulate_resize(size(px(1440.), px(900.)));
    studio.update_in(test, |s, w, cx| {
        configure_web(s, false, Locale::En, false, w, cx);
        s.fake_web.as_mut().unwrap().send = |_, _, _, _| panic!("stale consent dispatched");
        s.refresh_web_catalog(cx);
        s.fake_web.as_mut().unwrap().store = web_host().store;
        s.refresh_web_catalog(cx);
    });
    web_draw(test);
    test.simulate_keystrokes("ctrl-f5");
    web_wait(test, |test| test.debug_bounds("prompt-card").is_some());
    studio.read_with(test, |s, _| {
        let store = s.web_store().unwrap();
        let current = store.list().unwrap().pop().unwrap();
        assert_eq!(s.web_catalog.entries[0].connection(), current.connection());
        store
            .save(&current, Some(&Secret::new(fake_sign_in()).unwrap()))
            .unwrap();
    });
    crate::ui::prompt::arm_for_test(test);
    test.simulate_keystrokes("tab enter");
    web_wait(test, |test| {
        studio.read_with(test, |s, _| s.in_memory.is_none())
    });
    studio.read_with(test, |s, _| {
        assert_eq!(s.in_memory_generation, 0);
        assert!(matches!(&s.status, Notice::Detail(text) if text.contains("connection changed")));
    });
}

#[gpui::test]
fn web_studio_consent_cancel_stale_partial_and_stop(app: &mut TestAppContext) {
    app.update(|cx| {
        crate::ui::init_studio_kit(cx);
        crate::ui::prompt::install(cx);
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, test) = app.add_window_view(|w, cx| Studio::with_preferences(w, cx, Err(())));
    test.simulate_resize(size(px(1440.), px(900.)));
    test.simulate_accessibility_activation();
    let requests = || WEB_REQUESTS.lock().unwrap().clone();
    for (locale, dark) in [(Locale::En, false), (Locale::Vi, true)] {
        studio.update_in(test, |s, w, cx| {
            configure_web(s, false, locale, dark, w, cx)
        });
        web_draw(test);
        let before = studio.read_with(test, |s, _| s.document.editable().unwrap().workflow_bytes());
        studio.update_in(test, |s, w, c| s.refresh_check(w, c));
        studio.read_with(test, |s, _| {
            let draft = s.document.editable().unwrap();
            let wire = draft.portable_test_wire().unwrap();
            let key = RunKey {
                workflow_id: draft.document().id().clone(),
                revision: draft.document().revision(),
                revision_hash: Sha256::digest(&wire).into(),
                generation: 1,
            };
            let needs = runtime_v1::web_needs(draft.document());
            assert!(matches!(
                web_run::WebRun::prepare(s, key.clone(), needs.clone(), &[], &[fake_connection()]),
                Err(runtime_v1::WebProblem::Refused(
                    runtime_v1::WebRefusal::ConnectionChanged
                ))
            ));
            let catalog = s.web_store().unwrap().list().unwrap();
            let (confirmed, _) = web_run::WebRun::prepare(s, key, needs, &[], &catalog).unwrap();
            let confirmed = confirmed.host(&|| false).unwrap();
            let request = Request {
                workflow: &wire,
                workflow_id: draft.document().id(),
                revision: draft.document().revision(),
                revision_hash: Sha256::digest(&wire).into(),
                generation: 1,
                inputs: &HashMap::new(),
                control: &lensweft_wait::StopSignal::default().control(),
                deadline: Deadline::after(Duration::from_secs(1)).unwrap(),
            };
            let preview = runtime_v1::preview_step(
                request,
                Host {
                    web: Some(&confirmed),
                    ..Host::default()
                },
                &web_id("read_orders"),
                1,
                &mut runtime_v1::StepPreview::default(),
                &|_| {},
            );
            assert!(!preview.reached);
        });
        assert!(requests().is_empty());
        test.simulate_keystrokes("ctrl-f5");
        web_draw(test);
        assert!(test.debug_bounds("prompt-card").is_some());
        test.update(|w, _| {
            let tree = w.debug_a11y_tree_json().unwrap();
            assert!(tree.contains(&format!("GET https://{WEB_SERVER}{WEB_STATIC_PATH}")));
            assert!(tree.contains(&format!("GET https://{WEB_OTHER_SERVER}")));
            assert!(tree.contains(WEB_ACCOUNT));
            assert!(tree.contains(locale.label(Msg::Source(
                "Path made from this workflow’s data",
                "Đường dẫn tạo từ dữ liệu của quy trình này"
            ))));
            assert!(!tree.contains(fake_sign_in().as_str()));
        });
        assert!(requests().is_empty());
        test.simulate_keystrokes("enter");
        web_draw(test);
        assert!(test.debug_bounds("prompt-card").is_none());
        assert!(requests().is_empty());
        studio.read_with(test, |s, _| assert!(s.last_report().is_none()));
        test.simulate_keystrokes("ctrl-f5");
        web_draw(test);
        assert!(test.debug_bounds("prompt-card").is_some());
        crate::ui::prompt::arm_for_test(test);
        test.simulate_keystrokes("tab enter");
        web_wait(test, |test| {
            test.debug_bounds("run-results-status").is_some()
        });
        let sent = requests();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0], (WEB_SERVER.into(), WEB_STATIC_PATH.into(), true));
        assert_eq!(sent[1].0, WEB_OTHER_SERVER);
        assert!(sent[1].1.starts_with(WEB_NEXT_PATH));
        assert!(!sent[1].1.contains(fake_sign_in().as_str()));
        assert!(!sent[1].2);
        test.update(|w, cx| {
            let s = studio.read(cx);
            let report = s.last_report().unwrap();
            assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
            assert_eq!(report.log.entries.len(), 1);
            assert!(!report.log.entries[0].text.contains(fake_sign_in().as_str()));
            assert!(report.outputs.iter().any(
                |(id, value)| id == &web_id("response_json") && matches!(value, Value::Json(_))
            ));
            let Some((_, Value::Table(table))) = report
                .outputs
                .iter()
                .find(|(id, _)| id == &web_id("response_table"))
            else {
                panic!("Stock table missing");
            };
            assert_eq!(table.rows().len(), 1);
            assert_eq!(table.rows()[0].cells(), ["Paper", "24"]);
            let tree = w.debug_a11y_tree_json().unwrap();
            assert!(!tree.contains(fake_sign_in().as_str()));
            let wire = s.document.editable().unwrap().workflow_bytes();
            assert!(!String::from_utf8_lossy(&wire).contains(fake_sign_in().as_str()));
            assert_eq!(wire, before);
        });
        test.simulate_keystrokes("escape");
        web_draw(test);
        WEB_REQUESTS.lock().unwrap().clear();
    }

    // A press on Stop may arrive just after a run ends.
    test.executor().advance_clock(Duration::from_secs(1));
    studio.update_in(test, |s, w, cx| {
        s.run_as(Reach::UpTo(web_id("read_orders")), None, w, cx)
    });
    web_wait(test, |test| test.debug_bounds("prompt-card").is_some());
    assert!(requests().is_empty());
    test.update(|w, _| {
        let tree = w.debug_a11y_tree_json().unwrap();
        assert!(tree.contains(&format!("GET https://{WEB_SERVER}{WEB_STATIC_PATH}")));
        assert!(!tree.contains(&format!("GET https://{WEB_OTHER_SERVER}")));
    });
    studio.update_in(test, |s, _, _| {
        let draft = s.document.editable_mut().unwrap();
        let target = draft.binding_target().unwrap();
        let Action::Catalog(action) = http_action(
            WEB_SERVER,
            Input::Text("/revised".into()),
            true,
            "response_path",
        ) else {
            unreachable!()
        };
        assert!(
            draft
                .set_saved_step(&target, lensweft_editor::Binding::Catalog(action))
                .unwrap()
        );
    });
    crate::ui::prompt::arm_for_test(test);
    test.simulate_keystrokes("tab enter");
    web_draw(test);
    assert!(requests().is_empty());
    studio.read_with(test, |s, _| {
        assert!(
            !s.in_memory
                .as_ref()
                .is_some_and(|panel| panel.active.is_some())
        )
    });

    studio.update_in(test, |s, w, cx| {
        configure_web(s, false, Locale::En, false, w, cx);
        s.run_as(Reach::UpTo(web_id("read_orders")), None, w, cx);
    });
    web_wait(test, |test| test.debug_bounds("prompt-card").is_some());
    assert!(requests().is_empty());
    crate::ui::prompt::arm_for_test(test);
    test.simulate_keystrokes("tab enter");
    web_wait(test, |test| {
        test.debug_bounds("run-results-status").is_some()
    });
    assert_eq!(
        requests(),
        [(WEB_SERVER.into(), WEB_STATIC_PATH.into(), true)]
    );
    studio.read_with(test, |s, _| {
        assert_eq!(
            s.last_report().unwrap().terminal,
            runtime_v1::Terminal::Succeeded
        )
    });
    WEB_REQUESTS.lock().unwrap().clear();

    studio.update_in(test, |s, w, cx| {
        configure_web(s, true, Locale::En, false, w, cx)
    });
    web_draw(test);
    test.simulate_keystrokes("ctrl-f5");
    web_draw(test);
    crate::ui::prompt::arm_for_test(test);
    test.simulate_keystrokes("tab enter");
    web_wait(test, |_| !requests().is_empty());
    assert!(test.debug_bounds("web-stop-notice").is_some());
    let stop = test.debug_bounds("runtime-v1-toolbar-stop").unwrap();
    test.simulate_click(stop.center(), Modifiers::default());
    web_wait(test, |test| {
        test.debug_bounds("run-results-status").is_some()
    });
    studio.read_with(test, |s, _| {
        assert_eq!(
            s.last_report().unwrap().terminal,
            runtime_v1::Terminal::Stopped
        )
    });
    assert_eq!(requests().len(), 1);
}

#[test]
fn web_studio_problems_have_both_locales() {
    use lensweft_connections::Refused;
    use runtime_v1::{WebProblem as P, WebRefusal};
    let problems = [
        P::Refused(WebRefusal::NotConfirmed),
        P::Refused(WebRefusal::NoConnection),
        P::Refused(WebRefusal::ConnectionChanged),
        P::Refused(WebRefusal::TooManyRequestsEnding),
        P::Address,
        P::Status(429),
        P::NotText,
    ];
    let errors = [
        WebError::Refused(Refused::Address),
        WebError::Refused(Refused::OtherHost),
        WebError::Refused(Refused::Secret),
        WebError::NoSuchHost,
        WebError::NoConnection,
        WebError::Certificate,
        WebError::ClientCertificate,
        WebError::TimedOut,
        WebError::TooLarge,
        WebError::UnknownEnd,
        WebError::Packed,
        WebError::Stopped,
        WebError::TooManyRequestsEnding,
        WebError::System(1),
    ];
    for problem in problems
        .into_iter()
        .chain(errors.into_iter().map(P::Failed))
    {
        let en = web_run::problem(problem, Locale::En);
        let vi = web_run::problem(problem, Locale::Vi);
        assert!(!en.is_empty() && !vi.is_empty() && en != vi);
        assert!(!en.contains(fake_sign_in().as_str()) && !vi.contains(fake_sign_in().as_str()));
    }
}

#[gpui::test]
fn web_studio_discloses_request_bound_through_a_loop_call(app: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use serde_json::json;
    let flow = json!({
        "schema_version":1,"workflow_id":"repeated_get","name":"Get a set of records",
        "revision":0,"resources":[],"layout":{"positions":{}},
        "variables":[
            {"id":"paths","name":"Paths","type":"List","scope":"local"},
            {"id":"item","name":"Path","type":"Text","scope":"local"}
        ],
        "subflows":[{"id":"read","name":"Read one record","layout":{"positions":{}},
            "variables":[
                {"id":"path","name":"Path","type":"Text","scope":"input"},
                {"id":"text","name":"Text","type":"Text","scope":"local"}
            ],
            "body":[{"id":"get","kind":"action","action":"http.request","version":2,
                "inputs":{
                    "host":{"kind":"literal","value":{"type":"Text","value":WEB_SERVER}},
                    "path":{"kind":"variable","id":"path"}
                },"outputs":{"text":"text"}}]
        }],
        "body":[
            super::loop_split("make_paths", "paths", "/one,/two"),
            {"id":"repeat","kind":"for_each","items":"paths","item":"item","body":[
                {"id":"call","kind":"call","version":1,"subflow":"read",
                    "inputs":{"path":{"kind":"variable","id":"item"}},"outputs":{}}
            ]}
        ]
    });
    let wire = serde_json::to_vec(&flow).unwrap();
    let OpenedWorkflow::Editable(draft) = decode(&wire).unwrap() else {
        panic!("editable HTTP loop fixture");
    };
    let (studio, test) = app.add_window_view(|w, cx| Studio::with_preferences(w, cx, Err(())));
    studio.update_in(test, |s, w, cx| {
        s.replace_document(Document::Editable(Box::new(Draft::new(draft))), "", w, cx);
        for (locale, phrase) in [
            (Locale::En, "up to 1,000 requests"),
            (Locale::Vi, "tối đa 1.000 yêu cầu"),
        ] {
            s.locale = locale;
            let draft = s.document.editable().unwrap();
            let key = RunKey {
                workflow_id: draft.document().id().clone(),
                revision: draft.document().revision(),
                revision_hash: Sha256::digest(&wire).into(),
                generation: 1,
            };
            let (_, detail) = web_run::WebRun::prepare(
                s,
                key.clone(),
                runtime_v1::web_needs(draft.document()),
                &[],
                &[],
            )
            .unwrap();
            assert!(detail.contains("Read one record"));
            assert!(detail.contains(phrase));
            let call = web_id("call");
            let cut = draft.document().up_to(&call).unwrap();
            let once = runtime_v1::partial_ancestors(&cut, &call);
            let (_, detail) =
                web_run::WebRun::prepare(s, key, runtime_v1::web_needs(&cut), &once, &[]).unwrap();
            assert!(detail.contains("Read one record"));
            assert!(!detail.contains(phrase));
        }
    });
}

#[gpui::test]
fn web_studio_uses_one_consent_for_get_and_python(app: &mut TestAppContext) {
    use lensweft_editor::script::PYTHON_STEP;
    use lensweft_script::Data;
    use runtime_v1::{PythonDispatch, PythonFailure, PythonHost, PythonInterpreter};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static GETS: AtomicUsize = AtomicUsize::new(0);

    struct Python(PythonInterpreter, AtomicUsize);
    impl PythonHost for Python {
        fn interpreter(&self) -> &PythonInterpreter {
            &self.0
        }

        fn execute(
            &self,
            dispatch: PythonDispatch<'_>,
            _: &dyn Fn() -> bool,
        ) -> Result<lensweft_script::Report, PythonFailure> {
            self.1.fetch_add(1, Ordering::Relaxed);
            let [(name, Data::Text(body))] = dispatch.script.inputs.as_slice() else {
                panic!("Python should receive a response");
            };
            assert_eq!(name, "body");
            Ok(lensweft_script::Report {
                outcome: Ok(vec![Data::Text(body.clone())]),
                logs: vec![],
                logs_cut: false,
            })
        }
    }

    fn respond<'a>(
        _: &Address,
        auth: Option<(&'a Connection, &'a Secret)>,
        _: Limits,
        _: &dyn Fn() -> bool,
    ) -> Result<WireAnswer<'a>, WebError> {
        GETS.fetch_add(1, Ordering::Relaxed);
        Ok(WireAnswer::new(
            Answer {
                status: 200,
                content_type: None,
                redirect: None,
                bytes: WEB_OUTPUT.as_bytes().to_vec(),
            },
            auth,
        ))
    }

    let python = Arc::new(Python(
        PythonInterpreter {
            path: "/example/python.exe".into(),
            version: [3, 13, 7],
            file_id: [7; 24],
        },
        AtomicUsize::new(0),
    ));
    let script = ScriptSetting {
        code: "output = {'echo': input['body']}".into(),
        inputs: vec![Given {
            name: "body".into(),
            variable: web_id("response"),
            ty: Scalar::Text,
        }],
        results: vec![Returned {
            name: "echo".into(),
            ty: Scalar::Text,
            columns: vec![],
        }],
        seconds: 10,
    };
    let workflow = WorkflowDocument::with_variables(
        web_id("mixed_run"),
        0,
        vec![
            Node::Action {
                id: web_id("get"),
                action: http_action(
                    WEB_SERVER,
                    Input::Text(WEB_STATIC_PATH.into()),
                    false,
                    "response",
                ),
            },
            Node::Action {
                id: web_id("python"),
                action: Action::catalog(
                    PYTHON_STEP.0,
                    PYTHON_STEP.1,
                    Bindings {
                        inputs: [("script".into(), Input::Json(script.setting().unwrap()))].into(),
                        outputs: [("echo".into(), web_id("reply"))].into(),
                    },
                )
                .unwrap(),
            },
        ],
        vec![
            Variable {
                id: web_id("response"),
                name: "Response".into(),
                scope: Scope::Local,
                ty: Scalar::Text,
            },
            Variable {
                id: web_id("reply"),
                name: "Reply".into(),
                scope: Scope::Output,
                ty: Scalar::Text,
            },
        ],
    )
    .unwrap();
    let mut draft = Draft::new(WorkflowDraft::new(
        "Read and process",
        EditorSession::new(workflow),
    ));
    draft.view = View::Steps;
    draft.selected = Some(web_id("python"));
    app.update(|cx| {
        crate::ui::init_studio_kit(cx);
        crate::ui::prompt::install(cx);
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, test) = app.add_window_view(|w, cx| Studio::with_preferences(w, cx, Err(())));
    test.simulate_resize(size(px(1440.), px(900.)));
    test.simulate_accessibility_activation();
    studio.update_in(test, |s, w, cx| {
        s.replace_document(Document::Editable(Box::new(draft)), "", w, cx);
        s.fake_web = Some(web_run::FakeWeb {
            send: respond,
            ..web_host()
        });
        s.fake_python = Some(python.clone());
        s.python_choice.selected = Some(python.0.clone());
        w.activate_window();
        w.focus(&s.focus, cx);
    });
    web_draw(test);
    let click = |test: &mut VisualTestContext, selector| {
        let bounds = test
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing {selector}"));
        test.simulate_click(bounds.center(), Modifiers::default());
        for _ in 0..3 {
            web_draw(test);
            test.update(|w, c| w.simulate_next_frame(c));
        }
    };
    // The chosen step shows its form already; this goes into it.
    studio.update_in(test, |s, w, c| s.edit_step(w, c));
    web_draw(test);
    web_draw(test);
    click(test, "script-try");
    web_wait(test, |test| test.debug_bounds("prompt-card").is_some());
    test.update(|w, _| {
        let tree = w.debug_a11y_tree_json().unwrap();
        assert!(tree.contains("Try only this step"));
        assert!(!tree.contains(WEB_SERVER));
    });
    crate::ui::prompt::arm_for_test(test);
    click(test, "prompt-answer-1");
    assert!(test.debug_bounds("prompt-card").is_none());
    studio.read_with(test, |s, _| assert_eq!(s.in_memory_generation, 1));
    web_wait(test, |test| test.debug_bounds("script-answer").is_some());
    assert_eq!(GETS.load(Ordering::Relaxed), 0);
    assert_eq!(python.1.load(Ordering::Relaxed), 1);

    studio.update_in(test, |s, w, c| s.close_picker(w, c));
    web_draw(test);
    studio.update_in(test, |s, w, c| {
        s.run_as(Reach::UpTo(web_id("python")), None, w, c)
    });
    web_wait(test, |test| test.debug_bounds("prompt-card").is_some());
    test.update(|w, _| {
        let tree = w.debug_a11y_tree_json().unwrap();
        assert!(tree.contains("Allow Python and web requests?"));
        assert!(tree.contains(WEB_SERVER));
        assert!(tree.contains("python.exe"));
        assert!(tree.contains("Run up to this step"));
    });
    assert_eq!(GETS.load(Ordering::Relaxed), 0);
    assert_eq!(python.1.load(Ordering::Relaxed), 1);
    crate::ui::prompt::arm_for_test(test);
    test.simulate_keystrokes("tab enter");
    web_wait(test, |test| {
        test.debug_bounds("run-results-status").is_some()
    });
    assert_eq!(GETS.load(Ordering::Relaxed), 1);
    assert_eq!(python.1.load(Ordering::Relaxed), 2);
    assert!(test.debug_bounds("prompt-card").is_none());
    studio.read_with(test, |s, _| {
        let report = s.last_report().unwrap();
        assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
        assert!(
            report
                .outputs
                .iter()
                .any(|(id, value)| id.as_str() == "reply"
                    && matches!(value, Value::Text(text) if text == WEB_OUTPUT))
        );
    });
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "renders native GPUI frames with the local GPU lane"]
fn web_studio_capture_native() {
    let output = std::path::PathBuf::from(
        std::env::var_os("LENSWEFT_CAPTURE_DIR").expect("set evidence directory"),
    );
    let platform = gpui_platform::current_platform(true);
    let mut cx = gpui::HeadlessAppContext::with_platform(
        platform.text_system(),
        Arc::new(crate::style::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| {
        crate::ui::init_studio_kit(cx);
        crate::ui::prompt::install(cx);
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    fn frame(
        cx: &mut gpui::HeadlessAppContext,
        window: gpui::WindowHandle<Studio>,
        output: &std::path::Path,
        name: &str,
        size: (u32, u32),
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
        assert_eq!(png.dimensions(), size);
        let first = *png.get_pixel(0, 0);
        assert!(png.pixels().any(|pixel| *pixel != first));
        png.save(output.join(format!("{name}.png"))).unwrap();
    }
    let entry = crate::catalog::registered_entry(
        lensweft_catalog::HTTP_REQUEST_ID,
        lensweft_catalog::HTTP_GET_VERSION,
    )
    .unwrap();
    for (width, height) in [(1440, 900), (1280, 720)] {
        for (locale, dark, theme) in [
            (Locale::En, false, "en-light"),
            (Locale::Vi, true, "vi-dark"),
        ] {
            let name = format!("{theme}-{width}x{height}");
            let dimensions = (width, height);
            let window = cx
                .open_window(size(px(width as f32), px(height as f32)), |w, cx| {
                    cx.new(|cx| Studio::with_preferences(w, cx, Err(())))
                })
                .unwrap();
            cx.simulate_window_scale_factor_change(window.into(), 1.0);
            window
                .update(&mut cx, |s, w, cx| {
                    configure_web(s, false, locale, dark, w, cx)
                })
                .unwrap();
            cx.run_until_parked();
            window
                .update(&mut cx, |s, w, cx| {
                    let restore = s.focus.clone();
                    s.edit_every_field(entry, restore, w, cx);
                })
                .unwrap();
            frame(
                &mut cx,
                window,
                &output,
                &format!("{name}-form"),
                dimensions,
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
                dimensions,
            );
        }
    }
}

#[gpui::test]
fn web_studio_cancels_pending_catalog_with_escape(app: &mut TestAppContext) {
    app.update(|cx| {
        crate::ui::init_studio_kit(cx);
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, test) = app.add_window_view(|w, cx| Studio::with_preferences(w, cx, Err(())));
    test.simulate_resize(size(px(1440.), px(900.)));
    test.simulate_accessibility_activation();
    studio.update_in(test, |s, w, cx| {
        configure_web(s, false, Locale::En, false, w, cx);
    });
    web_draw(test);
    // Do not pump the executor until after Escape. The list is still pending.
    studio.update_in(test, |s, w, cx| {
        let restore = s.focus.clone();
        s.manage_web_connections(&restore, w, cx);
        assert!(s.web_manager.is_some());
    });
    test.update(|w, cx| {
        w.refresh();
        w.draw(cx).clear(cx);
    });
    assert!(test.debug_bounds("connection-wait").is_some());
    let announced = test.update(|w, cx| {
        let tree = w.debug_a11y_tree_json().unwrap();
        w.dispatch_keystroke(gpui::Keystroke::parse("escape").unwrap(), cx);
        assert!(studio.read(cx).web_manager.is_none());
        assert!(!studio.read(cx).file_busy);
        tree.contains("Checking saved connections")
    });
    assert!(announced, "the loading status has an accessible name");
    web_draw(test);
    studio.read_with(test, |s, _| {
        assert!(s.web_manager.is_none());
        assert_eq!(s.web_catalog.entries.len(), 1);
    });
}
