//! Web host scripts, plus a loopback TLS fixture on hosted Windows.
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;
#[cfg(windows)]
#[path = "support/web_tls.rs"]
mod web_tls;

use lensweft_editor::workflow::{decode, OpenedWorkflow};
use lensweft_runtime::runtime_v1::*;
use lensweft_wait::{Deadline, StopSignal};
use lensweft_web::{Answer, Limits, WebError};
use serde_json::{json, Value as Json};
use std::{
    cell::RefCell,
    collections::HashMap,
    time::{Duration, Instant},
};
use tables::*;

const VARIABLES: [(&str, &str, &str); 4] = [
    ("path", "Text", "input"),
    ("got", "Text", "output"),
    ("next", "Text", "local"),
    ("more", "Text", "output"),
];

fn text(text: &str) -> Json {
    literal("Text", json!(text))
}

fn get(node: &str, path: Json, more: Json, to: &str) -> Json {
    let mut inputs = json!({"host":text("api.example.com"),"path":path});
    for (key, value) in more.as_object().unwrap() {
        inputs[key] = value.clone();
    }
    let mut step = step(node, "http.request", inputs, json!({"text":to}));
    step["version"] = json!(2);
    step
}

fn simple(path: &str) -> Vec<u8> {
    wire(&VARIABLES, vec![get("get", text(path), json!({}), "got")])
}

fn tried(body: Json, attempts: u32) -> Json {
    json!({
        "id":"try","kind":"try","version":1,"attempts":attempts,"wait_seconds":0,
        "body":[body],"catch":[]
    })
}

type Script = Result<(u16, &'static str), WebProblem>;

#[derive(Default)]
struct Web {
    script: RefCell<Vec<Script>>,
    /// Every request that was made: the calls and the step, the address and the
    /// connection.
    sent: RefCell<Vec<String>>,
    asked: RefCell<Vec<String>>,
    deadlines: RefCell<Vec<Deadline>>,
    limits: RefCell<Vec<Limits>>,
    refuses: Option<WebRefusal>,
    takes: Duration,
    stops: Option<StopSignal>,
}

fn line(calls: &[lensweft_editor::Id], node: &lensweft_editor::Id) -> String {
    let way = calls.iter().chain([node]).map(|id| id.as_str());
    way.collect::<Vec<_>>().join("/")
}

impl WebHost for Web {
    fn grants(&self, run: &RunKey, claim: WebClaim<'_>) -> Result<(), WebRefusal> {
        assert_eq!(run.generation, 3);
        let place = line(claim.calls, claim.node);
        let key = claim.connection.map(|id| id.as_str());
        let asked = format!("{place} {} {key:?} {:?}", claim.server, claim.path);
        self.asked.borrow_mut().push(asked);
        self.deadlines.borrow_mut().push(claim.deadline);
        self.refuses.map_or(Ok(()), Err)
    }

    fn get(
        &self,
        read: WebRead<'_>,
        limits: Limits,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Answer, WebProblem> {
        let place = line(read.calls, read.node);
        let key = read.connection.map(|id| id.as_str());
        let sent = format!("{place} {} {key:?}", read.address.as_str());
        self.sent.borrow_mut().push(sent);
        self.limits.borrow_mut().push(limits);
        if let Some(stop) = &self.stops {
            stop.stop();
        }
        let began = Instant::now();
        while began.elapsed() < self.takes {
            if stopped() {
                return Err(WebError::Stopped.into());
            }
            if began.elapsed() > limits.time {
                return Err(WebError::TimedOut.into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let (status, text) = self.script.borrow_mut().remove(0)?;
        Ok(Answer {
            status,
            content_type: Some("application/json".into()),
            redirect: None,
            bytes: text.into(),
        })
    }
}

impl Web {
    fn new(script: &[Script]) -> Self {
        Self {
            script: RefCell::new(script.to_vec()),
            ..Self::default()
        }
    }

    fn run(&self, wire: &[u8], path: Option<&str>, work: u64) -> RunReport {
        request(wire, path, work, |request| {
            let host = Host {
                web: Some(self),
                ..Host::default()
            };
            run_with_waits(request, host, &|_| {})
        })
    }

    fn sent(&self) -> Vec<String> {
        self.sent.borrow().clone()
    }
}

fn request<T>(wire: &[u8], path: Option<&str>, work: u64, run: impl FnOnce(Request<'_>) -> T) -> T {
    let inputs: HashMap<_, _> = path
        .map(|path| (id("path"), Value::Text(path.into())))
        .into_iter()
        .collect();
    let key = run_key(wire);
    run(Request {
        workflow: wire,
        workflow_id: &key.workflow_id,
        revision: key.revision,
        revision_hash: key.revision_hash,
        generation: 3,
        inputs: &inputs,
        control: &StopSignal::default().control(),
        deadline: Deadline::after(Duration::from_millis(work)).unwrap(),
    })
}

fn gave<'a>(report: &'a RunReport, name: &str) -> &'a str {
    assert_eq!(report.terminal, Terminal::Succeeded);
    let found = report.outputs.iter().find(|(id, _)| id.as_str() == name);
    match found {
        Some((_, Value::Text(text))) => text,
        _ => panic!("a text in {name}"),
    }
}

fn rejected(report: &RunReport, failure: Failure) {
    assert_eq!(report.terminal, Terminal::Rejected(failure));
    assert_eq!(report.rejected_node, Some(id("get")));
    assert!(report.events.is_empty());
}

#[test]
fn the_text_of_the_answer_goes_to_the_variable() {
    let more = json!({"connection":text("invoices"),"timeout":literal("Integer", json!(5))});
    let steps = vec![
        get("get", text("/v1/orders"), more, "next"),
        get("then", from("next"), json!({}), "got"),
    ];
    let web = Web::new(&[Ok((200, "/v1/đơn?id=7")), Ok((204, ""))]);
    let report = web.run(&wire(&VARIABLES, steps), None, 20_000);
    assert_eq!(gave(&report, "got"), "");
    assert_eq!(
        web.sent(),
        [
            "get https://api.example.com/v1/orders Some(\"invoices\")",
            "then https://api.example.com/v1/%C4%91%C6%A1n?id=7 None",
        ]
    );
    // What is known before the run is asked for; what comes from data is not hidden.
    assert_eq!(
        *web.asked.borrow(),
        [
            "get api.example.com Some(\"invoices\") Some(\"/v1/orders\")",
            "then api.example.com None None",
        ]
    );
    let limits: Vec<_> = web.limits.borrow().iter().map(|l| l.time).collect();
    assert_eq!(limits[0], Duration::from_secs(5));
    assert_eq!(limits[1], Duration::from_secs(DEFAULT_WEB_SECONDS.into()));
}

#[test]
fn nothing_is_sent_without_the_consent_for_every_step() {
    let wire = wire(
        &VARIABLES,
        vec![
            get("first", text("/a"), json!({}), "next"),
            json!({
                "id":"if","kind":"if","condition":literal("Boolean", json!(true)),
                "then":[],"else":[get("get", text("/b"), json!({}), "got")]
            }),
        ],
    );
    let not = |refusal| Failure::Web(WebProblem::Refused(refusal));
    let report = request(&wire, None, 20_000, |request| {
        run_with_waits(request, Host::default(), &|_| {})
    });
    assert_eq!(
        report.terminal,
        Terminal::Rejected(not(WebRefusal::NotConfirmed))
    );
    assert_eq!(report.rejected_node, Some(id("first")));

    let web = Web {
        refuses: Some(WebRefusal::NoConnection),
        ..Web::new(&[])
    };
    rejected(
        &web.run(&simple("/b"), None, 20_000),
        not(WebRefusal::NoConnection),
    );
    assert!(web.sent().is_empty());

    // The step in the branch that is not taken is asked for too.
    let web = Web::new(&[Ok((200, "[]"))]);
    let report = web.run(&wire, None, 20_000);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(web.asked.borrow().len(), 2);
    assert_eq!(web.sent().len(), 1);
}

#[test]
fn a_preview_never_sends_anything() {
    let web = Web::new(&[Ok((200, "[]"))]);
    let wire = simple("/a");
    let report = request(&wire, None, 20_000, |request| {
        let host = Host {
            web: Some(&web),
            ..Host::default()
        };
        let mut kept = StepPreview::default();
        preview_step(request, host, &id("get"), 0, &mut kept, &|_| {}).report
    });
    let refusal = WebProblem::Refused(WebRefusal::NotConfirmed);
    rejected(&report, Failure::Web(refusal));
    assert!(web.sent().is_empty() && web.asked.borrow().is_empty());
}

#[test]
fn data_cannot_choose_the_server() {
    let wire = wire(&VARIABLES, vec![get("get", from("path"), json!({}), "got")]);
    for path in [
        ".evil.example/",
        "@evil.example/",
        "https://evil.example/",
        "/a\r\nHost: evil.example",
        "/v1/../admin",
        "",
    ] {
        let web = Web::new(&[Ok((200, ""))]);
        let report = web.run(&wire, Some(path), 20_000);
        let failure = Failure::Web(WebProblem::Address);
        assert_eq!(report.terminal, Terminal::Failed(failure), "{path}");
        assert_eq!(report.rejected_node, Some(id("get")));
        assert!(web.sent().is_empty());
    }
    let web = Web::new(&[Ok((200, ""))]);
    web.run(&wire, Some("//evil.example/#a"), 20_000);
    assert_eq!(
        web.sent(),
        ["get https://api.example.com//evil.example/%23a None"]
    );
}

#[test]
fn a_step_that_can_never_work_is_refused_before_the_run_and_by_the_check() {
    let one = |inputs: Json| wire(&VARIABLES, vec![get("get", text("/a"), inputs, "got")]);
    for (field, value) in [
        ("host", text("http://api.example.com")),
        ("host", text("user@api.example.com")),
        ("path", text("v1/orders")),
        ("connection", text("Invoice service")),
        ("timeout", literal("Integer", json!(301))),
    ] {
        let wire = one(json!({field:value}));
        let web = Web::new(&[]);
        let failure = Failure::UnsupportedOption(field);
        rejected(&web.run(&wire, None, 20_000), failure);
        let Ok(OpenedWorkflow::Editable(draft)) = decode(&wire) else {
            panic!("the test workflow must open")
        };
        let document = draft.editor().document();
        let found = check(document, &[], false);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].failure, failure);
        assert_eq!(found[0].node, Some(id("get")));
        assert!(web_needs(document).is_empty());
    }
}

#[test]
fn a_failure_has_a_name_and_a_try_can_go_on_after_it() {
    let problems: [(Script, WebProblem); 5] = [
        (Ok((404, "no")), WebProblem::Status(404)),
        (Ok((302, "")), WebProblem::Status(302)),
        (Ok((200, "a\0")), WebProblem::NotText),
        (
            Err(WebError::Certificate.into()),
            WebProblem::Failed(WebError::Certificate),
        ),
        (
            Err(WebError::TimedOut.into()),
            WebProblem::Failed(WebError::TimedOut),
        ),
    ];
    for (script, problem) in problems {
        let report = Web::new(&[script]).run(&simple("/a"), None, 20_000);
        assert_eq!(report.terminal, Terminal::Failed(Failure::Web(problem)));
        assert_eq!(report.rejected_node, Some(id("get")));

        let again = wire(
            &VARIABLES,
            vec![tried(get("get", text("/a"), json!({}), "got"), 2)],
        );
        let web = Web::new(&[script, Ok((200, "yes"))]);
        let report = web.run(&again, None, 20_000);
        assert_eq!(gave(&report, "got"), "yes");
        assert_eq!(report.caught[0].failure, Failure::Web(problem));
        assert_eq!(web.sent().len(), 2);
    }
    // What is not allowed any more is never tried again.
    let refused = WebProblem::Refused(WebRefusal::NoConnection);
    let again = wire(
        &VARIABLES,
        vec![tried(get("get", text("/a"), json!({}), "got"), 2)],
    );
    let web = Web::new(&[Err(refused), Ok((200, "yes"))]);
    let report = web.run(&again, None, 20_000);
    assert_eq!(report.terminal, Terminal::Failed(Failure::Web(refused)));
    assert_eq!(web.sent().len(), 1);
}

#[test]
fn too_many_requests_still_ending_stops_try() {
    let wire = wire(
        &VARIABLES,
        vec![tried(get("get", text("/a"), json!({}), "got"), 2)],
    );
    let problem = WebError::TooManyRequestsEnding.into();
    let web = Web::new(&[Err(problem), Ok((200, "unexpected retry"))]);
    let report = web.run(&wire, None, 20_000);
    assert_eq!(report.terminal, Terminal::Failed(Failure::Web(problem)));
    assert!(report.caught.is_empty());
    assert_eq!(web.sent().len(), 1);
}

#[test]
fn the_wait_for_an_answer_is_no_working_time_and_stop_ends_it() {
    let slow = Web {
        takes: Duration::from_millis(400),
        ..Web::new(&[Ok((200, "late"))])
    };
    let report = slow.run(&simple("/a"), None, 300);
    assert_eq!(gave(&report, "got"), "late");

    // Without waits, the time of the run is all that the request gets.
    let slow = Web {
        takes: Duration::from_secs(20),
        ..Web::new(&[])
    };
    let wire = simple("/a");
    let report = request(&wire, None, 200, |request| {
        let host = Host {
            web: Some(&slow),
            ..Host::default()
        };
        run_with(request, host, &|_| {})
    });
    assert!(slow.limits.borrow()[0].time <= Duration::from_millis(200));
    let timed_out = Failure::Web(WebProblem::Failed(WebError::TimedOut));
    assert!(
        [Terminal::TimedOut, Terminal::Failed(timed_out)].contains(&report.terminal),
        "{:?}",
        report.terminal
    );

    let stop = StopSignal::default();
    let web = Web {
        stops: Some(stop.clone()),
        takes: Duration::from_secs(20),
        ..Web::new(&[])
    };
    let (began, key) = (Instant::now(), run_key(&wire));
    let host = Host {
        web: Some(&web),
        ..Host::default()
    };
    let request = Request {
        workflow: &wire,
        workflow_id: &key.workflow_id,
        revision: key.revision,
        revision_hash: key.revision_hash,
        generation: 3,
        inputs: &HashMap::new(),
        control: &stop.control(),
        deadline: Deadline::after(Duration::from_secs(20)).unwrap(),
    };
    let report = run_with_waits(request, host, &|_| {});
    assert_eq!(report.terminal, Terminal::Stopped);
    assert!(began.elapsed() < Duration::from_secs(5));
}

fn two_calls(options: Json) -> Vec<u8> {
    let variables = |list: &[(&str, &str, &str)]| -> Json {
        let one = |(id, ty, scope): &(&str, &str, &str)| json!({"id":id,"name":id,"type":ty,"scope":scope});
        list.iter().map(one).collect()
    };
    let subflow = json!({
        "id":"ask","name":"ask","layout":{"positions":{}},
        "variables":variables(&[("where", "Text", "input"), ("said", "Text", "output")]),
        "body":[get("get", from("where"), options, "said")]
    });
    let call = |node: &str, path: &str, to: &str| {
        json!({
            "id":node,"kind":"call","version":1,"subflow":"ask",
            "inputs":{"where":text(path)},"outputs":{"said":to}
        })
    };
    let body = vec![call("one", "/1", "got"), call("two", "/2", "more")];
    let mut document: Json = serde_json::from_slice(&wire(&VARIABLES, body)).unwrap();
    document["subflows"] = json!([subflow]);
    serde_json::to_vec(&document).unwrap()
}

#[test]
fn nested_grants_receive_one_absolute_deadline_capped_at_thirty_seconds() {
    let wire = two_calls(json!({}));
    for work in [20_000, 60_000] {
        let web = Web::new(&[Ok((200, "a")), Ok((200, "b"))]);
        request(&wire, None, work, |req| {
            let requested = req.deadline;
            let cap = Duration::from_secs(30);
            let before = Instant::now();
            let report = run_with_waits(
                req,
                Host {
                    web: Some(&web),
                    ..Host::default()
                },
                &|_| {},
            );
            assert_eq!(report.terminal, Terminal::Succeeded);
            let deadlines = web.deadlines.borrow();
            let expected = deadlines[0];
            assert_eq!(*deadlines, [expected, expected]);
            if work < 30_000 {
                assert_eq!(expected, requested);
            } else {
                assert!((before + cap..=Instant::now() + cap).contains(&expected.expires_at()));
            }
        });
    }
}

#[test]
fn each_call_of_a_subflow_is_asked_for_and_sent_by_its_own_name() {
    let wire = two_calls(json!({}));
    let Ok(OpenedWorkflow::Editable(draft)) = decode(&wire) else {
        panic!("the test workflow must open")
    };
    let needs = web_needs(draft.editor().document());
    let places: Vec<_> = needs.iter().map(|n| line(&n.calls, &n.node)).collect();
    assert_eq!(places, ["one/get", "two/get"]);
    assert!(needs.iter().all(|need| need.path.is_none()));

    let web = Web::new(&[Ok((200, "a")), Ok((200, "b"))]);
    let report = web.run(&wire, None, 20_000);
    assert_eq!((gave(&report, "got"), gave(&report, "more")), ("a", "b"));
    assert_eq!(
        web.sent(),
        [
            "one/get https://api.example.com/1 None",
            "two/get https://api.example.com/2 None",
        ]
    );
}

mod invoices {
    use super::*;
    use lensweft_connections::{Connection, MemoryStore, Method, Secret, SecretStore};
    use lensweft_runtime::ReadError;
    use lensweft_web::Address;
    use std::sync::Arc;

    const PATH: &str = "/api/index.php/invoices?status=unpaid&limit=2";
    const KEY: &str = "synthetic-only";

    struct Payments;

    impl FileHost for Payments {
        fn grants(&self, _: &RunKey, claim: FileClaim<'_>) -> bool {
            claim.path == Some("payments.csv")
        }

        fn content(
            &self,
            read: FileRead<'_>,
            _: usize,
            check: &ReadCheck<'_>,
        ) -> Result<Vec<u8>, ReadError> {
            check()?;
            assert_eq!(read.path, "payments.csv");
            Ok(b"ref,amount\nINV-02,19.00\nINV-03,10.00\n".to_vec())
        }
    }

    fn invoices<'a>(
        address: &Address,
        pair: Option<(&'a Connection, &'a Secret)>,
        limits: Limits,
        stopped: &dyn Fn() -> bool,
    ) -> Result<lensweft_web::WireAnswer<'a>, WebError> {
        assert!(!stopped());
        assert_eq!(limits.bytes, MAX_ANSWER_BYTES);
        assert_eq!(address.as_str(), format!("https://api.example.com{PATH}"));
        let (connection, secret) = pair.unwrap();
        let header = connection
            .header(address.as_str(), secret)
            .map_err(WebError::Refused)?;
        assert_eq!(header.name, "DOLAPIKEY");
        assert!(header.value() == KEY);
        let body = json!([
            {"ref":"INV-01","paye":"0","total_ttc":"10.00","note":header.value()},
            {"ref":"INV-02","paye":"0","total_ttc":"19.00"}
        ]);
        Ok(lensweft_web::WireAnswer::new(
            Answer {
                status: 200,
                content_type: Some("application/json".into()),
                redirect: None,
                // Deliberately return an unmasked UTF-16 echo from the fake.
                bytes: [0xff, 0xfe]
                    .into_iter()
                    .chain(body.to_string().encode_utf16().flat_map(u16::to_le_bytes))
                    .collect(),
            },
            pair,
        ))
    }

    fn workflow() -> (Vec<u8>, Vec<WebNeed>, Connection) {
        let wire = wire(
            &[
                ("body", "Text", "local"),
                ("open", "JSON", "output"),
                ("paid", "DataTable", "output"),
            ],
            vec![
                get(
                    "get",
                    text(PATH),
                    json!({"connection":text("invoices")}),
                    "body",
                ),
                step(
                    "parse",
                    "data.parse_json",
                    json!({"text":from("body")}),
                    json!({"value":"open"}),
                ),
                read("read", "payments.csv", "paid"),
            ],
        );
        let Ok(OpenedWorkflow::Editable(draft)) = decode(&wire) else {
            panic!("invoice workflow must open")
        };
        let needs = web_needs(draft.editor().document());
        let connection = Connection::new(
            needs[0].connection.clone().unwrap(),
            needs[0].server.clone(),
            Method::Header {
                name: "DOLAPIKEY".into(),
            },
        )
        .unwrap();
        (wire, needs, connection)
    }

    fn execute(wire: &[u8], web: &ConfirmedWeb<'_>) -> RunReport {
        request(wire, None, 20_000, |request| {
            run_with_waits(
                request,
                Host {
                    web: Some(web),
                    files: &Payments,
                    ..Host::default()
                },
                &|_| {},
            )
        })
    }

    #[test]
    fn confirmed_get_and_csv_produce_comparable_invoice_references() {
        let (wire, needs, connection) = workflow();
        let store = Arc::new(MemoryStore::default());
        store
            .write(&connection, &Secret::new(KEY.to_owned().into()).unwrap())
            .unwrap();
        let web = ConfirmedWeb {
            run: &run_key(&wire),
            confirmed: &needs,
            connections: &[connection],
            store: store.clone(),
            preflight_stopped: &|| false,
            send: invoices,
        };
        let report = execute(&wire, &web);
        assert_eq!(report.terminal, Terminal::Succeeded);
        let [(_, Value::Json(open)), (_, Value::Table(paid))] = report.outputs.as_slice() else {
            panic!("expected invoices and payments")
        };
        let rows = open.as_value().as_array().unwrap();
        assert_eq!(rows[0]["note"], "***");
        // Compare the two typed outputs here. The workflow itself stops at read.
        let missing: Vec<_> = rows
            .iter()
            .map(|row| row["ref"].as_str().unwrap())
            .filter(|reference| !paid.rows().iter().any(|row| row.cells()[0] == *reference))
            .collect();
        assert_eq!(missing, ["INV-01"]);
    }

    #[test]
    fn extraction_passes_parsed_web_json_across_the_call() {
        use lensweft_editor::{Command, SubflowSelection};

        let (wire, _, connection) = workflow();
        let mut wire: serde_json::Value = serde_json::from_slice(&wire).unwrap();
        wire["variables"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"selected","name":"Selected","type":"JSON","scope":"output"}));
        let mut extract = step(
            "extract",
            "data.extract_json",
            json!({"value":from("open"),"path":text("/0/ref")}),
            json!({"value":"selected"}),
        );
        extract["version"] = json!(2);
        wire["body"].as_array_mut().unwrap().insert(2, extract);
        let wire = serde_json::to_vec(&wire).unwrap();
        let store = Arc::new(MemoryStore::default());
        store
            .write(&connection, &Secret::new(KEY.to_owned().into()).unwrap())
            .unwrap();
        let run = |wire: &[u8]| {
            let OpenedWorkflow::Editable(draft) = decode(wire).unwrap() else {
                panic!("editable fixture");
            };
            let needs = web_needs(draft.editor().document());
            let report = execute(
                wire,
                &ConfirmedWeb {
                    run: &run_key(wire),
                    confirmed: &needs,
                    connections: std::slice::from_ref(&connection),
                    store: store.clone(),
                    preflight_stopped: &|| false,
                    send: invoices,
                },
            );
            assert_eq!(report.terminal, Terminal::Succeeded);
            report
                .outputs
                .into_iter()
                .filter_map(|(id, value)| match value {
                    Value::Json(value) => Some((id, value.as_value().clone())),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let baseline = run(&wire);
        assert_eq!(baseline[1].1, json!("INV-01"));
        let steps = ["get", "parse", "extract", "read"];
        for start in 0..steps.len() {
            for end in start + 1..=steps.len() {
                let OpenedWorkflow::Editable(mut draft) = decode(&wire).unwrap() else {
                    panic!("editable fixture");
                };
                let document = draft.editor().document();
                let selection = SubflowSelection {
                    workflow: document.id().clone(),
                    revision: document.revision(),
                    owner: None,
                    scope: vec![],
                    steps: steps[start..end].iter().map(|step| id(step)).collect(),
                    name: "Web answer".into(),
                    call: id("call"),
                    subflow: id("extracted"),
                };
                draft
                    .preview_subflow(&selection)
                    .unwrap_or_else(|err| panic!("{selection:?}: {err:?}"));
                draft
                    .dispatch(Command::ExtractSubflow(selection.clone()))
                    .unwrap();
                assert_eq!(run(&draft.to_bytes().unwrap()), baseline, "{selection:?}");
            }
        }
    }

    use lensweft_connections::{ConnectionId, StoreError};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Mutex,
    };

    struct Blocked {
        reads: AtomicUsize,
        delay_first: bool,
        stop: Option<StopSignal>,
        release: Mutex<mpsc::Receiver<()>>,
    }
    impl SecretStore for Blocked {
        fn read(&self, _: &Connection) -> Result<Secret, StoreError> {
            let index = self.reads.fetch_add(1, Ordering::AcqRel);
            if self.delay_first && index == 0 {
                std::thread::sleep(Duration::from_millis(40));
                return Ok(Secret::new(KEY.to_owned().into()).unwrap());
            }
            if let Some(stop) = &self.stop {
                stop.stop();
            }
            let _ = self
                .release
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(3));
            Ok(Secret::new(KEY.to_owned().into()).unwrap())
        }
        fn write(&self, _: &Connection, _: &Secret) -> Result<(), StoreError> {
            unreachable!()
        }
        fn remove(&self, _: &ConnectionId) -> Result<(), StoreError> {
            unreachable!()
        }
    }

    #[test]
    fn nested_claims_share_the_run_deadline_and_stop_before_transport() {
        let wire = two_calls(json!({"connection":text("invoices")}));
        let Ok(OpenedWorkflow::Editable(draft)) = decode(&wire) else {
            panic!("the test workflow must open")
        };
        let needs = web_needs(draft.editor().document());
        let (_, _, connection) = workflow();
        for cancel in [false, true] {
            let stop = StopSignal::default();
            let (release, receive) = mpsc::channel();
            let store = Arc::new(Blocked {
                reads: AtomicUsize::new(0),
                delay_first: true,
                stop: cancel.then(|| stop.clone()),
                release: Mutex::new(receive),
            });
            let web = ConfirmedWeb {
                run: &run_key(&wire),
                confirmed: &needs,
                connections: std::slice::from_ref(&connection),
                store: store.clone(),
                preflight_stopped: &|| false,
                send: |_, _, _, _| panic!("no request allowed"),
            };
            let start = Instant::now();
            let report = request(&wire, None, if cancel { 20_000 } else { 300 }, |req| {
                run_with_waits(
                    Request {
                        control: &stop.control(),
                        ..req
                    },
                    Host {
                        web: Some(&web),
                        ..Host::default()
                    },
                    &|_| {},
                )
            });
            release.send(()).unwrap();
            assert!(start.elapsed() < Duration::from_secs(2));
            assert_eq!(store.reads.load(Ordering::Acquire), 2);
            assert_eq!(
                report.terminal,
                if cancel {
                    Terminal::Stopped
                } else {
                    Terminal::TimedOut
                }
            );
            assert_eq!(report.rejected_node, Some(id("get")));
            assert!(report.events.is_empty());
        }
    }

    #[test]
    fn a_blocked_store_cannot_hold_stop_or_send_a_late_request() {
        let (wire, needs, connection) = workflow();
        let need = &needs[0];
        let address = Address::read(&format!("https://api.example.com{PATH}")).unwrap();
        for case in ["preflight", "stop", "timeout"] {
            let (release, receive) = mpsc::channel();
            let store = Arc::new(Blocked {
                reads: AtomicUsize::new(0),
                delay_first: false,
                stop: None,
                release: Mutex::new(receive),
            });
            let stopped = || case != "timeout" && store.reads.load(Ordering::Acquire) > 0;
            let web = ConfirmedWeb {
                run: &run_key(&wire),
                confirmed: &needs,
                connections: std::slice::from_ref(&connection),
                store: store.clone(),
                preflight_stopped: &stopped,
                send: |_, _, _, _| panic!("no request allowed"),
            };
            let start = Instant::now();
            if case == "preflight" {
                let claim = WebClaim {
                    deadline: Deadline::after(Duration::from_secs(20)).unwrap(),
                    stopped: &|| false,
                    calls: &need.calls,
                    node: &need.node,
                    server: &need.server,
                    connection: need.connection.as_ref(),
                    path: need.path.as_deref(),
                };
                assert_eq!(web.grants(web.run, claim), Err(WebRefusal::NoConnection));
            } else {
                let read = WebRead {
                    calls: &need.calls,
                    node: &need.node,
                    address: &address,
                    connection: need.connection.as_ref(),
                };
                let (time, error) = if case == "timeout" {
                    (Duration::from_millis(50), WebError::TimedOut)
                } else {
                    (Duration::from_secs(5), WebError::Stopped)
                };
                assert_eq!(
                    web.get(read, Limits { bytes: 100, time }, &stopped),
                    Err(WebProblem::Failed(error))
                );
            }
            assert!(start.elapsed() < Duration::from_secs(2));
            release.send(()).unwrap();
        }
    }

    #[test]
    fn stale_consent_changed_query_and_missing_secret_fail_before_any_step() {
        let (wire, mut needs, connection) = workflow();
        let mut key = run_key(&wire);
        let store = Arc::new(MemoryStore::default());
        let check = |run: &RunKey, confirmed: &[WebNeed], reason| {
            let web = ConfirmedWeb {
                run,
                confirmed,
                connections: std::slice::from_ref(&connection),
                store: store.clone(),
                preflight_stopped: &|| false,
                send: |_, _, _, _| panic!("no request allowed"),
            };
            rejected(
                &execute(&wire, &web),
                Failure::Web(WebProblem::Refused(reason)),
            );
        };
        check(&key, &needs, WebRefusal::NoConnection);
        key.generation += 1;
        check(&key, &needs, WebRefusal::NotConfirmed);
        needs[0].path = Some("/api/index.php/invoices".into());
        check(&run_key(&wire), &needs, WebRefusal::NotConfirmed);
    }

    #[test]
    fn a_replacement_refuses_both_preflight_and_the_next_get() {
        use lensweft_connections::{ConnectionStore, SavedConnection};
        let (wire, needs, connection) = workflow();
        let store = Arc::new(MemoryStore::default());
        let saved = SavedConnection::new(connection, "Orders".into()).unwrap();
        let key = Secret::new(KEY.to_owned().into()).unwrap();
        store.save(&saved, Some(&key)).unwrap();
        let reviewed = store.list().unwrap().pop().unwrap();
        let web = ConfirmedWeb {
            run: &run_key(&wire),
            confirmed: &needs,
            connections: std::slice::from_ref(reviewed.connection()),
            store: store.clone(),
            preflight_stopped: &|| false,
            send: invoices,
        };
        let need = &needs[0];
        let address = Address::read(&format!("https://api.example.com{PATH}")).unwrap();
        let get = || {
            web.get(
                WebRead {
                    calls: &need.calls,
                    node: &need.node,
                    address: &address,
                    connection: need.connection.as_ref(),
                },
                Limits {
                    bytes: MAX_ANSWER_BYTES,
                    time: Duration::from_secs(5),
                },
                &|| false,
            )
        };
        assert!(get().is_ok());
        store.save(&reviewed, Some(&key)).unwrap();
        let changed = WebProblem::Refused(WebRefusal::ConnectionChanged);
        assert_eq!(get(), Err(changed));
        rejected(&execute(&wire, &web), Failure::Web(changed));
    }

    #[test]
    fn mixed_credential_echoes_are_hidden_through_the_runtime() {
        for (path, key) in [("/slash", "ab/cd+ef=="), ("/ampersand", "p&q r")] {
            let wire = wire(
                &VARIABLES,
                vec![get(
                    "get",
                    text(path),
                    json!({"connection":text("invoices")}),
                    "got",
                )],
            );
            let Ok(OpenedWorkflow::Editable(draft)) = decode(&wire) else {
                panic!("the test workflow must open")
            };
            let needs = web_needs(draft.editor().document());
            let (_, _, connection) = workflow();
            let store = Arc::new(MemoryStore::default());
            store
                .write(&connection, &Secret::new(key.to_owned().into()).unwrap())
                .unwrap();
            let web = ConfirmedWeb {
                run: &run_key(&wire),
                confirmed: &needs,
                connections: &[connection],
                store,
                preflight_stopped: &|| false,
                send: |address, pair, _, _| {
                    let echo: &[u8] = match address.target().as_str() {
                        "/slash" => {
                            br#"{"url":"https:\/\/api.example.com\/?key=ab\/cd%2Bef%3D%3D"}"#
                        }
                        _ => br#"{"url":"https:\/\/api.example.com\/?key=p\u0026q%20r"}"#,
                    };
                    Ok(lensweft_web::WireAnswer::new(
                        Answer {
                            status: 200,
                            bytes: echo.to_vec(),
                            content_type: Some("application/json".into()),
                            redirect: None,
                        },
                        pair,
                    ))
                },
            };
            assert_eq!(
                gave(&execute(&wire, &web), "got"),
                r#"{"url":"https:\/\/api.example.com\/?key=***"}"#
            );
        }
    }

    #[test]
    fn basic_echoes_are_hidden_before_outputs_and_logs_and_errors_have_no_body() {
        let (.., mut needs, _) = workflow();
        let connection = Connection::new(
            needs[0].connection.clone().unwrap(),
            needs[0].server.clone(),
            Method::BasicKey,
        )
        .unwrap();
        let store = Arc::new(MemoryStore::default());
        store
            .write(&connection, &Secret::new("x".to_owned().into()).unwrap())
            .unwrap();
        for status in [200, 500] {
            let path = format!("/{status}");
            needs[0].path = Some(path.clone());
            let wire = wire(
                &VARIABLES,
                vec![
                    get(
                        "get",
                        text(&path),
                        json!({"connection":text("invoices")}),
                        "got",
                    ),
                    step(
                        "log",
                        "system.log",
                        json!({"message":from("got")}),
                        json!({}),
                    ),
                ],
            );

            let web = ConfirmedWeb {
                run: &run_key(&wire),
                confirmed: &needs,
                connections: std::slice::from_ref(&connection),
                store: store.clone(),
                preflight_stopped: &|| false,
                send: |address, pair, _, _| {
                    let status = address.target()[1..].parse().unwrap();
                    let bytes = br"x %78 \u0078 Basic eDo= eDo%3D eDo\u003d"
                        .iter()
                        .flat_map(|b| [*b, 0])
                        .collect();
                    Ok(lensweft_web::WireAnswer::new(
                        Answer {
                            status,
                            bytes,
                            content_type: Some("text/plain; charset=utf-16le".into()),
                            redirect: None,
                        },
                        pair,
                    ))
                },
            };
            let report = execute(&wire, &web);
            if status == 200 {
                let expected = "*** *** *** Basic *** *** ***";
                assert_eq!(gave(&report, "got"), expected);
                assert_eq!(report.log.entries[0].text, expected);
            } else {
                assert_eq!(
                    report.terminal,
                    Terminal::Failed(Failure::Web(WebProblem::Status(500)))
                );
                assert!(report.log.entries.is_empty() && report.outputs.is_empty());
            }
        }
    }
}
