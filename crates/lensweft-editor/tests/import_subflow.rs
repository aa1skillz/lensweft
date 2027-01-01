use std::collections::HashSet;

use lensweft_catalog::{HTTP_GET_VERSION, HTTP_REQUEST_ID};
use lensweft_editor::{
    workflow::{
        decode, preview_subflow_file, ImportSubflowError, ImportSubflowTarget, OpenedWorkflow,
        WorkflowDraft, MAX_JSON_DEPTH, MAX_WORKFLOW_BYTES,
    },
    Branch, BranchStep, Command, Id, Input, InsertionSlot, Node, Scalar, Scope, MAX_CONTROL_DEPTH,
    MAX_SUBFLOWS,
};
use serde_json::{json, Value};

fn id(raw: &str) -> Id {
    Id::new(raw).unwrap()
}

fn bytes(flow: &Value) -> Vec<u8> {
    serde_json::to_vec(flow).unwrap()
}

fn open(flow: &Value) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(&bytes(flow)).unwrap() else {
        panic!("fixture must be editable");
    };
    draft
}

fn flow() -> Value {
    json!({"schema_version":1,"workflow_id":"sample","name":"Sample","revision":1,
        "resources":[],"layout":{"positions":{}},"body":[],"subflows":[],"variables":[]})
}

fn nested(name: &str) -> Value {
    json!({"id":name,"name":name,"layout":{"positions":{}},"body":[],"variables":[]})
}

fn literal(ty: &str, value: impl Into<Value>) -> Value {
    json!({"kind":"literal","value":{"type":ty,"value":value.into()}})
}

fn from(id: &str) -> Value {
    json!({"kind":"variable","id":id})
}

fn log(node: &str) -> Value {
    action(
        node,
        "system.log",
        1,
        json!({"message":literal("Text","seen")}),
        json!({}),
    )
}

fn action(node: &str, action: &str, version: u32, inputs: Value, outputs: Value) -> Value {
    json!({"kind":"action","id":node,"action":action,"version":version,
        "inputs":inputs,"outputs":outputs})
}

fn call(node: &str, callee: &str, inputs: Value, outputs: Value) -> Value {
    json!({"kind":"call","version":1,"id":node,"subflow":callee,"inputs":inputs,"outputs":outputs})
}

fn var(id: &str, ty: &str, scope: &str) -> Value {
    json!({"id":id,"name":id,"type":ty,"scope":scope})
}

fn gap(draft: &WorkflowDraft) -> ImportSubflowTarget {
    let doc = draft.editor().document();
    ImportSubflowTarget {
        owner: None,
        slot: InsertionSlot {
            workflow: doc.id().clone(),
            revision: doc.revision(),
            scope: vec![],
            left: doc.body().last().map(|node| node.id().clone()),
            right: None,
        },
    }
}

fn import(draft: &mut WorkflowDraft, source: &Value) -> lensweft_editor::workflow::ImportedSubflow {
    draft
        .import_subflow_file(&gap(draft), &bytes(source))
        .unwrap()
}

fn editable_source() -> Value {
    let mut source = flow();
    let mut inner = nested("helper");
    inner["variables"] = json!([
        var("helper-in", "Text", "input"),
        var("helper-out", "Text", "output")
    ]);
    inner["body"] = json!([action(
        "trim",
        "text.trim",
        1,
        json!({"text":from("helper-in")}),
        json!({"text":"helper-out"})
    )]);
    source["subflows"] = json!([inner]);
    let mut first = var("given", "Text", "input");
    first["default"] = json!({"type":"Text","value":"  demo  "});
    source["variables"] = json!([
        first,
        var("path", "FilePath", "input"),
        var("ready", "Boolean", "input"),
        var("out", "Text", "output")
    ]);
    let mut main = call(
        "invoke",
        "helper",
        json!({"helper-in":from("given")}),
        json!({"helper-out":"out"}),
    );
    main["label"] = json!("Normalize text");
    source["body"] = json!([main, log("after")]);
    source["layout"] = json!({"orientation":"horizontal",
        "positions":{"invoke":{"x":1,"y":2}},"horizontal_positions":{"invoke":{"x":3,"y":4}},
        "groups":[{"id":"fold","name":"Work","members":["invoke","after"]}]});
    source
}

fn bytes_at_same_revision(draft: &WorkflowDraft) -> Vec<u8> {
    // Revision is a monotonic edit counter, including Undo and Redo.
    let mut wire: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    wire["revision"] = json!(1);
    open(&wire).to_bytes().unwrap()
}

#[test]
fn imports_ports_and_remaps_calls_labels_positions_and_blocks_on_each_copy() {
    let source = editable_source();
    let mut draft = open(&source);
    let before = draft.to_bytes().unwrap();
    let preview = preview_subflow_file(&bytes(&source)).unwrap();
    assert_eq!(preview.name, "Sample");
    assert_eq!(preview.step_count, 3);
    assert_eq!(preview.nested_subflows, 1);
    assert_eq!(
        preview
            .inputs
            .iter()
            .map(|port| port.ty)
            .collect::<Vec<_>>(),
        [Scalar::Text, Scalar::FilePath, Scalar::Boolean]
    );
    assert_eq!(preview.outputs[0].ty, Scalar::Text);
    assert_eq!(draft.to_bytes().unwrap(), before);

    let first = import(&mut draft, &source);
    let second = import(&mut draft, &source);
    let doc = draft.editor().document();
    assert_eq!(doc.subflows().len(), 5);
    assert_ne!(first.subflow, id("sample"));
    assert_ne!(first.subflow, second.subflow);
    assert_ne!(first.call, second.call);
    let mut own_helpers = HashSet::new();
    let mut own_names = HashSet::new();
    for item in [&first, &second] {
        let callee = doc.subflow(&item.subflow).unwrap();
        assert!(own_names.insert(&callee.name));
        let Node::Call {
            subflow,
            inputs,
            outputs,
            id: inner_call,
        } = &callee.document.body()[0]
        else {
            panic!("nested call retained");
        };
        assert_ne!(inner_call, &id("invoke"));
        assert!(own_helpers.insert(subflow));
        assert_ne!(subflow, &id("helper"));
        let helper = doc.subflow(subflow).unwrap();
        let ports = &helper.document.variables();
        let given = &callee.document.variables()[0];
        let out = &callee.document.variables()[3];
        assert_eq!(inputs[&ports[0].id], Input::Variable(given.id.clone()));
        assert_eq!(outputs[&ports[1].id], out.id);
        let view = draft.open_subflow(&item.subflow).unwrap();
        assert_eq!(view.node_label(inner_call), Some("Normalize text"));
        assert_eq!(
            view.layout()["positions"][inner_call.as_str()]["x"].as_i64(),
            Some(1)
        );
        assert_eq!(view.blocks()[0].steps[0], *inner_call);
        let Node::Call {
            inputs, outputs, ..
        } = doc
            .body()
            .iter()
            .find(|node| node.id() == &item.call)
            .unwrap()
        else {
            panic!("one call inserted");
        };
        assert_eq!(inputs.len(), 1);
        assert_eq!(inputs[&given.id], Input::Text("  demo  ".into()));
        assert!(outputs.is_empty());
        assert_eq!(out.scope, Scope::Output);
        assert!(callee.document.saved_value(&given.id).is_none());
    }
    assert_eq!(draft.editor().undo_depth(), 2);
}

#[test]
fn one_undo_and_redo_restore_the_wire_and_save_reopens() {
    let mut draft = open(&flow());
    let before = bytes_at_same_revision(&draft);
    import(&mut draft, &editable_source());
    let after = bytes_at_same_revision(&draft);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(bytes_at_same_revision(&draft), before);
    draft.redo().unwrap();
    assert_eq!(bytes_at_same_revision(&draft), after);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample.lwflow");
    draft.save_as(&path).unwrap();
    let OpenedWorkflow::Editable(reopened) = lensweft_editor::workflow::open(path).unwrap() else {
        panic!("imported file reopens");
    };
    assert_eq!(reopened.to_bytes().unwrap(), draft.to_bytes().unwrap());
}

#[test]
fn puts_the_call_in_the_exact_branch_of_an_existing_subflow() {
    let mut dest = flow();
    let mut owner = nested("owner");
    owner["body"] = json!([{"kind":"if","id":"select","condition":literal("Boolean",true),
        "then":[log("first"),log("last")],"else":[log("else")]}]);
    dest["subflows"] = json!([owner]);
    dest["body"] = json!([call("owner-call", "owner", json!({}), json!({}))]);
    let mut draft = open(&dest);
    let mut target = gap(&draft);
    target.owner = Some(id("owner"));
    target.slot.scope = vec![BranchStep {
        parent: id("select"),
        branch: Branch::Then,
    }];
    target.slot.left = Some(id("first"));
    target.slot.right = Some(id("last"));
    let imported = draft.import_subflow_file(&target, &bytes(&flow())).unwrap();
    let doc = draft.editor().document();
    let body = doc.subflow(&id("owner")).unwrap().document.body();
    let then = body[0].branch(Branch::Then).unwrap();
    assert_eq!(
        then.iter().map(Node::id).collect::<Vec<_>>(),
        [&id("first"), &imported.call, &id("last")]
    );
    let before = draft.to_bytes().unwrap();
    assert_eq!(
        draft.import_subflow_file(&target, &bytes(&flow())),
        Err(ImportSubflowError::Target)
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
}

fn refused(dest: &Value, source: &[u8], expected: ImportSubflowError) {
    let mut draft = open(dest);
    let before = draft.to_bytes().unwrap();
    assert_eq!(
        draft.import_subflow_file(&gap(&draft), source),
        Err(expected)
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert!(!draft.editor().can_undo());
}

#[test]
fn refuses_broken_hostile_and_unsupported_wire() {
    let dest = flow();
    for source in [
        b"{".as_slice(),
        b"\xff",
        br#"{"schema_version":1,"schema_version":1}"#,
    ] {
        refused(&dest, source, ImportSubflowError::InvalidFile);
    }
    refused(
        &dest,
        &vec![b' '; MAX_WORKFLOW_BYTES + 1],
        ImportSubflowError::FileSize,
    );
    let deeply_nested = format!(
        "{}0{}",
        "[".repeat(MAX_JSON_DEPTH + 1),
        "]".repeat(MAX_JSON_DEPTH + 1)
    );
    refused(
        &dest,
        deeply_nested.as_bytes(),
        ImportSubflowError::FileDepth,
    );

    let mut source = flow();
    source["schema_version"] = json!(2);
    refused(
        &dest,
        &bytes(&source),
        ImportSubflowError::UnsupportedVersion,
    );
    source["schema_version"] = json!(1);
    source["body"] = json!([action(
        "unknown",
        "unknown.example",
        1,
        json!({}),
        json!({})
    )]);
    refused(
        &dest,
        &bytes(&source),
        ImportSubflowError::UnsupportedContent,
    );
    source["body"] = json!([call("cycle", "repeats", json!({}), json!({}))]);
    let mut cycle = nested("repeats");
    cycle["body"] = json!([call("inside", "repeats", json!({}), json!({}))]);
    source["subflows"] = json!([cycle]);
    refused(
        &dest,
        &bytes(&source),
        ImportSubflowError::UnsupportedContent,
    );
}

#[test]
fn refuses_source_and_merged_subflow_count_and_expanded_step_count() {
    let mut source = flow();
    let subflows: Vec<_> = (0..=MAX_SUBFLOWS)
        .map(|n| nested(&format!("nested-{n}")))
        .collect();
    source["subflows"] = json!(subflows);
    refused(&flow(), &bytes(&source), ImportSubflowError::SubflowLimit);
    source["subflows"].as_array_mut().unwrap().pop();
    assert_eq!(
        preview_subflow_file(&bytes(&source))
            .unwrap()
            .nested_subflows,
        MAX_SUBFLOWS
    );
    refused(&flow(), &bytes(&source), ImportSubflowError::SubflowLimit);

    let mut dest = source.clone();
    dest["subflows"].as_array_mut().unwrap().pop();
    let mut near = open(&dest);
    import(&mut near, &flow());
    assert_eq!(near.editor().document().subflows().len(), MAX_SUBFLOWS);

    let mut ancestor = nested("many");
    ancestor["body"] = json!((0..128)
        .map(|n| log(&format!("log-{n}")))
        .collect::<Vec<_>>());
    source["subflows"] = json!([ancestor]);
    source["body"] = json!([
        call("one", "many", json!({}), json!({})),
        call("two", "many", json!({}), json!({}))
    ]);
    refused(&flow(), &bytes(&source), ImportSubflowError::PlanLimit);

    // Calls can take the plan beyond the execution depth without deep JSON.
    source["subflows"] = json!((0..MAX_CONTROL_DEPTH)
        .map(|n| {
            let mut entry = nested(&format!("link-{n}"));
            entry["body"] = if n == 0 {
                json!([log("leaf")])
            } else {
                json!([call(
                    &format!("jump-{n}"),
                    &format!("link-{}", n - 1),
                    json!({}),
                    json!({})
                )])
            };
            entry
        })
        .collect::<Vec<_>>());
    source["body"] = json!([call(
        "nested-call",
        &format!("link-{}", MAX_CONTROL_DEPTH - 1),
        json!({}),
        json!({})
    )]);
    refused(&flow(), &bytes(&source), ImportSubflowError::PlanLimit);
}

#[test]
fn checks_exact_merged_wire_size_and_depth_including_destination_metadata() {
    let mut dest = flow();
    dest["name"] = json!("a".repeat(MAX_WORKFLOW_BYTES / 2));
    let mut source = flow();
    source["name"] = json!("b".repeat(MAX_WORKFLOW_BYTES / 2));
    refused(&dest, &bytes(&source), ImportSubflowError::WireSize);

    let mut arms = json!([]);
    for n in 0..30 {
        arms = json!([{"kind":"if","id":format!("if-{n}"),"condition":literal("Boolean",true),
            "then":arms,"else":[]}]);
    }
    source = flow();
    source["body"] = arms;
    assert!(preview_subflow_file(&bytes(&source)).is_ok());
    refused(&flow(), &bytes(&source), ImportSubflowError::WireDepth);
}

#[test]
fn reports_and_drops_nested_machine_connection_without_dropping_the_step() {
    let mut source = flow();
    let mut inner = nested("service");
    inner["variables"] = json!([var("response", "Text", "local")]);
    inner["body"] = json!([action(
        "request",
        HTTP_REQUEST_ID,
        HTTP_GET_VERSION,
        json!({"host":literal("Text","synthetic"),"path":literal("Text","/fixture"),
            "connection":literal("Text","synthetic-connection")}),
        json!({"text":"response"})
    )]);
    source["subflows"] = json!([inner]);
    source["body"] = json!([call("ask", "service", json!({}), json!({}))]);
    let preview = preview_subflow_file(&bytes(&source)).unwrap();
    assert!(preview.capabilities.calls_web_servers);
    assert_eq!(preview.setup.len(), 1);
    assert_eq!(preview.setup[0].field, "inputs.connection");
    assert_eq!(preview.setup[0].step, id("request"));

    let mut draft = open(&flow());
    let imported = import(&mut draft, &source);
    assert_eq!(imported.setup.len(), 1);
    assert_eq!(imported.setup[0].field, "inputs.connection");
    assert_eq!(imported.setup[0].action, HTTP_REQUEST_ID);
    let doc = draft.editor().document();
    let step = &doc
        .subflow(&imported.setup[0].subflow)
        .unwrap()
        .document
        .body()[0];
    assert_eq!(step.id(), &imported.setup[0].step);
    let Node::Action {
        action: lensweft_editor::Action::Catalog(action),
        ..
    } = step
    else {
        panic!("step kept for setup");
    };
    assert!(!action.bindings().inputs.contains_key("connection"));
    assert_eq!(
        action.bindings().inputs["host"],
        Input::Text("synthetic".into())
    );

    source["resources"] = json!([{"kind":"grant"}]);
    refused(
        &flow(),
        &bytes(&source),
        ImportSubflowError::UnsupportedContent,
    );
    source["resources"] = json!([]);
    source["subflows"][0]["body"][0]["policy"] = json!({"confirmed":true});
    refused(
        &flow(),
        &bytes(&source),
        ImportSubflowError::UnsupportedContent,
    );
}

#[test]
fn preview_descends_through_both_arms_of_an_if() {
    let mut source = flow();
    source["variables"] = json!([var("contents", "Text", "local")]);
    source["body"] = json!([{"kind":"if","id":"choose","condition":literal("Boolean",true),
        "then":[action("read","file.read_text",1,json!({"path":literal("FilePath","fixture.txt"),
            "encoding":literal("Text","utf-8")}),json!({"text":"contents"}))],
        "else":[log("note")]}]);
    let preview = preview_subflow_file(&bytes(&source)).unwrap();
    assert_eq!(preview.step_count, 3);
    assert!(preview.capabilities.reads_files);
    assert!(!preview.capabilities.writes_files);
}

#[test]
fn remaps_table_row_columns_and_browser_session_references() {
    let mut source = flow();
    source["variables"] = json!([
        var("table", "DataTable", "input"),
        var("index", "Text", "local"),
        var("cell", "Text", "local"),
        var("session", "BrowserSession", "local")
    ]);
    source["body"] = json!([
        action("start","browser.launch",1,
            json!({"profile":literal("Text","fixture"),"headless":literal("Boolean",true)}),
            json!({"session":"session"})),
        {"kind":"for_each","id":"rows","version":2,"items":"table","item":"index",
         "cells":[{"column":{"table_id":"table","provider_id":"p","schema_id":"s",
             "schema_revision":"r","column_id":"Name"},"item":"cell"}],
         "body":[action("notice","system.log",1,json!({"message":from("cell")}),json!({}))]},
        action("close","browser.close",1,json!({"session":from("session")}),json!({}))
    ]);
    let preview = preview_subflow_file(&bytes(&source)).unwrap();
    assert_eq!(preview.step_count, 4);
    assert!(preview.capabilities.opens_browser);
    let OpenedWorkflow::Editable(mut draft) =
        lensweft_editor::workflow::column_identity::saved::decode_for_run(&bytes(&source)).unwrap()
    else {
        panic!("the table fixture must open on the supported table route");
    };
    let imported = import(&mut draft, &source);
    let copied = draft.open_subflow(&imported.subflow).unwrap();
    let doc = copied.editor().document();
    let table = &doc.variables()[0].id;
    let session = &doc.variables()[3].id;
    assert_ne!(table, &id("table"));
    assert_ne!(session, &id("session"));
    let Node::ForEach { items, cells, .. } = &doc.body()[1] else {
        panic!("the row loop was copied");
    };
    assert_eq!(items, table);
    let wire: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    let subflow_body = &wire["subflows"][0]["body"];
    assert_eq!(
        subflow_body[1]["cells"][0]["column"]["table_id"].as_str(),
        Some(table.as_str())
    );
    assert_eq!(cells[0].item, doc.variables()[2].id);
    assert_eq!(
        subflow_body[2]["inputs"]["session"]["id"].as_str(),
        Some(session.as_str())
    );
}

#[test]
fn refusal_preserves_redo_and_revision_exhaustion_is_typed() {
    let mut draft = open(&flow());
    import(&mut draft, &flow());
    draft.dispatch(Command::Undo).unwrap();
    let before = draft.to_bytes().unwrap();
    let mut target = gap(&draft);
    target.slot.left = Some(id("missing"));
    assert_eq!(
        draft.import_subflow_file(&target, &bytes(&flow())),
        Err(ImportSubflowError::Target)
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert!(draft.can_redo());
    draft.redo().unwrap();

    let mut dest = flow();
    dest["revision"] = json!(u64::MAX);
    refused(&dest, &bytes(&flow()), ImportSubflowError::HistoryLimit);
}
