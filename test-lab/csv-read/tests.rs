use super::*;
use lensweft_wait::StopSignal;
use serde_json::{json, Value};
use std::time::Duration;

fn budget() -> Deadline {
    Deadline::after(Duration::from_secs(30)).unwrap()
}

fn node() -> Value {
    let wire = json!({
        "id":"read_1", "kind":"action", "action":"csv.read", "version":1,
        "inputs":{
            "path":{"kind":"literal","value":{"type":"FilePath","value":PATH}},
            "delimiter":{"kind":"literal","value":{"type":"Text","value":","}},
            "encoding":{"kind":"literal","value":{"type":"Text","value":"utf-8"}}
        }, "outputs":{"table":"rows"}
    });
    serde_json::from_slice(&serde_json::to_vec(&wire).unwrap()).unwrap()
}

fn fixture(pinned: &[u8]) -> Snapshot<'_> {
    let key = Key {
        revision_hash: [1; 32],
        profile: "test",
        capability: "file.read",
        scope: PATH,
        resource_digest: [2; 32],
    };
    Snapshot {
        key,
        allowed: Some(key),
        verified_local: true,
        pinned,
        byte_limit: 4096,
        #[cfg(target_os = "linux")]
        held: None,
    }
}

fn workflow(node: Value) -> Value {
    json!({
        "schema_version":1,"workflow_id":"demo","name":"CSV","revision":7,
        "variables":[{"id":"rows","name":"Rows","type":"DataTable","scope":"local"}],
        "resources":[], "subflows":[], "body":[node], "layout":{"positions":{}}
    })
}

fn context(doc: &Value) -> Run {
    Run {
        pinned_workflow: serde_json::to_vec(doc).unwrap(),
        input: None,
        bound: None,
    }
}

fn run(node: &Value, snapshot: &Snapshot<'_>, bytes: &[u8]) -> Result<DataTable, Error> {
    let control = StopSignal::default().control();
    let mut run = context(&workflow(node.clone()));
    let wire = run.pinned_workflow.clone();
    let result = run
        .prepare(&wire, snapshot, bytes, budget(), &control)
        .and_then(Prepared::dispatch);
    if let Err(error) = result {
        assert!(run.bound.is_none());
        return Err(error);
    }
    Ok(run.bound.unwrap().2)
}

#[test]
fn literal_round_trip_preserves_bom_quotes_empty_text_and_order() {
    let bytes = "\u{feff}id,note,amount\r\n007,\"Đỗ, \"\"A\"\"\r\nB\",0.10\r\n002,=1+2,".as_bytes();
    let control = StopSignal::default().control();
    let mut request = node();
    request["id"] = json!("import_7");
    request["outputs"]["table"] = json!("report");
    let snapshot = fixture(bytes);
    let mut doc = workflow(request);
    doc["variables"][0]["id"] = json!("report");
    let mut run = context(&doc);
    let mut wire = run.pinned_workflow.clone();
    let prepared = run
        .prepare(&wire, &snapshot, bytes, budget(), &control)
        .unwrap();
    wire.clear();
    prepared.dispatch().unwrap();
    let (node_id, output, table) = run.bound.as_ref().unwrap();
    assert_eq!(node_id.as_str(), "import_7");
    assert_eq!(output.as_str(), "report");
    assert_eq!(table.columns, ["id", "note", "amount"]);
    assert_eq!(table.rows.len(), 2);
    // Inspect the bound output in place, before rechecking the original rows.
    let mut page = table.inspect_page(0, 2, Some((1, "=1+2"))).unwrap();
    let (position, row) = page.next().unwrap();
    assert_eq!(position, 1);
    assert!(std::ptr::eq(row, &table.rows[position]));
    assert_eq!(row.cells, ["002", "=1+2", ""]);
    assert!(page.next().is_none());
    assert_eq!(table.rows[0].line, 3);
    assert_eq!(table.rows[0].cells, ["007", "Đỗ, \"A\"\r\nB", "0.10"]);
    assert_eq!(table.rows[1].cells, ["002", "=1+2", ""]);
}

#[test]
fn invalid_csv_never_exposes_a_partial_table() {
    for (bytes, expected) in [
        (&b"id,id\n1,2"[..], Error::Csv(1, "schema")),
        (b"id\n1\n2,3", Error::Csv(3, "missing or extra field")),
        (b"id\n1\n\"open", Error::Csv(3, "malformed CSV")),
        (b"id\n\xff", Error::Encoding),
    ] {
        assert_eq!(run(&node(), &fixture(bytes), bytes).unwrap_err(), expected);
    }
}

#[test]
fn no_implicit_bindings_options_or_action_fallback() {
    let bytes = b"id\n1";
    for (pointer, value, expected) in [
        ("/action", json!("csv.write"), Error::Binding),
        ("/version", json!(2), Error::Binding),
        ("/inputs/path/kind", json!("variable"), Error::Binding),
        ("/inputs/path/value/type", json!("Text"), Error::Binding),
        (
            "/inputs/encoding/value/value",
            json!("utf-16"),
            Error::Encoding,
        ),
        (
            "/inputs/delimiter/value/value",
            json!(";"),
            Error::Delimiter,
        ),
        ("/outputs/table", json!(null), Error::Binding),
        ("/outputs/table", json!("bad id"), Error::Binding),
        (
            "/inputs/path",
            json!({"kind":"field","key":"source","base":{"kind":"variable","id":"v"}}),
            Error::Binding,
        ),
    ] {
        let mut request = node();
        *request.pointer_mut(pointer).unwrap() = value;
        assert_eq!(run(&request, &fixture(bytes), bytes).unwrap_err(), expected);
    }
    let mut request = node();
    request["inputs"]["schema"] = json!({"kind":"literal","value":{"type":"JSON","value":{}}});
    assert_eq!(
        run(&request, &fixture(bytes), bytes).unwrap_err(),
        Error::Binding
    );
}

#[test]
fn path_and_all_grant_dimensions_are_checked_before_parse() {
    let bytes = b"\xff";
    for path in [
        r"\\host\share\x.csv",
        r"\\.\pipe\x",
        r"\\?\C:\fixture\input.csv",
        "CON",
        r"C:\fixture\..\input.csv",
        r"C:\fixture\input.csv:stream",
        "input.csv",
    ] {
        let mut request = node();
        request["inputs"]["path"]["value"]["value"] = json!(path);
        assert_eq!(
            run(&request, &fixture(bytes), bytes).unwrap_err(),
            Error::Path
        );
    }
    let mut snapshot = fixture(bytes);
    snapshot.verified_local = false;
    assert_eq!(run(&node(), &snapshot, bytes).unwrap_err(), Error::Path);
    snapshot.verified_local = true;
    let key = snapshot.key;
    for grant in [
        None,
        Some(Key {
            revision_hash: [3; 32],
            ..key
        }),
        Some(Key {
            profile: "other",
            ..key
        }),
        Some(Key {
            capability: "file.write",
            ..key
        }),
        Some(Key {
            scope: "elsewhere",
            ..key
        }),
        Some(Key {
            resource_digest: [4; 32],
            ..key
        }),
    ] {
        snapshot.allowed = grant;
        assert_eq!(run(&node(), &snapshot, bytes).unwrap_err(), Error::Denied);
    }
}

#[test]
fn even_a_valid_prefix_is_not_a_complete_snapshot() {
    let bytes = b"id\n1\n2";
    let mut snapshot = fixture(bytes);
    snapshot.byte_limit = bytes.len();
    assert_eq!(run(&node(), &snapshot, bytes).unwrap().rows.len(), 2);
    for (observed, error) in [
        (&bytes[..4], Error::Partial),
        (b"id\n1\n3", Error::Changed),
        (b"id\n1\n23", Error::TooLarge),
    ] {
        assert_eq!(run(&node(), &snapshot, observed).unwrap_err(), error);
    }
    snapshot.byte_limit -= 1;
    assert_eq!(run(&node(), &snapshot, bytes).unwrap_err(), Error::TooLarge);
}

#[test]
fn stop_cancel_and_expired_budget_block_dispatch() {
    let bytes = b"id\n1";
    let snapshot = fixture(bytes);
    let mut run = context(&workflow(node()));
    let wire = run.pinned_workflow.clone();
    let stop = StopSignal::default();
    let control = stop.control();
    let pending = run
        .prepare(&wire, &snapshot, bytes, budget(), &control)
        .unwrap();
    control.cancel();
    assert_eq!(
        pending.dispatch().unwrap_err(),
        Error::Wait(WaitError::Cancelled)
    );
    let other = stop.control();
    let pending = run
        .prepare(&wire, &snapshot, bytes, budget(), &other)
        .unwrap();
    stop.stop();
    assert_eq!(
        pending.dispatch().unwrap_err(),
        Error::Wait(WaitError::Stopped)
    );
    assert!(matches!(
        run.prepare(&wire, &snapshot, bytes, budget(), &control),
        Err(Error::Wait(WaitError::Stopped))
    ));
    let fresh = StopSignal::default().control();
    let deadline = Deadline::after(Duration::from_millis(50)).unwrap();
    let pending = run
        .prepare(&wire, &snapshot, bytes, deadline, &fresh)
        .unwrap();
    std::thread::sleep(deadline.remaining());
    assert_eq!(
        pending.dispatch().unwrap_err(),
        Error::Wait(WaitError::TimedOut)
    );
    assert!(run.bound.is_none());
}

#[test]
fn admitted_rows_match_independent_b03_oracle() {
    let cases: Vec<(String, Value)> =
        serde_json::from_str(&std::env::var("B03_CASES").unwrap()).unwrap();
    assert_eq!(cases.len(), 3);
    for (text, expected) in cases {
        let bytes = text.as_bytes();
        let table = run(&node(), &fixture(bytes), bytes).unwrap();
        let mut batch = crate::Batch::default();
        batch.report("input.csv", Ok(table));
        assert_eq!(batch.output(), expected);
    }
}

fn variable_workflow() -> Value {
    let mut doc = workflow(node());
    doc["variables"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"source","name":"Source","type":"FilePath","scope":"input"}));
    doc["body"][0]["inputs"]["path"] = json!({"kind":"variable","id":"source"});
    doc
}

#[test]
fn variable_input_binds_the_declared_output_once() {
    let bytes = b"id,amount\n007,0.10";
    let snapshot = fixture(bytes);
    let control = StopSignal::default().control();
    let mut doc = variable_workflow();
    doc["variables"][0]["scope"] = json!("output");
    let mut run = context(&doc);
    let wire = run.pinned_workflow.clone();
    run.input = Some((Id::new("source").unwrap(), Input::FilePath(PATH.into())));
    run.prepare(&wire, &snapshot, bytes, budget(), &control)
        .unwrap()
        .dispatch()
        .unwrap();
    assert!(matches!(
        run.prepare(&wire, &snapshot, bytes, budget(), &control),
        Err(Error::Occupied)
    ));
    let (node, output, table) = run.bound.unwrap();
    assert_eq!((node.as_str(), output.as_str()), ("read_1", "rows"));
    assert_eq!(table.columns, ["id", "amount"]);
    assert_eq!(table.rows[0].cells, ["007", "0.10"]);
}

#[test]
fn stale_revision_rebound_target_or_wrong_variable_never_binds() {
    let bytes = b"id\n1";
    let snapshot = fixture(bytes);
    let control = StopSignal::default().control();
    let doc = variable_workflow();
    let mut run = context(&doc);
    let wire = run.pinned_workflow.clone();
    for (name, value, expected) in [
        ("other", Input::FilePath(PATH.into()), Error::Binding),
        ("source", Input::Text(PATH.into()), Error::Binding),
        (
            "source",
            Input::FilePath(r"\\host\share\x.csv".into()),
            Error::Path,
        ),
    ] {
        run.input = Some((Id::new(name).unwrap(), value));
        assert_eq!(
            run.prepare(&wire, &snapshot, bytes, budget(), &control)
                .err(),
            Some(expected)
        );
    }
    run.input = Some((Id::new("source").unwrap(), Input::FilePath(PATH.into())));
    for (pointer, value) in [
        ("/revision", json!(8)),
        ("/body/0/outputs/table", json!("other")),
    ] {
        let mut changed = doc.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        let changed = serde_json::to_vec(&changed).unwrap();
        assert!(matches!(
            run.prepare(&changed, &snapshot, bytes, budget(), &control),
            Err(Error::Stale)
        ));
    }
    assert!(run.bound.is_none());
}

#[test]
fn typed_projection_rejects_wrong_scope_and_type_before_parse() {
    let bytes = b"\xff";
    let snapshot = fixture(bytes);
    let control = StopSignal::default().control();
    for (pointer, value) in [
        ("/variables/0/scope", json!("input")),
        ("/variables/0/type", json!("Text")),
        ("/variables/1/scope", json!("local")),
        ("/variables/1/type", json!("Text")),
    ] {
        let mut doc = variable_workflow();
        *doc.pointer_mut(pointer).unwrap() = value;
        let mut run = context(&doc);
        run.input = Some((Id::new("source").unwrap(), Input::FilePath(PATH.into())));
        let wire = run.pinned_workflow.clone();
        assert!(matches!(
            run.prepare(&wire, &snapshot, bytes, budget(), &control),
            Err(Error::Binding)
        ));
        assert!(run.bound.is_none());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn held_leaf_refuses_symlink_and_same_bytes_at_a_different_identity() {
    use std::{fs::File, os::fd::AsRawFd, path::Path};
    // Two existing, byte-identical one-line files in the disposable source
    // archive. No creation, replacement or symlink setup by the adapter.
    let original = Path::new("../../crates/lensweft-editor/.gitignore");
    let other = Path::new("../../crates/lensweft-journal/.gitignore");
    let held = File::open(original).unwrap();
    let link = format!("/proc/self/fd/{}", held.as_raw_fd());
    let bytes = b"/target/\n";
    assert_eq!(std::fs::read(other).unwrap(), bytes);
    let mut snapshot = fixture(bytes);
    for leaf in [other, Path::new(&link)] {
        snapshot.held = Some((&held, leaf));
        assert_eq!(run(&node(), &snapshot, bytes).unwrap_err(), Error::Path);
    }
    snapshot.held = Some((&held, original));
    for (expected, error) in [
        (&b"/other!/\n"[..], Error::Changed),
        (b"/target/", Error::Changed),
        (b"/target/\nextra", Error::Partial),
    ] {
        let mut stale = fixture(expected);
        stale.held = snapshot.held;
        assert_eq!(run(&node(), &stale, expected).unwrap_err(), error);
    }
    let table = run(&node(), &snapshot, bytes).unwrap();
    assert_eq!(table.columns, ["/target/"]);
    assert!(table.rows.is_empty());
}
