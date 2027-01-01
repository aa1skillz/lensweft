use std::collections::HashSet;

use lensweft_catalog::{Locale, HTTP_GET_VERSION, HTTP_REQUEST_ID};
use lensweft_editor::{
    workflow::{
        decode, preview_subflow_file, ImportBindingPreview, ImportEffect, ImportSubflowError,
        ImportSubflowTarget, ImportValueKind, OpenedWorkflow, WorkflowDraft, MAX_JSON_DEPTH,
        MAX_WORKFLOW_BYTES,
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
    let preview = preview_subflow_file(&bytes(source)).unwrap();
    draft.import_subflow_file(&gap(draft), &preview).unwrap()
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
    assert_eq!(preview.name(), "Sample");
    assert_eq!(preview.step_count(), 3);
    assert_eq!(preview.nested_subflows(), 1);
    assert_eq!(
        preview
            .inputs()
            .iter()
            .map(|port| port.ty)
            .collect::<Vec<_>>(),
        [Scalar::Text, Scalar::FilePath, Scalar::Boolean]
    );
    assert_eq!(preview.outputs()[0].ty, Scalar::Text);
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
    let preview = preview_subflow_file(&bytes(&flow())).unwrap();
    let imported = draft.import_subflow_file(&target, &preview).unwrap();
    let doc = draft.editor().document();
    let body = doc.subflow(&id("owner")).unwrap().document.body();
    let then = body[0].branch(Branch::Then).unwrap();
    assert_eq!(
        then.iter().map(Node::id).collect::<Vec<_>>(),
        [&id("first"), &imported.call, &id("last")]
    );
    let before = draft.to_bytes().unwrap();
    assert_eq!(
        draft.import_subflow_file(&target, &preview),
        Err(ImportSubflowError::Target)
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
}

fn refused(dest: &Value, source: &[u8], expected: ImportSubflowError) {
    let mut draft = open(dest);
    let before = draft.to_bytes().unwrap();
    let result = preview_subflow_file(source)
        .and_then(|preview| draft.import_subflow_file(&gap(&draft), &preview));
    assert_eq!(result, Err(expected));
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
            .nested_subflows(),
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
    assert!(preview.capabilities().calls_web_servers);
    assert_eq!(preview.setup().len(), 1);
    assert_eq!(preview.setup()[0].field, "inputs.connection");
    assert_eq!(preview.setup()[0].step, id("request"));
    assert_eq!(
        preview.setup()[0].display_sign_in,
        Some(ImportBindingPreview::Literal {
            type_name: "Text".into(),
            value: r#""synthetic-connection""#.into(),
        })
    );
    let request = preview
        .steps()
        .iter()
        .find(|step| step.step == id("request"))
        .unwrap();
    assert_eq!(request.effects, &[ImportEffect::CallWebServers]);
    for (kind, value) in [
        (ImportValueKind::Address, r#""synthetic""#),
        (ImportValueKind::Path, r#""/fixture""#),
    ] {
        assert!(request.inputs.iter().any(|input| input.kind == kind
            && input.binding
                == ImportBindingPreview::Literal {
                    type_name: "Text".into(),
                    value: value.into(),
                }));
    }

    let mut draft = open(&flow());
    let imported = import(&mut draft, &source);
    assert_eq!(imported.setup.len(), 1);
    assert_eq!(imported.setup[0].field, "inputs.connection");
    assert_eq!(imported.setup[0].action, HTTP_REQUEST_ID);
    assert!(imported.setup[0].display_sign_in.is_none());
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
    assert_eq!(preview.step_count(), 3);
    assert!(preview.capabilities().reads_files);
    assert!(!preview.capabilities().writes_files);
}

#[test]
fn remaps_every_part_of_a_table_row_column_on_save_and_reopen() {
    let mut source = flow();
    source["variables"] = json!([
        var("table", "DataTable", "input"),
        var("index", "Text", "local"),
        var("cell", "Text", "local")
    ]);
    source["body"] = json!([
        {"kind":"for_each","id":"rows","version":2,"items":"table","item":"index",
         "cells":[{"column":{"table_id":"table","provider_id":"p","schema_id":"s",
             "schema_revision":"r","column_id":"Name"},"item":"cell"}],
         "body":[action("notice","system.log",1,json!({"message":from("cell")}),json!({}))]}
    ]);
    let preview = preview_subflow_file(&bytes(&source)).unwrap();
    assert_eq!(preview.step_count(), 2);
    let OpenedWorkflow::Editable(mut draft) =
        lensweft_editor::workflow::column_identity::saved::decode_for_run(&bytes(&source)).unwrap()
    else {
        panic!("the table fixture must open on the supported table route");
    };
    let imported = import(&mut draft, &source);
    let copied = draft.open_subflow(&imported.subflow).unwrap();
    let doc = copied.editor().document();
    let table = &doc.variables()[0].id;
    assert_ne!(table, &id("table"));
    let Node::ForEach { items, cells, .. } = &doc.body()[0] else {
        panic!("the row loop was copied");
    };
    assert_eq!(items, table);
    assert_eq!(cells[0].item, doc.variables()[2].id);
    let saved = draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) =
        lensweft_editor::workflow::column_identity::saved::decode_for_run(&saved).unwrap()
    else {
        panic!("an imported table workflow must reopen");
    };
    let wire: Value = serde_json::from_slice(&reopened.to_bytes().unwrap()).unwrap();
    assert_eq!(
        wire["subflows"][0]["body"][0]["cells"][0]["column"],
        json!({"table_id":table.as_str(),"provider_id":"p","schema_id":"s",
            "schema_revision":"r","column_id":"Name"})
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
    let preview = preview_subflow_file(&bytes(&flow())).unwrap();
    assert_eq!(
        draft.import_subflow_file(&target, &preview),
        Err(ImportSubflowError::Target)
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert!(draft.can_redo());
    draft.redo().unwrap();

    let mut dest = flow();
    dest["revision"] = json!(u64::MAX);
    refused(&dest, &bytes(&flow()), ImportSubflowError::HistoryLimit);
}

#[test]
fn javascript_v2_is_visible_in_the_preview_even_without_catalogue_capabilities() {
    let mut source = flow();
    source["variables"] = json!([var("result", "Integer", "output")]);
    source["body"] = json!([action(
        "script",
        "script.javascript",
        2,
        json!({"script":literal("JSON",json!({"code":"return {answer: 7};",
            "inputs":[],"results":[{"name":"answer","type":"Integer"}],"seconds":10}))}),
        json!({"answer":"result"})
    )]);
    let preview = preview_subflow_file(&bytes(&source)).unwrap();
    assert!(preview.capabilities().runs_javascript);
}

#[test]
fn refuses_a_named_browser_profile_before_import() {
    let mut source = flow();
    source["variables"] = json!([var("session", "BrowserSession", "local")]);
    source["body"] = json!([
        action(
            "start",
            "browser.launch",
            1,
            json!({"profile":literal("Text","fixture"),"headless":literal("Boolean",true)}),
            json!({"session":"session"})
        ),
        action(
            "close",
            "browser.close",
            1,
            json!({"session":from("session")}),
            json!({})
        )
    ]);
    refused(&flow(), &bytes(&source), ImportSubflowError::BrowserProfile);
}

#[test]
fn refuses_oversized_uncalled_definitions_and_the_combined_budget() {
    let mut inner = nested("unused");
    inner["body"] = json!((0..257)
        .map(|i| log(&format!("step-{i}")))
        .collect::<Vec<_>>());
    let mut source = flow();
    source["subflows"] = json!([inner]);
    refused(&flow(), &bytes(&source), ImportSubflowError::StepLimit);

    source["subflows"][0]["body"] = json!([]);
    source["subflows"][0]["variables"] = json!((0..257)
        .map(|i| var(&format!("source-{i}"), "Text", "local"))
        .collect::<Vec<_>>());
    refused(&flow(), &bytes(&source), ImportSubflowError::VariableLimit);

    source["subflows"][0]["variables"]
        .as_array_mut()
        .unwrap()
        .pop();
    let mut dest = flow();
    dest["variables"] = json!([var("destination", "Text", "local")]);
    refused(&dest, &bytes(&source), ImportSubflowError::VariableLimit);

    source["subflows"][0]["variables"] = json!([]);
    source["subflows"][0]["body"] = json!((0..255)
        .map(|i| log(&format!("step-{i}")))
        .collect::<Vec<_>>());
    dest["body"] = json!([log("destination")]);
    refused(&dest, &bytes(&source), ImportSubflowError::StepLimit);
    let mut empty = open(&flow());
    import(&mut empty, &source);
}

#[test]
fn refuses_controls_and_bidi_in_names() {
    let mut source = flow();
    for name in ["line\nbreak", "hidden\u{202e}direction", "mark\u{061c}"] {
        source["name"] = json!(name);
        refused(&flow(), &bytes(&source), ImportSubflowError::UnsafeName);
    }
}

#[test]
fn import_uses_the_snapshot_even_after_the_original_bytes_change() {
    let mut source = flow();
    source["name"] = json!("Reviewed");
    source["body"] = json!([log("before")]);
    let mut raw = bytes(&source);
    let preview = preview_subflow_file(&raw).unwrap();
    source["name"] = json!("Replacement");
    source["body"] = json!([log("after")]);
    raw.clear();
    raw.extend(bytes(&source));

    let mut draft = open(&flow());
    let imported = draft.import_subflow_file(&gap(&draft), &preview).unwrap();
    let imported_document = draft.open_subflow(&imported.subflow).unwrap();
    assert_eq!(imported_document.name(), "Reviewed");
    assert_eq!(preview.id(), &id("sample"));
    let replacement = preview_subflow_file(&raw).unwrap();
    assert_eq!(replacement.name(), "Replacement");
    assert_eq!(replacement.steps()[0].step, id("after"));
}

#[test]
fn preview_distinguishes_literal_variable_and_expression_bindings() {
    let mut source = flow();
    let mut second = var("other-source", "Text", "input");
    second["name"] = json!("source");
    source["variables"] = json!([var("source", "Text", "input"), second]);
    let mut inner = nested("helper");
    inner["variables"] = json!([var("message", "Text", "input")]);
    source["subflows"] = json!([inner]);

    let expression = json!({"kind":"text_parts","parts":[{"kind":"text","id":"source"}]});
    let bindings = [
        literal("Text", "Variable source"),
        from("source"),
        from("other-source"),
        literal("Text", ""),
        literal("Text", "\"\""),
        literal("Text", expression.to_string()),
        expression,
        json!({"kind":"text_parts","parts":[{"kind":"text","id":"other-source"}]}),
        literal("Text", "a\u{202e}\n"),
        literal("Text", r"a\u{202e}\n"),
    ];
    source["body"] = Value::Array(
        bindings
            .into_iter()
            .enumerate()
            .map(|(index, binding)| {
                call(
                    &format!("call-{index}"),
                    "helper",
                    json!({"message":binding}),
                    json!({}),
                )
            })
            .collect(),
    );

    let preview = preview_subflow_file(&bytes(&source)).unwrap();
    let bindings: Vec<_> = preview
        .steps()
        .iter()
        .map(|step| &step.inputs[0].binding)
        .collect();
    for locale in [Locale::En, Locale::Vi] {
        let mut seen = HashSet::new();
        for binding in &bindings {
            let line = binding.accessible_name(locale);
            assert!(
                seen.insert(line.clone()),
                "duplicate binding preview {line:?}"
            );
        }
    }
    assert_eq!(
        bindings[0].accessible_name(Locale::En),
        r#"Literal (Text) "Variable source""#
    );
    for (binding, variable) in [(&bindings[1], "source"), (&bindings[2], "other-source")] {
        assert_eq!(
            **binding,
            ImportBindingPreview::Variable {
                id: id(variable),
                name: "source".into()
            }
        );
        assert_eq!(
            binding.accessible_name(Locale::Vi),
            format!(r#"Biến "source" [{variable}]"#)
        );
    }
    assert_eq!(
        bindings[3].accessible_name(Locale::En),
        r#"Literal (Text) """#
    );
    assert_eq!(
        bindings[4].accessible_name(Locale::Vi),
        r#"Giá trị cố định (Text) "\"\"""#
    );
    assert!(matches!(
        bindings[6],
        ImportBindingPreview::Expression { .. }
    ));
    assert!(bindings[6]
        .accessible_name(Locale::En)
        .starts_with("Expression "));
    assert!(bindings[7]
        .accessible_name(Locale::Vi)
        .starts_with("Biểu thức "));
    assert_eq!(
        bindings[8].accessible_name(Locale::En),
        r#"Literal (Text) "a\u{202e}\n""#
    );
}

#[test]
fn preview_explains_stop_and_python_and_shows_full_escaped_source_and_defaults() {
    let mut source = flow();
    let mut default = var("input", "Text", "input");
    default["default"] = json!({"type":"Text","value":"a\u{200f}\t\\"});
    source["variables"] = json!([default]);

    let mut inner = nested("script-helper");
    inner["body"] = json!([
        action("python", "script.python", 2,
            json!({"script":literal("JSON",json!({"code":"# a\u{202e}\n# b\u{001b}",
                "inputs":[],"results":[],"seconds":10}))}),json!({})),
        {"id":"stop","kind":"stop","version":1}
    ]);
    source["subflows"] = json!([inner]);
    source["body"] = json!([call("invoke", "script-helper", json!({}), json!({}))]);

    let preview = preview_subflow_file(&bytes(&source)).unwrap();
    assert_eq!(preview.defaults()[0].input, id("input"));
    assert_eq!(
        preview.defaults()[0].binding.accessible_name(Locale::En),
        r#"Literal (Text) "a\u{200f}\t\\""#
    );
    assert_eq!(preview.step_count(), 3);
    assert_eq!(preview.steps()[0].callee, Some(id("script-helper")));
    let python = &preview.steps()[1];
    assert_eq!(python.workflow, id("script-helper"));
    assert_eq!(python.action, "script.python");
    assert_eq!(python.version, 2);
    assert_eq!(python.source.as_deref(), Some("# a\\u{202e}\\n# b\\u{1b}"));
    assert_eq!(
        python.effects[0].notice(lensweft_catalog::Locale::En),
        Some("Python runs with your own rights")
    );
    assert_eq!(
        preview.steps()[2].effects[0].notice(lensweft_catalog::Locale::En),
        Some("Stop ends the calling workflow")
    );
}

#[test]
fn preview_distinguishes_opposite_typed_if_conditions() {
    let names = [false, true].map(|condition| {
        let mut source = flow();
        source["body"] = json!([{"kind":"if","version":2,"id":"choice",
            "condition":literal("Boolean",condition),"then":[],"else":[]}]);
        preview_subflow_file(&bytes(&source)).unwrap().steps()[0]
            .inputs
            .iter()
            .map(|input| input.binding.accessible_name(Locale::En))
            .collect::<Vec<_>>()
    });
    assert_ne!(names[0], names[1]);
}

#[test]
fn preview_distinguishes_python_code_after_the_first_line() {
    let names = ["# East", "# West"].map(|last_line| {
        let mut source = flow();
        let code = format!("# shared first line\n{last_line}");
        source["body"] = json!([action(
            "python",
            "script.python",
            2,
            json!({"script":literal("JSON",json!({"code":code,
                "inputs":[],"results":[],"seconds":10}))}),
            json!({})
        )]);
        let preview = preview_subflow_file(&bytes(&source)).unwrap();
        [Locale::En, Locale::Vi]
            .map(|locale| preview.steps()[0].inputs[0].binding.accessible_name(locale))
    });
    for (east, west) in names[0].iter().zip(&names[1]) {
        assert_ne!(east, west);
        assert!(east.contains("# shared first line"), "{east}");
        assert!(east.contains('2'), "{east}");
    }
}

fn disclosure_fixture() -> Value {
    let mut source = editable_source();
    let variables = source["variables"].as_array_mut().unwrap();
    variables.extend([
        var("other-text", "Text", "input"),
        var("other-ready", "Boolean", "input"),
        var("other-out", "Text", "output"),
        var("unused", "Text", "local"),
        var("table", "DataTable", "input"),
        var("index", "Text", "local"),
        var("cell", "Text", "local"),
        var("other-cell", "Text", "local"),
        var("parts", "List", "local"),
        var("parts-alt", "List", "local"),
        var("word", "Text", "local"),
        var("other-word", "Text", "local"),
        var("response", "Text", "local"),
    ]);
    let subflows = source["subflows"].as_array_mut().unwrap();
    subflows[0]["variables"].as_array_mut().unwrap().extend([
        var("helper-alt-in", "Text", "input"),
        var("helper-alt-out", "Text", "output"),
    ]);
    subflows.extend([nested("empty-first"), nested("empty-second")]);

    let body = source["body"].as_array_mut().unwrap();
    body.extend([
        json!({"kind":"if","id":"legacy-if","disabled":false,"condition":literal("Boolean",true),
            "then":[log("legacy-then")],"else":[action("legacy-else", "system.log", 1,
                json!({"message":literal("Text","else")}), json!({}))]}),
        json!({"kind":"if","id":"typed-if","version":2,"condition":from("ready"),
            "then":[log("typed-then")],"else":[]}),
        json!({"kind":"if","id":"rule-if","version":2,"condition":{
            "kind":"rules","match":"all","rules":[
                {"source":"given","compare":{"kind":"text","ignore_case":false},"op":"eq",
                 "values":[{"kind":"literal","value":"demo"}]},
                {"source":"other-text","compare":{"kind":"text","ignore_case":true},"op":"ne",
                 "values":[from("given")]}
            ]},"then":[],"else":[]}),
        action(
            "split",
            "text.split",
            1,
            json!({"text":literal("Text","a,b"),"delimiter":literal("Text",",")}),
            json!({"parts":"parts"}),
        ),
        action(
            "split-alt",
            "text.split",
            1,
            json!({"text":literal("Text","x-y"),"delimiter":literal("Text","-")}),
            json!({"parts":"parts-alt"}),
        ),
        json!({"kind":"for_each","id":"list","items":"parts","item":"word","body":[
            {"kind":"break","id":"break-list","version":1}]}),
        json!({"kind":"for_each","id":"rows","version":2,"items":"table","item":"index",
            "cells":[{"column":{"table_id":"table","provider_id":"p","schema_id":"s",
                "schema_revision":"r","column_id":"Name"},"item":"cell"}],
            "body":[{"kind":"continue","id":"continue-row","version":1}]}),
        json!({"kind":"try","id":"try","version":1,"attempts":2,"wait_seconds":1,
            "body":[log("attempt")],"catch":[log("recover")]}),
        call(
            "expression",
            "helper",
            json!({"helper-in":{"kind":"text_parts","parts":[
            {"kind":"literal","value":"value: "},{"kind":"text","id":"given"}]}}),
            json!({}),
        ),
        call("choose-helper", "empty-first", json!({}), json!({})),
        action(
            "python",
            "script.python",
            2,
            json!({"script":literal("JSON",json!({"code":"# shared\n# first",
                "inputs":[{"name":"word","id":"given","type":"Text"}],
                "results":[{"name":"answer","type":"Text"}],"seconds":10}))}),
            json!({"answer":"out"}),
        ),
        action(
            "javascript",
            "script.javascript",
            2,
            json!({"script":literal("JSON",json!({"code":"return {answer: 7};",
                "inputs":[],"results":[{"name":"answer","type":"Integer"}],"seconds":10}))}),
            json!({"answer":"result"}),
        ),
        action(
            "request",
            HTTP_REQUEST_ID,
            HTTP_GET_VERSION,
            json!({"host":literal("Text","synthetic"),"path":literal("Text","/fixture"),
                "connection":literal("Text","synthetic-connection")}),
            json!({"text":"response"}),
        ),
        json!({"kind":"stop","id":"finish","version":1}),
    ]);
    source["variables"].as_array_mut().unwrap().extend([
        var("result", "Integer", "local"),
        var("other-result", "Integer", "local"),
    ]);
    source
}

fn wire_leaves(value: &Value, path: &str, visit: &mut impl FnMut(&str, &Value)) {
    match value {
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                wire_leaves(item, &format!("{path}/{index}"), visit);
            }
        }
        Value::Object(fields) => {
            for (name, field) in fields {
                wire_leaves(field, &format!("{path}/{name}"), visit);
            }
        }
        leaf => visit(path, leaf),
    }
}

#[test]
fn changing_each_import_wire_leaf_changes_disclosure_or_is_refused() {
    let source = disclosure_fixture();
    use lensweft_editor::workflow::column_identity::saved::decode_for_run;

    let preview = preview_subflow_file(&bytes(&source)).expect("fixture must be importable");
    let original = [Locale::En, Locale::Vi].map(|locale| disclosure_text(&preview, locale));
    for (jump, owner) in [("break-list", "list"), ("continue-row", "rows")] {
        let step = preview
            .steps()
            .iter()
            .find(|step| step.step == id(jump))
            .unwrap();
        assert_eq!(step.loop_target, Some(id(owner)));
    }
    let mut changed = 0;
    let mut refused = 0;
    let mut exceptions = 0;
    let mut failures = Vec::new();
    wire_leaves(&source, "", &mut |path, leaf| {
        let key = path.rsplit('/').next().unwrap();
        let replacement = match key {
            "kind" if leaf == "break" => json!("continue"),
            "kind" if leaf == "continue" => json!("break"),
            "action" | "kind" => json!("unknown"),
            "schema_version" => json!(2),
            "version" => json!(99),
            "type" if path.ends_with("/default/type") => json!("Integer"),
            "type" => json!(if leaf == "Text" { "Boolean" } else { "Text" }),
            "scope" => json!(if leaf == "local" { "output" } else { "local" }),
            "id" if leaf == "given" && !path.starts_with("/variables/") => json!("other-text"),
            "id" if leaf == "ready" && !path.starts_with("/variables/") => json!("other-ready"),
            "id" | "workflow_id" => json!("renamed"),
            "subflow" if leaf == "empty-first" => json!("empty-second"),
            "source" if leaf == "given" => json!("other-text"),
            "source" => json!("given"),
            "table_id" => json!("other-table"),
            "match" => json!("any"),
            "op" if leaf == "eq" => json!("ne"),
            "op" => json!("eq"),
            "orientation" => json!("vertical"),
            "code" if leaf == "# shared\n# first" => json!("# shared\n# second"),
            _ => match leaf {
                Value::Bool(flag) => json!(!flag),
                Value::Number(number) => json!(number.as_u64().unwrap() + 1),
                Value::String(text) => match text.as_str() {
                    "out" => json!("other-out"),
                    "parts" if key == "items" => json!("parts-alt"),
                    "result" => json!("other-result"),
                    "word" if key == "item" => json!("other-word"),
                    "cell" => json!("other-cell"),
                    _ => json!(format!("{text}x")),
                },
                _ => panic!("unhandled fixture leaf {path}"),
            },
        };
        assert_ne!(*leaf, replacement, "{path}");
        let mut edited = source.clone();
        *edited.pointer_mut(path).unwrap() = replacement;

        let structural_metadata = path.contains("/layout/")
            || path == "/revision"
            || path == "/workflow_id"
            // Occurrence IDs are remapped on import. References to variables,
            // columns and callees are exercised independently below.
            || key == "id" && path.contains("/body/")
                && !path.contains("/inputs/") && !path.contains("/condition/");
        if structural_metadata {
            exceptions += 1;
            return;
        }

        let edited = bytes(&edited);
        let preview = preview_subflow_file(&edited);
        if !matches!(decode_for_run(&edited), Ok(OpenedWorkflow::Editable(_))) {
            // Changing one leaf of a closed tag or cross-reference can make
            // the wire inadmissible. Verify the import also refuses it.
            assert!(preview.is_err(), "{path} bypassed wire validation");
            refused += 1;
            return;
        }
        let preview = preview.unwrap_or_else(|error| panic!("{path} should import: {error:?}"));
        for (index, locale) in [Locale::En, Locale::Vi].into_iter().enumerate() {
            if original[index] == disclosure_text(&preview, locale) {
                failures.push(format!("{path} is missing from {locale:?} disclosure"));
            }
        }
        changed += 1;
    });
    assert!(failures.is_empty(), "{failures:#?}");
    assert!(
        changed >= 60 && refused > 0 && exceptions > 0,
        "{changed}/{refused}/{exceptions}"
    );

    // Layout positions, groups and orientation are authoring metadata.
    // Revision is an edit counter. The workflow and node occurrence IDs are
    // replaced on import. An import can only admit absent or false "disabled".
    // Collection keys and moves are not scalar leaves. The parent and branch
    // must be disclosed even if the same sequence of rows results.
    let mut moved = source.clone();
    let step = moved["body"][3]["then"]
        .as_array_mut()
        .unwrap()
        .pop()
        .unwrap();
    moved["body"][3]["else"].as_array_mut().unwrap().push(step);
    let mut swapped = source.clone();
    swapped["body"][2]["then"] = source["body"][2]["else"].clone();
    swapped["body"][2]["else"] = source["body"][2]["then"].clone();
    let mut renamed_input = source.clone();
    renamed_input["body"][0]["inputs"] = json!({"helper-alt-in":from("given")});
    let mut renamed_output = source.clone();
    renamed_output["body"][0]["outputs"] = json!({"helper-alt-out":"out"});
    for edited in [moved, swapped, renamed_input, renamed_output] {
        let preview = preview_subflow_file(&bytes(&edited)).expect("structural edit must import");
        for (index, locale) in [Locale::En, Locale::Vi].into_iter().enumerate() {
            assert_ne!(original[index], disclosure_text(&preview, locale));
        }
    }
}

fn disclosure_text(
    preview: &lensweft_editor::workflow::SubflowFilePreview,
    locale: Locale,
) -> Vec<String> {
    use lensweft_editor::workflow::ImportStepPreview;

    let mut text = Vec::new();
    for (id, name, variables) in preview.documents() {
        text.push(format!("{} {name:?}", id.as_str()));
        text.extend(variables.iter().map(|var| {
            format!(
                "{} {:?} {:?} {:?}",
                var.id.as_str(),
                var.name,
                var.ty,
                var.scope
            )
        }));
    }
    for default in preview.defaults() {
        text.push(format!(
            "{} {}",
            default.input.as_str(),
            default.binding.accessible_name(locale)
        ));
    }
    for step in preview.steps() {
        // Branch, step identity and position in this sequence let a screen
        // put the row under the right parent arm.
        text.push(format!(
            "{} {} {} {:?} {:?} {:?} {:?}",
            step.name,
            step.action,
            step.version,
            step.parent,
            step.callee,
            step.loop_target,
            step.source,
        ));
        for (direction, bindings) in [("input", &step.inputs), ("output", &step.outputs)] {
            text.extend(bindings.iter().map(|arg| {
                format!(
                    "{direction} {} {}",
                    arg.field,
                    arg.binding.accessible_name(locale)
                )
            }));
        }
        text.extend(step.row_cells.iter().map(ImportStepPreview::row_cell_text));
    }
    for setup in preview.setup() {
        if let Some(binding) = &setup.display_sign_in {
            text.push(format!(
                "{} {}",
                setup.field,
                binding.accessible_name(locale)
            ));
        }
    }
    text
}

#[test]
fn large_literals_and_scripts_disclose_every_page_including_a_changed_tail() {
    let prefix = "đ".repeat(4096);
    let cases = ["east", "west"].map(|tail| {
        let mut source = flow();
        let value = format!("{prefix}{tail}");
        source["body"] = json!([
            action(
                "log",
                "system.log",
                1,
                json!({"message":literal("Text",value.clone())}),
                json!({})
            ),
            action(
                "python",
                "script.python",
                2,
                json!({"script":literal("JSON",json!({"code":format!("# {value}"),
                    "inputs":[],"results":[],"seconds":10}))}),
                json!({})
            ),
        ]);
        let preview = preview_subflow_file(&bytes(&source)).unwrap();
        let script = &preview.steps()[1];
        (
            preview.steps()[0].inputs[0]
                .binding
                .accessible_name(Locale::En),
            script.inputs[0].binding.accessible_name(Locale::En),
            script.source.clone().unwrap(),
        )
    });
    for (east, west) in [
        (&cases[0].0, &cases[1].0),
        (&cases[0].1, &cases[1].1),
        (&cases[0].2, &cases[1].2),
    ] {
        assert_ne!(east, west);
        assert!(east.starts_with("Literal (Text) \"đ") || east.contains("# đ"));
        for (text, tail) in [(east, "east"), (west, "west")] {
            let pages = lensweft_editor::workflow::SubflowFilePreview::pages(text);
            let pages: Vec<_> = pages.collect();
            assert!(pages.len() > 1 && pages.iter().all(|p| p.len() <= 512));
            assert_eq!(pages.concat(), *text);
            assert!(pages.last().unwrap().contains(tail));
        }
    }
}

#[test]
fn invisible_changes_remain_visible_in_both_languages_and_across_page_boundaries() {
    use lensweft_editor::workflow::SubflowFilePreview;
    let prefix = "Đơn hàng ".repeat(90);
    for mark in [
        "\u{200b}",
        "\u{200c}",
        "\u{200d}",
        "\u{feff}",
        "\u{2060}",
        "\u{202e}",
        "\u{061c}",
        "\u{200f}",
        "\u{ad}",
        "\u{a0}",
        "\u{202f}",
        "\u{2007}",
        "\u{3000}",
        "\u{e0061}",
        "\u{fe0f}",
        "\u{34f}",
        "\u{115f}",
        "\u{3164}",
        "\u{1b}",
        "\n",
        "\t",
        "\r",
        "\u{301}",
    ] {
        let cases = [
            "",
            mark,
            &format!("\\u{{{:x}}}", mark.chars().next().unwrap() as u32),
        ]
        .map(|suffix| {
            let mut source = flow();
            let word = format!("{prefix}{suffix}Shop");
            source["body"] = json!([
                action(
                    "log",
                    "system.log",
                    1,
                    json!({"message":literal("Text",word.clone())}),
                    json!({})
                ),
                action(
                    "code",
                    "script.python",
                    2,
                    json!({"script":literal("JSON",json!({
                        "code":format!("# head\n# {word}"),"inputs":[],"results":[],"seconds":10
                    }))}),
                    json!({})
                )
            ]);
            preview_subflow_file(&bytes(&source)).unwrap()
        });
        for locale in [Locale::En, Locale::Vi] {
            for index in 0..2 {
                let mut seen = HashSet::new();
                for case in &cases {
                    let line = case.steps()[index].inputs[0]
                        .binding
                        .accessible_name(locale);
                    let visible = SubflowFilePreview::pages(&line)
                        .collect::<String>()
                        .replace(mark, "");
                    assert!(visible.contains(&prefix));
                    assert!(seen.insert(visible), "{mark:?} in {index} ({locale:?})");
                }
            }
        }
    }
}

#[test]
fn names_in_every_preview_surface_distinguish_composition_and_invisible_spaces() {
    let mut names = HashSet::new();
    for name in ["Lá", "La\u{301}", "L\u{200b}á", "L\\u{200b}á"] {
        let mut source = flow();
        source["name"] = json!(name);
        let mut input = var("shop", "Text", "input");
        input["name"] = json!(name);
        source["variables"] = json!([input]);
        let mut step = action(
            "log",
            "system.log",
            1,
            json!({"message":from("shop")}),
            json!({}),
        );
        step["label"] = json!(name);
        source["body"] = json!([step]);
        let preview = preview_subflow_file(&bytes(&source)).unwrap();
        let shown = preview.name();
        assert_eq!(preview.documents().next().unwrap().2[0].name, shown);
        assert_eq!(preview.inputs()[0].name, shown);
        assert_eq!(preview.steps()[0].name, shown);
        assert!(!shown.contains('\u{200b}'));
        assert!(names.insert(shown.to_owned()));
        if name.contains('\u{301}') {
            assert!(shown.contains("301"));
        }
    }
}
