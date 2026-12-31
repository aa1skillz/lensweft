use lensweft_catalog::{availability, Availability, Kind, Role, ENTRIES};
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Binding, Bindings, Branch, BranchStep, Change, Command, EditError, EditorSession, Id,
    Input, InsertionSlot, Node, Scalar, Scope, Variable, WorkflowDocument,
};
use serde_json::{json, Value};

#[path = "catalog_authoring/atomic_text_locals.rs"]
mod atomic_text_locals;

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn editable(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("expected editable draft")
    };
    draft
}
fn wire(draft: &WorkflowDraft) -> Value {
    serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap()
}
fn draft() -> WorkflowDraft {
    let vars = [
        ("src", Scope::Input, Scalar::Text),
        ("flag", Scope::Input, Scalar::Boolean),
        ("dest", Scope::Local, Scalar::Text),
        ("out", Scope::Output, Scalar::Text),
    ]
    .map(|(name, scope, ty)| Variable {
        id: id(name),
        name: name.into(),
        scope,
        ty,
    });
    let body = vec![Node::If {
        id: id("parent"),
        condition: true,
        then_body: vec![],
        else_body: vec![],
    }];
    WorkflowDraft::new(
        "demo",
        EditorSession::new(
            WorkflowDocument::with_variables(id("flow"), 7, body, vars.into()).unwrap(),
        ),
    )
}

fn insert(action: Action) -> Command {
    Command::InsertAction {
        slot: InsertionSlot {
            workflow: id("flow"),
            revision: 7,
            scope: vec![BranchStep {
                parent: id("parent"),
                branch: Branch::Then,
            }],
            left: None,
            right: None,
        },
        node_id: id("step"),
        action,
    }
}

fn trim() -> Action {
    Action::catalog(
        "text.trim",
        1,
        Bindings {
            inputs: [("text".into(), Input::Text(" original ".into()))].into(),
            outputs: [("text".into(), id("dest"))].into(),
        },
    )
    .unwrap()
}

fn edit(revision: u64, change: Change) -> Command {
    Command::SetBinding {
        workflow: id("flow"),
        revision,
        node_id: id("step"),
        binding: Binding::Field {
            action: "text.trim".into(),
            version: 1,
            change,
        },
    }
}

fn input(value: Option<Input>) -> Change {
    Change::Input {
        key: "text".into(),
        value,
    }
}
fn output(value: Option<&str>) -> Change {
    Change::Output {
        key: "text".into(),
        value: value.map(id),
    }
}

#[test]
fn same_key_is_independent_across_directions_and_history() {
    let mut d = draft();
    let initial = wire(&d);
    d.dispatch(insert(trim())).unwrap();
    let inserted = wire(&d);
    let edit_input = edit(8, input(Some(Input::Variable(id("src")))));
    d.dispatch(edit_input.clone()).unwrap();
    let mut expected = inserted.clone();
    expected["revision"] = json!(9);
    expected["body"][0]["then"][0]["inputs"]["text"] = json!({"kind":"variable","id":"src"});
    assert_eq!(wire(&d), expected);
    d.dispatch(edit(9, output(Some("out")))).unwrap();
    d.dispatch(edit(10, output(Some("out")))).unwrap();
    expected["revision"] = json!(10);
    expected["body"][0]["then"][0]["outputs"]["text"] = json!("out");
    assert_eq!(wire(&d), expected);
    let reopened = editable(&d.to_bytes().unwrap());
    assert_eq!(reopened.editor().document(), d.editor().document());
    assert_eq!(wire(&reopened), expected);
    for (revision, mut previous) in [(11, expected), (12, inserted), (13, initial)] {
        d.dispatch(Command::Undo).unwrap();
        if revision == 11 {
            previous["body"][0]["then"][0]["outputs"]["text"] = json!("dest");
        }
        previous["revision"] = json!(revision);
        assert_eq!(wire(&d), previous);
        for stale in [edit_input.clone(), insert(trim())] {
            assert!(matches!(
                d.dispatch(stale),
                Err(EditError::StaleRevision { .. })
            ));
            assert_eq!(wire(&d), previous);
        }
    }
    assert!(!d.editor().can_undo());
}

#[test]
fn invalid_changes_preserve_revision_document_and_undo() {
    let mut d = draft();
    d.dispatch(insert(trim())).unwrap();
    let original = wire(&d);
    for change in [
        input(None),
        output(None),
        input(Some(Input::Boolean(true))),
        input(Some(Input::Variable(id("flag")))),
        input(Some(Input::Variable(id("dest")))),
        output(Some("src")),
        output(Some("missing")),
        Change::Input {
            key: "other".into(),
            value: Some(Input::Text("x".into())),
        },
    ] {
        assert!(d.dispatch(edit(8, change)).is_err());
        assert_eq!(wire(&d), original);
    }
    for (action, version) in [("text.replace", 1), ("text.trim", 2)] {
        assert_eq!(
            d.dispatch(Command::SetBinding {
                workflow: id("flow"),
                revision: 8,
                node_id: id("step"),
                binding: Binding::Field {
                    action: action.into(),
                    version,
                    change: output(Some("out"))
                }
            }),
            Err(EditError::InvalidBinding)
        );
    }
    assert_eq!(wire(&d), original);
    d.dispatch(Command::Undo).unwrap();
    assert!(!d.editor().can_undo());
    assert_eq!(wire(&d)["body"][0]["then"], json!([]));
}

#[test]
fn unsupported_wire_is_never_rewritten() {
    let mut d = draft();
    d.dispatch(insert(trim())).unwrap();
    for (key, value) in [
        ("action", json!("file.read")),
        ("action", json!("control.if")),
        ("version", json!(2)),
        ("policy", json!({"on_error":"pause"})),
        ("outputs", json!({})),
        ("outputs", json!({"text":"src"})),
        ("inputs", json!({})),
        ("inputs", json!({"text":{"kind":"variable","id":"flag"}})),
        (
            "inputs",
            json!({"text":{"kind":"field","base":{"kind":"variable","id":"src"},"key":"text"}}),
        ),
        ("inputs", json!({"text":{"kind":"resource","id":"src"}})),
        (
            "inputs",
            json!({"text":{"kind":"literal","value":{"type":"Decimal","value":"12.3400"}}}),
        ),
    ] {
        let mut doc = wire(&d);
        doc["body"][0]["then"][0][key] = value;
        let bytes = serde_json::to_vec_pretty(&doc).unwrap();
        let OpenedWorkflow::ReadOnly(view) = decode(&bytes).unwrap() else {
            panic!("unexpected editable {key}")
        };
        assert_eq!(view.original_bytes(), bytes);
    }
}

#[test]
fn measure_complete_text_authoring_against_all_descriptors() {
    let mut supported = vec![];
    for entry in ENTRIES {
        let Kind::Action(action) = &entry.kind else {
            assert!(Action::catalog(entry.id, 1, Bindings::default()).is_err());
            continue;
        };
        let mut bindings = Bindings::default();
        for field in action.fields.iter().filter(|field| field.required) {
            if field.role == Role::Output {
                bindings.outputs.insert(field.key.into(), id("out"));
            } else {
                bindings
                    .inputs
                    .insert(field.key.into(), Input::Text("sample".into()));
            }
        }
        let Ok(node) = Action::catalog(entry.id, action.version, bindings) else {
            continue;
        };
        let mut d = draft();
        if entry.id == "excel.create" {
            // The symbolic Excel producer requires a new Local ExcelSession in
            // the same transaction, never this generic existing Text output.
            let before = d.to_bytes().unwrap();
            assert_eq!(d.dispatch(insert(node)), Err(EditError::InvalidBinding));
            assert_eq!(d.to_bytes().unwrap(), before);
            continue;
        }
        if matches!(
            (entry.id, action.version),
            ("system.choose_file" | "system.choose_folder", 1)
        ) {
            // The typed choosers require a writable FilePath or FolderPath,
            // respectively, not the existing Text destination in this census.
            let before = d.to_bytes().unwrap();
            let undo_depth = d.editor().undo_depth();
            assert_eq!(d.dispatch(insert(node)), Err(EditError::InvalidBinding));
            assert_eq!(d.to_bytes().unwrap(), before);
            assert_eq!(d.editor().undo_depth(), undo_depth);
            continue;
        }
        if matches!(
            entry.id,
            "data.parse_json"
                | "date.parse"
                | "system.session"
                | "text.regex"
                | "text.split"
                | "text.count"
                | "text.index_of"
        ) {
            // This Text-only witness must not accept a JSON, Date, Integer, List or Record destination.
            assert_eq!(d.dispatch(insert(node)), Err(EditError::InvalidBinding));
            continue;
        }
        d.dispatch(insert(node)).unwrap();
        let bytes = d.to_bytes().unwrap();
        assert_eq!(editable(&bytes).editor().document(), d.editor().document());
        assert_eq!(
            availability(entry.id, Some(action.version)),
            Availability::Unsupported
        );
        supported.push(entry.id);
    }
    assert_eq!(
        supported,
        [
            "clipboard.read",
            "clipboard.write",
            "queue.raise_business",
            "system.environment",
            "system.log",
            "system.notify",
            "text.replace",
            "text.sanitize_filename",
            "text.trim",
            "var.set"
        ]
    );
}

#[test]
fn blank_log_insertion_is_atomic_but_saved_blanks_remain_repairable() {
    let mut d = draft();
    let before = d.to_bytes().unwrap();
    let root = d.editor().history_state();
    let catalog_log = |text: &str| {
        Action::catalog(
            "system.log",
            1,
            Bindings {
                inputs: [("message".into(), Input::Text(text.into()))].into(),
                ..Default::default()
            },
        )
        .unwrap()
    };
    let whitespace = " \r\n\t\u{a0}\u{3000}";
    for text in ["", whitespace] {
        for action in [
            Action::Log {
                message: text.into(),
            },
            catalog_log(text),
        ] {
            assert_eq!(d.dispatch(insert(action)), Err(EditError::InvalidBinding));
            assert_eq!(d.to_bytes().unwrap(), before);
            assert_eq!(d.editor().history_state(), root);
            assert_eq!(d.editor().undo_depth(), 0);
        }
    }

    let padded = " \t Xin chào ☕\r\n";
    d.dispatch(insert(catalog_log(padded))).unwrap();
    let mut saved = wire(&editable(&d.to_bytes().unwrap()));
    let message = "/body/0/then/0/inputs/message/value/value";
    assert_eq!(saved.pointer(message).unwrap(), padded);
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(d.editor().history_state(), root);
    assert_eq!(wire(&d)["body"], wire(&draft())["body"]);

    *saved.pointer_mut(message).unwrap() = json!(whitespace);
    let mut imported = editable(&serde_json::to_vec(&saved).unwrap());
    imported
        .dispatch(Command::SetBinding {
            workflow: id("flow"),
            revision: 8,
            node_id: id("step"),
            binding: Binding::LogMessage(padded.into()),
        })
        .unwrap();
    assert_eq!(wire(&imported).pointer(message).unwrap(), padded);
    imported.dispatch(Command::Undo).unwrap();
    assert_eq!(wire(&imported)["body"], saved["body"]);
}

#[test]
fn optional_field_removal_and_log_compatibility_use_existing_commands() {
    for (action, required) in [("queue.raise_business", "code"), ("system.log", "message")] {
        let mut d = draft();
        let bindings = Bindings {
            inputs: [(required.into(), Input::Text("demo".into()))].into(),
            ..Default::default()
        };
        let node = Action::catalog(action, 1, bindings).unwrap();
        if action == "system.log" {
            assert_eq!(
                node,
                Action::Log {
                    message: "demo".into()
                }
            );
        }
        d.dispatch(insert(node)).unwrap();
        let set = |revision, value| Command::SetBinding {
            workflow: id("flow"),
            revision,
            node_id: id("step"),
            binding: Binding::Field {
                action: action.into(),
                version: 1,
                change: Change::Input {
                    key: "message".into(),
                    value,
                },
            },
        };
        d.dispatch(set(8, Some(Input::Text("updated".into()))))
            .unwrap();
        let updated = wire(&d);
        assert_eq!(
            updated["body"][0]["then"][0]["inputs"]["message"],
            json!({"kind":"literal","value":{"type":"Text","value":"updated"}})
        );
        if action == "system.log" {
            assert_eq!(d.dispatch(set(9, None)), Err(EditError::InvalidBinding));
            d.dispatch(Command::SetBinding {
                workflow: id("flow"),
                revision: 9,
                node_id: id("step"),
                binding: Binding::LogMessage("rail".into()),
            })
            .unwrap();
        } else {
            d.dispatch(set(9, None)).unwrap();
            assert!(wire(&d)["body"][0]["then"][0]["inputs"]
                .get("message")
                .is_none());
        }
        d.dispatch(Command::Undo).unwrap();
        assert_eq!(wire(&d)["body"], updated["body"]);
    }
}

#[test]
fn insertion_rechecks_variables_in_the_destination_document() {
    let mut session = EditorSession::new(
        WorkflowDocument::new(id("flow"), 7, draft().editor().document().body().to_vec()).unwrap(),
    );
    let before = session.document().clone();
    assert_eq!(
        session.dispatch(insert(trim())),
        Err(EditError::InvalidScope)
    );
    assert_eq!(session.document(), &before);
    assert!(!session.can_undo());
}

#[test]
fn scalar_binding_round_trips_match_the_supported_pairs() {
    use lensweft_catalog::{Choices, FieldType};
    let expected = [
        ("boolean.and", "literal"),
        ("boolean.and", "variable"),
        ("boolean.not", "literal"),
        ("boolean.not", "variable"),
        ("boolean.or", "literal"),
        ("boolean.or", "variable"),
        ("clipboard.read", "literal"),
        ("clipboard.read", "variable"),
        ("clipboard.write", "literal"),
        ("clipboard.write", "variable"),
        ("queue.raise_business", "literal"),
        ("queue.raise_business", "variable"),
        ("system.environment", "literal"),
        ("system.environment", "variable"),
        ("system.log", "literal"),
        ("system.log", "variable"),
        ("system.notify", "literal"),
        ("system.notify", "variable"),
        ("text.case", "literal"),
        ("text.compare", "literal"),
        ("text.replace", "literal"),
        ("text.replace", "variable"),
        ("text.sanitize_filename", "literal"),
        ("text.sanitize_filename", "variable"),
        ("text.trim", "literal"),
        ("text.trim", "variable"),
    ];
    let mut doc = wire(&draft());
    doc["variables"].as_array_mut().unwrap().push(json!({
        "id":"result", "name":"Result", "scope":"output", "type":"Boolean"
    }));
    let mut supported = Vec::new();
    for entry in ENTRIES {
        let Kind::Action(action) = &entry.kind else {
            continue;
        };
        // Output-only actions have identical wire data in both input modes.
        for mode in ["literal", "variable"] {
            let mut node = json!({
                "kind":"action", "id":"step", "label":"Tin nhắn", "disabled":false,
                "action":entry.id, "version":action.version, "inputs":{}, "outputs":{}
            });
            for field in action.fields {
                let (source, destination, literal) = match &field.ty {
                    FieldType::Text => {
                        let text = match &field.choices {
                            Choices::Known(values) => values[0],
                            _ => "  Cà phê\n\"xin chào\"  ",
                        };
                        ("src", "dest", json!({"type":"Text","value":text}))
                    }
                    FieldType::Boolean => {
                        ("flag", "result", json!({"type":"Boolean","value":true}))
                    }
                    _ => continue,
                };
                if field.role == Role::Output {
                    node["outputs"][field.key] = json!(destination);
                } else {
                    node["inputs"][field.key] = if mode == "literal" {
                        json!({"kind":"literal","value":literal})
                    } else {
                        json!({"kind":"variable","id":source})
                    };
                }
            }
            doc["body"] = json!([node]);
            let bytes = serde_json::to_vec_pretty(&doc).unwrap();
            let pair = (entry.id, mode);
            match decode(&bytes).unwrap_or_else(|err| panic!("{pair:?}: {err}")) {
                OpenedWorkflow::ReadOnly(view) => {
                    assert!(!expected.contains(&pair), "{pair:?}: {:?}", view.reason());
                    assert_eq!(view.original_bytes(), bytes);
                }
                OpenedWorkflow::Editable(opened) => {
                    assert!(expected.contains(&pair), "unexpected editable {pair:?}");
                    let saved = opened.to_bytes().unwrap();
                    assert_eq!(
                        serde_json::from_slice::<Value>(&saved).unwrap(),
                        doc,
                        "{pair:?}"
                    );
                    assert_eq!(editable(&saved).to_bytes().unwrap(), saved, "{pair:?}");
                    supported.push(pair);
                }
            }
        }
    }
    assert_eq!(supported, expected);
}

#[test]
fn rejected_edits_preserve_mixed_action_history() {
    let mut d = draft();
    let initial = wire(&d);
    let initial_state = d.editor().history_state();
    d.dispatch(insert(trim())).unwrap();
    let inserted = wire(&d);
    let inserted_state = d.editor().history_state();
    d.dispatch(Command::InsertAction {
        slot: InsertionSlot {
            workflow: id("flow"),
            revision: 8,
            scope: vec![],
            left: Some(id("parent")),
            right: None,
        },
        node_id: id("log"),
        action: Action::Log {
            message: "first".into(),
        },
    })
    .unwrap();
    let both = wire(&d);
    let both_state = d.editor().history_state();
    let set = |revision, node, binding| Command::SetBinding {
        workflow: id("flow"),
        revision,
        node_id: id(node),
        binding,
    };
    let field = |action: &str, change| Binding::Field {
        action: action.into(),
        version: 1,
        change,
    };
    for command in [
        set(9, "step", Binding::LogMessage("wrong kind".into())),
        set(
            9,
            "log",
            field("text.trim", input(Some(Input::Text("x".into())))),
        ),
        set(
            9,
            "log",
            field(
                "system.log",
                Change::Output {
                    key: "message".into(),
                    value: Some(id("out")),
                },
            ),
        ),
        set(
            9,
            "log",
            field(
                "system.log",
                Change::Input {
                    key: "message".into(),
                    value: Some(Input::Variable(id("flag"))),
                },
            ),
        ),
        set(9, "missing", Binding::LogMessage("missing".into())),
        edit(9, input(Some(Input::Boolean(false)))),
    ] {
        assert_eq!(d.dispatch(command), Err(EditError::InvalidBinding));
        assert_eq!(wire(&d), both);
        assert_eq!(d.editor().undo_depth(), 2);
        assert_eq!(d.editor().history_state(), both_state);
    }
    d.dispatch(edit(9, input(Some(Input::Text("changed".into())))))
        .unwrap();
    let changed = wire(&d);
    let changed_state = d.editor().history_state();
    assert_eq!(changed["revision"], 10);
    d.dispatch(set(10, "log", Binding::LogMessage("second".into())))
        .unwrap();
    let edited = wire(&d);
    let edited_state = d.editor().history_state();
    assert_eq!(edited["revision"], 11);
    assert_eq!(
        d.dispatch(set(9, "log", Binding::LogMessage("stale".into()))),
        Err(EditError::StaleRevision {
            expected: 9,
            actual: 11
        })
    );
    assert_eq!(wire(&d), edited);
    assert_eq!(d.editor().history_state(), edited_state);
    assert_eq!(d.editor().undo_depth(), 4);
    for (revision, mut previous, state) in [
        (12, changed, changed_state),
        (13, both, both_state),
        (14, inserted, inserted_state),
        (15, initial, initial_state),
    ] {
        assert_ne!(d.editor().history_state(), state);
        d.dispatch(Command::Undo).unwrap();
        assert_eq!(d.editor().history_state(), state);
        previous["revision"] = json!(revision);
        assert_eq!(wire(&d), previous);
    }
    let restored = wire(&d);
    assert!(!d.editor().can_undo());
    assert_eq!(d.dispatch(Command::Undo), Err(EditError::NothingToUndo));
    assert_eq!(wire(&d), restored);
    assert_eq!(d.editor().history_state(), initial_state);
}

// Same synthetic, single-node document as the pinned B03 admission proof.
// Authoring the path never opens it or grants file.read.
fn csv_document() -> Value {
    json!({
        "schema_version":1, "workflow_id":"demo", "name":"CSV", "revision":7,
        "variables":[{"id":"rows","name":"Rows","type":"DataTable","scope":"local"}],
        "resources":[], "subflows":[], "layout":{"positions":{}},
        "body":[{"id":"read_1","kind":"action","action":"csv.read","version":1,
            "inputs":{
                "path":{"kind":"literal","value":{"type":"FilePath","value":r"C:\fixture\input.csv"}},
                "delimiter":{"kind":"literal","value":{"type":"Text","value":","}},
                "encoding":{"kind":"literal","value":{"type":"Text","value":"utf-8"}}
            },"outputs":{"table":"rows"}}]
    })
}

#[test]
fn csv_read_round_trip_preserves_literal_and_typed_destination() {
    let doc = csv_document();
    let draft = editable(&serde_json::to_vec(&doc).unwrap());
    let model = draft.editor().document();
    assert_eq!(model.variables()[0].ty, Scalar::DataTable);
    let [Node::Action {
        id: node,
        action: Action::Catalog(action),
    }] = model.body()
    else {
        panic!("expected one catalog node")
    };
    assert_eq!(node.as_str(), "read_1");
    assert_eq!(
        action.bindings().inputs["path"],
        Input::FilePath(r"C:\fixture\input.csv".into())
    );
    assert_eq!(action.bindings().outputs["table"], model.variables()[0].id);
    assert_eq!(wire(&draft), doc);
    assert_eq!(
        editable(&draft.to_bytes().unwrap()).editor().document(),
        model
    );
    assert_eq!(availability("csv.read", Some(1)), Availability::Unsupported);
}

#[test]
fn csv_rebinding_checks_scope_and_type_without_consuming_undo() {
    let mut doc = csv_document();
    doc["variables"].as_array_mut().unwrap().extend([
        json!({"id":"src","name":"Source","type":"FilePath","scope":"input"}),
        json!({"id":"out","name":"Report","type":"DataTable","scope":"output"}),
        json!({"id":"locked","name":"Input","type":"DataTable","scope":"input"}),
        json!({"id":"wrong","name":"Other","type":"Text","scope":"local"}),
    ]);
    let mut draft = editable(&serde_json::to_vec(&doc).unwrap());
    let set = |revision, change| Command::SetBinding {
        workflow: id("demo"),
        revision,
        node_id: id("read_1"),
        binding: Binding::Field {
            action: "csv.read".into(),
            version: 1,
            change,
        },
    };
    let path = |value| Change::Input {
        key: "path".into(),
        value: Some(value),
    };
    let table = |value| Change::Output {
        key: "table".into(),
        value: Some(id(value)),
    };
    draft
        .dispatch(set(7, path(Input::Variable(id("src")))))
        .unwrap();
    let path_state = draft.editor().history_state();
    draft.dispatch(set(8, table("out"))).unwrap();
    let table_state = draft.editor().history_state();
    assert_ne!(table_state, path_state);
    let edited = wire(&draft);
    assert_eq!(edited["revision"], 9);
    assert_eq!(
        edited["body"][0]["inputs"]["path"],
        json!({"kind":"variable","id":"src"})
    );
    assert_eq!(edited["body"][0]["outputs"]["table"], "out");
    assert_eq!(wire(&editable(&draft.to_bytes().unwrap())), edited);
    for (change, error) in [
        (table("locked"), EditError::InvalidScope),
        (table("missing"), EditError::InvalidScope),
        (table("wrong"), EditError::InvalidBinding),
        (
            path(Input::Variable(id("locked"))),
            EditError::InvalidBinding,
        ),
        (
            path(Input::Text("file.csv".into())),
            EditError::InvalidBinding,
        ),
    ] {
        assert_eq!(draft.dispatch(set(9, change)), Err(error));
        assert_eq!(wire(&draft), edited);
        assert_eq!(draft.editor().history_state(), table_state);
    }
    draft.dispatch(set(9, table("out"))).unwrap();
    assert_eq!(draft.editor().history_state(), table_state);
    assert_eq!(draft.editor().undo_depth(), 2);
    assert_eq!(wire(&draft), edited);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().history_state(), path_state);
    assert_eq!(wire(&draft)["body"][0]["outputs"]["table"], "rows");

    // Reapplying identical content at the same depth creates a new branch.
    draft.dispatch(set(10, table("out"))).unwrap();
    assert_eq!(draft.editor().undo_depth(), 2);
    assert_eq!(wire(&draft)["body"], edited["body"]);
    assert_ne!(draft.editor().history_state(), table_state);
    assert_ne!(draft.editor().history_state(), path_state);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().history_state(), path_state);
    draft.dispatch(Command::Undo).unwrap();
    doc["revision"] = json!(13);
    assert_eq!(wire(&draft), doc);
    assert!(!draft.editor().can_undo());
}

#[test]
fn unsupported_csv_versions_bindings_and_destinations_preserve_original_bytes() {
    for (pointer, value) in [
        ("/body/0/version", json!(2)),
        ("/body/0/inputs/path/value/type", json!("Text")),
        ("/body/0/inputs/path", json!({"kind":"resource","id":"src"})),
        (
            "/body/0/inputs/path",
            json!({"kind":"field","base":{"kind":"variable","id":"src"},"key":"path"}),
        ),
        ("/body/0/outputs", json!({})),
        ("/variables/0/type", json!("Text")),
        ("/variables/0/scope", json!("input")),
        ("/body/0/inputs", {
            let mut inputs = csv_document()["body"][0]["inputs"].clone();
            inputs["schema"] = json!({"kind":"literal","value":{"type":"JSON","value":{}}});
            inputs
        }),
    ] {
        let mut doc = csv_document();
        *doc.pointer_mut(pointer).unwrap() = value;
        let bytes = serde_json::to_vec_pretty(&doc).unwrap();
        let OpenedWorkflow::ReadOnly(view) = decode(&bytes).unwrap() else {
            panic!("unexpected editable CSV at {pointer}")
        };
        assert_eq!(view.original_bytes(), bytes);
    }
}

fn workflow_input(ty: Scalar) -> Variable {
    Variable {
        id: id("source"),
        name: "Nguồn".into(),
        ty,
        scope: Scope::Input,
    }
}

fn declare(variable: Variable, revision: u64) -> Command {
    Command::DeclareWorkflowInput {
        workflow: id("flow"),
        revision,
        variable,
    }
}

#[test]
fn declare_bind_and_persist_workflow_inputs_with_separate_undo() {
    for (action, key, ty, kind, literal) in [
        (
            "text.trim",
            "text",
            Scalar::Text,
            "Text",
            Input::Text(" sample ".into()),
        ),
        (
            "file.read_text",
            "path",
            Scalar::FilePath,
            "FilePath",
            Input::FilePath("sample.txt".into()),
        ),
    ] {
        let mut d = draft();
        d.dispatch(insert(
            Action::catalog(
                action,
                1,
                Bindings {
                    inputs: [(key.into(), literal)].into(),
                    outputs: [("text".into(), id("dest"))].into(),
                },
            )
            .unwrap(),
        ))
        .unwrap();
        let mut initial = wire(&d);
        let original_state = d.editor().history_state();
        d.dispatch(declare(workflow_input(ty), 8)).unwrap();
        let declared_state = d.editor().history_state();
        assert_eq!(d.editor().undo_depth(), 2);
        let mut declared = initial.clone();
        declared["revision"] = json!(9);
        declared["variables"].as_array_mut().unwrap().push(json!({
            "id":"source", "name":"Nguồn", "type":kind, "scope":"input"
        }));
        assert_eq!(wire(&d), declared);
        let bind = |change| Command::SetBinding {
            workflow: id("flow"),
            revision: 9,
            node_id: id("step"),
            binding: Binding::Field {
                action: action.into(),
                version: 1,
                change,
            },
        };
        assert_eq!(
            d.dispatch(bind(output(Some("source")))),
            Err(EditError::InvalidScope)
        );
        assert_eq!(d.editor().history_state(), declared_state);
        assert_eq!(wire(&d), declared);
        d.dispatch(bind(Change::Input {
            key: key.into(),
            value: Some(Input::Variable(id("source"))),
        }))
        .unwrap();
        let mut expected = declared.clone();
        expected["revision"] = json!(10);
        expected["body"][0]["then"][0]["inputs"][key] = json!({"kind":"variable","id":"source"});
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("inputs.lwflow");
        d.save_as(&path).unwrap();
        let OpenedWorkflow::Editable(reopened) = lensweft_editor::workflow::open(&path).unwrap()
        else {
            panic!("expected editable input")
        };
        assert_eq!(wire(&reopened), expected);
        assert_eq!(reopened.editor().document(), d.editor().document());
        d.dispatch(Command::Undo).unwrap();
        declared["revision"] = json!(11);
        assert_eq!(wire(&d), declared);
        assert_eq!(d.editor().history_state(), declared_state);
        d.dispatch(Command::Undo).unwrap();
        initial["revision"] = json!(12);
        assert_eq!(wire(&d), initial);
        assert_eq!(d.editor().history_state(), original_state);
        d.dispatch(declare(workflow_input(ty), 12)).unwrap();
        assert_ne!(d.editor().history_state(), declared_state);
    }
}

#[test]
fn rejected_input_declarations_do_not_change_the_draft_or_history() {
    let mut d = draft();
    d.dispatch(insert(trim())).unwrap();
    let before = wire(&d);
    let state = d.editor().history_state();
    let mut reject = |command, error| {
        assert_eq!(d.dispatch(command), Err(error));
        assert_eq!(wire(&d), before);
        assert_eq!(d.editor().history_state(), state);
        assert_eq!(d.editor().undo_depth(), 1);
    };
    let input = || workflow_input(Scalar::Text);
    reject(
        Command::AddVariable {
            workflow: id("flow"),
            revision: 8,
            variable: input(),
        },
        EditError::InvalidScope,
    );
    reject(
        Command::DeclareWorkflowInput {
            workflow: id("other"),
            revision: 8,
            variable: input(),
        },
        EditError::WrongWorkflow,
    );
    reject(
        declare(input(), 7),
        EditError::StaleRevision {
            expected: 7,
            actual: 8,
        },
    );
    for scope in [Scope::Local, Scope::Output] {
        reject(
            declare(Variable { scope, ..input() }, 8),
            EditError::InvalidScope,
        );
    }
    // Only declared workflow input types are supported.
    for ty in [
        Scalar::FolderPath,
        Scalar::ExcelSession,
        Scalar::Json,
        Scalar::List,
    ] {
        reject(declare(workflow_input(ty), 8), EditError::InvalidBinding);
    }
    for collision in ["flow", "step", "parent", "out", "src", "dest"] {
        reject(
            declare(
                Variable {
                    id: id(collision),
                    ..input()
                },
                8,
            ),
            EditError::InvalidId,
        );
    }
    for name in ["", " padded", "line\nbreak", "DEST", "src", "Out"] {
        reject(
            declare(
                Variable {
                    name: name.into(),
                    ..input()
                },
                8,
            ),
            EditError::InvalidVariableName,
        );
    }
}

#[test]
fn add_local_bind_save_reopen_and_undo_each_edit() {
    for (action, output, ty, kind) in [
        ("file.checksum", "sha256", Scalar::Text, "Text"),
        ("file.exists", "exists", Scalar::Boolean, "Boolean"),
        ("csv.read", "table", Scalar::DataTable, "DataTable"),
    ] {
        let mut original = csv_document();
        if action != "csv.read" {
            original["body"][0]["action"] = json!(action);
            original["body"][0]["inputs"]
                .as_object_mut()
                .unwrap()
                .retain(|key, _| key == "path");
            original["body"][0]["outputs"] = json!({(output):"rows"});
            original["variables"][0]["type"] = json!(kind);
        }
        let mut draft = editable(&serde_json::to_vec(&original).unwrap());
        let add = |revision| Command::AddVariable {
            workflow: id("demo"),
            revision,
            variable: Variable {
                id: id("new_result"),
                name: "Kết quả".into(),
                ty,
                scope: Scope::Local,
            },
        };
        draft.dispatch(add(7)).unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        let added = draft.editor().history_state();
        draft
            .dispatch(Command::SetBinding {
                workflow: id("demo"),
                revision: 8,
                node_id: id("read_1"),
                binding: Binding::Field {
                    action: action.into(),
                    version: 1,
                    change: Change::Output {
                        key: output.into(),
                        value: Some(id("new_result")),
                    },
                },
            })
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("local.lwflow");
        draft.save_as(&path).unwrap();
        let OpenedWorkflow::Editable(reopened) = lensweft_editor::workflow::open(&path).unwrap()
        else {
            panic!("expected editable workflow")
        };
        let mut expected = original.clone();
        expected["revision"] = json!(9);
        expected["variables"].as_array_mut().unwrap().push(json!({
            "id":"new_result","name":"Kết quả","type":kind,"scope":"local"
        }));
        expected["body"][0]["outputs"][output] = json!("new_result");
        assert_eq!(wire(&reopened), expected);
        assert_eq!(reopened.editor().document(), draft.editor().document());

        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().history_state(), added);
        assert_eq!(wire(&draft)["body"], original["body"]);
        draft.dispatch(Command::Undo).unwrap();
        original["revision"] = json!(11);
        assert_eq!(wire(&draft), original);
        assert!(!draft.editor().can_undo());
        draft.dispatch(add(11)).unwrap();
    }
}

#[test]
fn invalid_variable_edits_preserve_document_and_history() {
    let mut draft = draft();
    let variable = Variable {
        id: id("fresh"),
        name: "Fresh".into(),
        ty: Scalar::Text,
        scope: Scope::Local,
    };
    let add = |workflow, revision, variable| Command::AddVariable {
        workflow,
        revision,
        variable,
    };
    draft
        .dispatch(add(id("flow"), 7, variable.clone()))
        .unwrap();
    let before = draft.editor().document().clone();
    let state = draft.editor().history_state();
    let mut reject = |command, error| {
        assert_eq!(draft.dispatch(command), Err(error));
        assert_eq!(draft.editor().document(), &before);
        assert_eq!(draft.editor().history_state(), state);
        assert_eq!(draft.editor().undo_depth(), 1);
    };
    reject(
        add(id("other"), 8, variable.clone()),
        EditError::WrongWorkflow,
    );
    reject(
        add(id("flow"), 7, variable.clone()),
        EditError::StaleRevision {
            expected: 7,
            actual: 8,
        },
    );
    let local = Variable {
        id: id("next"),
        name: "Next".into(),
        ..variable
    };
    let current = |v| add(id("flow"), 8, v);
    for name in [
        "",
        "  ",
        " padded",
        "bad\nname",
        "Fresh",
        "FRESH",
        "src",
        "out",
    ] {
        reject(
            current(Variable {
                name: name.into(),
                ..local.clone()
            }),
            EditError::InvalidVariableName,
        );
    }
    for key in ["fresh", "src", "flow", "parent"] {
        reject(
            current(Variable {
                id: id(key),
                ..local.clone()
            }),
            EditError::InvalidId,
        );
    }
    for scope in [Scope::Input, Scope::Output] {
        reject(
            current(Variable {
                scope,
                ..local.clone()
            }),
            EditError::InvalidScope,
        );
    }
    reject(
        current(Variable {
            ty: Scalar::FilePath,
            ..local
        }),
        EditError::InvalidBinding,
    );
}

#[test]
fn legacy_variable_names_round_trip_without_revalidation() {
    let mut original = csv_document();
    original["variables"][0]["name"] = json!(" ");
    original["variables"].as_array_mut().unwrap().push(json!({
        "id":"legacy","name":" ","type":"FilePath","scope":"local"
    }));
    let mut draft = editable(&serde_json::to_vec(&original).unwrap());
    assert_eq!(wire(&draft), original);
    draft
        .dispatch(Command::AddVariable {
            workflow: id("demo"),
            revision: 7,
            variable: Variable {
                id: id("new_rows"),
                name: "New rows".into(),
                ty: Scalar::DataTable,
                scope: Scope::Local,
            },
        })
        .unwrap();
    draft.dispatch(Command::Undo).unwrap();
    original["revision"] = json!(9);
    assert_eq!(wire(&draft), original);
}

#[test]
fn replacing_bindings_checks_identity_scope_literals_and_revision_before_one_edit() {
    let mut d = draft();
    let replace = |text: &str, from: &str, dest: &str| {
        Action::catalog(
            "text.replace",
            1,
            Bindings {
                inputs: [("text", text), ("from", from), ("to", "")]
                    .map(|(key, value)| (key.into(), Input::Text(value.into())))
                    .into(),
                outputs: [("text".into(), id(dest))].into(),
            },
        )
        .unwrap()
    };
    for invalid in [replace(" \n", "x", "dest"), replace("a", "", "dest")] {
        assert_eq!(d.dispatch(insert(invalid)), Err(EditError::InvalidBinding));
        assert!(!d.editor().can_undo());
    }
    d.dispatch(insert(replace(" a b ", " ", "dest"))).unwrap();
    let original = wire(&d);
    let command = |action| {
        let Action::Catalog(node) = action else {
            panic!()
        };
        Command::SetBinding {
            workflow: id("flow"),
            revision: 8,
            node_id: id("step"),
            binding: Binding::Catalog(node),
        }
    };
    let state = d.editor().history_state();
    for (candidate, error) in [
        (trim(), EditError::InvalidBinding),
        (replace("a", "z", "src"), EditError::InvalidScope),
        (replace("a", "", "dest"), EditError::InvalidBinding),
    ] {
        assert_eq!(d.dispatch(command(candidate)), Err(error));
    }
    d.dispatch(command(replace(" a b ", " ", "dest"))).unwrap();
    assert_eq!(state, d.editor().history_state());
    assert_eq!(original, wire(&d));
    let update = command(replace("new", "e", "out"));
    d.dispatch(update.clone()).unwrap();
    assert_eq!(d.editor().undo_depth(), 2);
    let updated = wire(&d);
    let step = &updated["body"][0]["then"][0];
    assert_eq!(step["outputs"]["text"], "out");
    assert_eq!(step["inputs"]["to"]["value"]["value"], "");
    assert_eq!(wire(&editable(&d.to_bytes().unwrap())), updated);
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(wire(&d)["body"], original["body"]);
    assert!(matches!(
        d.dispatch(update),
        Err(EditError::StaleRevision { .. })
    ));
    assert_eq!(state, d.editor().history_state());
}

fn insert_with_local(operation: Action, variable: Variable) -> Command {
    let Command::InsertAction {
        slot,
        node_id,
        action,
    } = insert(operation)
    else {
        unreachable!()
    };
    Command::InsertActionWithLocals {
        slot,
        node_id,
        action,
        variables: vec![variable],
    }
}

fn new_local() -> Variable {
    Variable {
        id: id("new_result"),
        name: "Trim result".into(),
        ty: Scalar::Text,
        scope: Scope::Local,
    }
}

fn trim_to(output: &str, input: Input) -> Action {
    Action::catalog(
        "text.trim",
        1,
        Bindings {
            inputs: [("text".into(), input)].into(),
            outputs: [("text".into(), id(output))].into(),
        },
    )
    .unwrap()
}

#[test]
fn insert_with_new_local_round_trips_and_undoes_both_in_one_edit() {
    let mut d = draft();
    let original = wire(&d);
    let command = insert_with_local(
        trim_to("new_result", Input::Variable(id("src"))),
        new_local(),
    );
    d.dispatch(command.clone()).unwrap();
    assert_eq!(d.editor().undo_depth(), 1);
    assert_eq!(d.editor().document().revision(), 8);
    let inserted = wire(&d);
    assert_eq!(
        inserted["body"][0]["then"][0]["outputs"]["text"],
        "new_result"
    );
    assert_eq!(
        inserted["variables"].as_array().unwrap().last().unwrap(),
        &json!({"id":"new_result", "name":"Trim result","scope":"local","type":"Text"}),
    );
    let reopened = editable(&d.to_bytes().unwrap());
    assert_eq!(wire(&reopened), inserted);

    d.dispatch(Command::Undo).unwrap();
    assert_eq!(d.editor().undo_depth(), 0);
    let mut expected = original;
    expected["revision"] = json!(9);
    assert_eq!(wire(&d), expected);
    assert!(matches!(
        d.dispatch(command),
        Err(EditError::StaleRevision { .. })
    ));
    assert_eq!(wire(&d), expected);
}

#[test]
fn invalid_local_insertions_leave_no_dangling_declaration_or_action() {
    let mut d = draft();
    let before = wire(&d);
    let good = || trim_to("new_result", Input::Text(" raw ".into()));
    for (action, variable, expected) in [
        (trim(), new_local(), EditError::InvalidBinding),
        (
            good(),
            Variable {
                ty: Scalar::Boolean,
                ..new_local()
            },
            EditError::InvalidBinding,
        ),
        (
            good(),
            Variable {
                scope: Scope::Output,
                ..new_local()
            },
            EditError::InvalidScope,
        ),
        (
            good(),
            Variable {
                id: id("parent"),
                ..new_local()
            },
            EditError::InvalidId,
        ),
        (
            good(),
            Variable {
                name: "DEST".into(),
                ..new_local()
            },
            EditError::InvalidVariableName,
        ),
        (
            good(),
            Variable {
                name: String::new(),
                ..new_local()
            },
            EditError::InvalidVariableName,
        ),
        (
            trim_to("new_result", Input::Variable(id("new_result"))),
            new_local(),
            EditError::InvalidScope,
        ),
        (
            trim_to("new_result", Input::Text(" ".into())),
            new_local(),
            EditError::InvalidBinding,
        ),
        (
            trim_to("step", Input::Text(" raw ".into())),
            Variable {
                id: id("step"),
                ..new_local()
            },
            EditError::InvalidBinding,
        ),
    ] {
        assert_eq!(
            d.dispatch(insert_with_local(action, variable)),
            Err(expected)
        );
        assert_eq!(wire(&d), before);
        assert_eq!(d.editor().undo_depth(), 0);
    }
    let mut invalid_gap = insert_with_local(good(), new_local());
    let Command::InsertActionWithLocals { slot, .. } = &mut invalid_gap else {
        unreachable!()
    };
    slot.left = Some(id("missing"));
    assert_eq!(d.dispatch(invalid_gap), Err(EditError::InvalidAnchors));
    assert_eq!(wire(&d), before);
    assert_eq!(d.editor().undo_depth(), 0);
}

fn parse_format_draft() -> WorkflowDraft {
    let mut document = wire(&draft());
    // The duplicate labels are legal on import; selection must use the exact ID.
    document["variables"].as_array_mut().unwrap().extend([
        json!({"id":"date_source","name":"Date","type":"Date","scope":"input"}),
        json!({"id":"date_result","name":"Date","type":"Date","scope":"local"}),
        json!({"id":"date_output","name":"Date","type":"Date","scope":"output"}),
        json!({"id":"record_a","name":"Dữ liệu","type":"Record","scope":"input"}),
        json!({"id":"record_b","name":"Dữ liệu","type":"Record","scope":"input"}),
        json!({"id":"record_local","name":"Local record","type":"Record","scope":"local"}),
        json!({"id":"record_output","name":"Output record","type":"Record","scope":"output"}),
    ]);
    editable(&serde_json::to_vec(&document).unwrap())
}

fn typed_v1_field(action: &str, version: u32, revision: u64, change: Change) -> Command {
    Command::SetBinding {
        workflow: id("flow"),
        revision,
        node_id: id("step"),
        binding: Binding::Field {
            action: action.into(),
            version,
            change,
        },
    }
}

fn assert_typed_v1_atomic_refusals(
    draft: &mut WorkflowDraft,
    cases: impl IntoIterator<Item = (Command, EditError)>,
) {
    let bytes = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let depth = draft.editor().undo_depth();
    for (command, error) in cases {
        assert_eq!(draft.dispatch(command), Err(error));
        assert_eq!(draft.to_bytes().unwrap(), bytes);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), depth);
    }
}

fn assert_typed_v1_save_reopen(draft: &mut WorkflowDraft) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("typed-v1.lwflow");
    let bytes = draft.to_bytes().unwrap();
    draft.save_as(&path).unwrap();
    let saved = std::fs::read(&path).unwrap();
    assert_eq!(saved, bytes);
    let OpenedWorkflow::Editable(reopened) = lensweft_editor::workflow::open(&path).unwrap() else {
        panic!("expected the typed action to reopen without repair");
    };
    assert_eq!(reopened.editor().document(), draft.editor().document());
    assert_eq!(reopened.editor().undo_depth(), 0);
    assert_eq!(reopened.to_bytes().unwrap(), saved);
}

#[test]
fn typed_v1_date_parse_preserves_authoring_only_text_and_writable_date() {
    let mut draft = parse_format_draft();
    let text = "  9999/00/99  "; // Structurally valid Text, deliberately not a parsed date.
    let format = "  opaque-%d-%m-%Y  ";
    let bindings = Bindings {
        inputs: [
            ("text".into(), Input::Text(text.into())),
            ("format".into(), Input::Text(format.into())),
        ]
        .into(),
        outputs: [("date".into(), id("date_result"))].into(),
    };
    assert_eq!(
        Action::catalog("date.parse", 2, bindings.clone()),
        Err(EditError::InvalidBinding)
    );
    draft
        .dispatch(insert(Action::catalog("date.parse", 1, bindings).unwrap()))
        .unwrap();
    assert_eq!(
        availability("date.parse", Some(1)),
        Availability::Unsupported
    );
    let inserted = wire(&draft);
    let step = &inserted["body"][0]["then"][0];
    assert_eq!(
        step["inputs"]["text"],
        json!({"kind":"literal","value":{"type":"Text","value":text}})
    );
    assert_eq!(
        step["inputs"]["format"],
        json!({"kind":"literal","value":{"type":"Text","value":format}})
    );
    assert!(step["inputs"].get("timezone").is_none());
    assert_eq!(step["outputs"], json!({"date":"date_result"}));
    let original_history = draft.editor().history_state();
    let change = |version, change| typed_v1_field("date.parse", version, 8, change);
    let dest = |key: &str, name: &str| Change::Output {
        key: key.into(),
        value: Some(id(name)),
    };
    let timezone = |value| Change::Input {
        key: "timezone".into(),
        value: Some(value),
    };
    assert_typed_v1_atomic_refusals(
        &mut draft,
        [
            (
                change(1, dest("date", "date_source")),
                EditError::InvalidScope,
            ),
            (change(1, dest("date", "dest")), EditError::InvalidBinding),
            (
                change(1, dest("timezone", "date_output")),
                EditError::InvalidBinding,
            ),
            (
                change(1, timezone(Input::Boolean(false))),
                EditError::InvalidBinding,
            ),
            (
                change(2, dest("date", "date_output")),
                EditError::InvalidBinding,
            ),
        ],
    );
    draft
        .dispatch(change(1, dest("date", "date_output")))
        .unwrap();
    let explicit_empty = timezone(Input::Text(String::new()));
    draft
        .dispatch(typed_v1_field("date.parse", 1, 9, explicit_empty.clone()))
        .unwrap();
    let updated_history = draft.editor().history_state();
    draft
        .dispatch(typed_v1_field("date.parse", 1, 10, explicit_empty))
        .unwrap();
    assert_eq!(draft.editor().history_state(), updated_history);
    assert_eq!(draft.editor().undo_depth(), 3);
    let mut expected = inserted.clone();
    expected["revision"] = json!(10);
    expected["body"][0]["then"][0]["inputs"]["timezone"] =
        json!({"kind":"literal","value":{"type":"Text","value":""}});
    expected["body"][0]["then"][0]["outputs"]["date"] = json!("date_output");
    assert_eq!(wire(&draft), expected);
    assert_typed_v1_save_reopen(&mut draft);
    draft.dispatch(Command::Undo).unwrap();
    assert!(wire(&draft)["body"][0]["then"][0]["inputs"]
        .get("timezone")
        .is_none());
    draft.dispatch(Command::Undo).unwrap();
    let mut restored = inserted;
    restored["revision"] = json!(12);
    assert_eq!(wire(&draft), restored);
    assert_eq!(draft.editor().history_state(), original_history);
    assert_eq!(draft.editor().undo_depth(), 1);
}

#[test]
fn typed_v1_text_format_requires_an_exact_workflow_input_record() {
    let mut draft = parse_format_draft();
    let template = "  Xin cha\u{300}o {unresolved 0007} \n";
    let bindings = Bindings {
        inputs: [
            ("template".into(), Input::Text(template.into())),
            ("values".into(), Input::Variable(id("record_a"))),
        ]
        .into(),
        outputs: [("text".into(), id("dest"))].into(),
    };
    assert_eq!(
        Action::catalog("text.format", 2, bindings.clone()),
        Err(EditError::InvalidBinding)
    );
    draft
        .dispatch(insert(Action::catalog("text.format", 1, bindings).unwrap()))
        .unwrap();
    assert_eq!(
        availability("text.format", Some(1)),
        Availability::Unsupported
    );
    let inserted = wire(&draft);
    let step = &inserted["body"][0]["then"][0];
    assert_eq!(
        step["inputs"]["template"],
        json!({"kind":"literal","value":{"type":"Text","value":template}})
    );
    assert_eq!(
        step["inputs"]["values"],
        json!({"kind":"variable","id":"record_a"})
    );
    assert_eq!(step["outputs"], json!({"text":"dest"}));
    let original_history = draft.editor().history_state();
    let change = |action, version, change| typed_v1_field(action, version, 8, change);
    let values = |value| Change::Input {
        key: "values".into(),
        value,
    };
    let var = |name| values(Some(Input::Variable(id(name))));
    assert_typed_v1_atomic_refusals(
        &mut draft,
        [
            (
                change("text.format", 1, values(None)),
                EditError::InvalidBinding,
            ),
            (
                change(
                    "text.format",
                    1,
                    values(Some(Input::Text("{\"x\":\"0007\"}".into()))),
                ),
                EditError::InvalidBinding,
            ),
            (
                change("text.format", 1, var("src")),
                EditError::InvalidBinding,
            ),
            (
                change("text.format", 1, var("record_local")),
                EditError::InvalidScope,
            ),
            (
                change("text.format", 1, var("record_output")),
                EditError::InvalidScope,
            ),
            (
                change("text.format", 1, var("record_missing")),
                EditError::InvalidScope,
            ),
            (
                change(
                    "text.format",
                    1,
                    Change::Output {
                        key: "values".into(),
                        value: Some(id("dest")),
                    },
                ),
                EditError::InvalidBinding,
            ),
            (
                change("text.format", 1, output(Some("record_local"))),
                EditError::InvalidBinding,
            ),
            (
                change("text.trim", 1, var("record_b")),
                EditError::InvalidBinding,
            ),
            (
                change("text.format", 2, var("record_b")),
                EditError::InvalidBinding,
            ),
        ],
    );
    draft
        .dispatch(change("text.format", 1, var("record_b")))
        .unwrap();
    let mut changed = inserted.clone();
    changed["revision"] = json!(9);
    changed["body"][0]["then"][0]["inputs"]["values"]["id"] = json!("record_b");
    assert_eq!(wire(&draft), changed);
    assert_eq!(draft.editor().undo_depth(), 2);
    assert_typed_v1_save_reopen(&mut draft);
    draft.dispatch(Command::Undo).unwrap();
    let mut restored = inserted;
    restored["revision"] = json!(10);
    assert_eq!(wire(&draft), restored);
    assert_eq!(draft.editor().history_state(), original_history);
    assert_eq!(draft.editor().undo_depth(), 1);
}

fn map_regex_draft() -> WorkflowDraft {
    let mut document = wire(&parse_format_draft());
    document["variables"].as_array_mut().unwrap().extend([
        json!({"id":"table_a","name":"Bảng","type":"DataTable","scope":"input"}),
        json!({"id":"table_b","name":"Bảng","type":"DataTable","scope":"input"}),
        json!({"id":"table_local","name":"Local table","type":"DataTable","scope":"local"}),
        json!({"id":"table_out","name":"Output table","type":"DataTable","scope":"output"}),
        json!({"id":"match_list","name":"Matches","type":"List","scope":"local"}),
        json!({"id":"match_results","name":"Match results","type":"List","scope":"output"}),
    ]);
    editable(&serde_json::to_vec(&document).unwrap())
}

fn input_ref(key: &str, name: &str) -> Change {
    Change::Input {
        key: key.into(),
        value: Some(Input::Variable(id(name))),
    }
}

fn output_ref(key: &str, name: &str) -> Change {
    Change::Output {
        key: key.into(),
        value: Some(id(name)),
    }
}

#[test]
fn map_regex_v1_map_columns_keeps_same_key_directions_and_declared_ids() {
    let mut d = map_regex_draft();
    let bindings = Bindings {
        inputs: [
            ("table".into(), Input::Variable(id("table_a"))),
            ("mapping".into(), Input::Variable(id("record_a"))),
        ]
        .into(),
        outputs: [("table".into(), id("table_local"))].into(),
    };
    let action = "data.map_columns";
    assert_eq!(
        Action::catalog(action, 2, bindings.clone()),
        Err(EditError::InvalidBinding)
    );
    d.dispatch(insert(Action::catalog(action, 1, bindings).unwrap()))
        .unwrap();
    assert_eq!(availability(action, Some(1)), Availability::Unsupported);
    let inserted = wire(&d);
    let step = &inserted["body"][0]["then"][0];
    assert_eq!(
        step["inputs"],
        json!({
            "table":{"kind":"variable","id":"table_a"},
            "mapping":{"kind":"variable","id":"record_a"}
        })
    );
    assert_eq!(step["outputs"], json!({"table":"table_local"}));
    let original_history = d.editor().history_state();

    use EditError::{InvalidBinding, InvalidScope};
    let change = |c| typed_v1_field(action, 1, 8, c);
    assert_typed_v1_atomic_refusals(
        &mut d,
        [
            (change(input_ref("table", "table_local")), InvalidScope),
            (change(output_ref("table", "table_a")), InvalidScope),
            (change(input_ref("table", "table_missing")), InvalidScope),
            (change(input_ref("table", "record_b")), InvalidBinding),
            (change(input_ref("mapping", "record_local")), InvalidScope),
            (change(input_ref("mapping", "record_output")), InvalidScope),
            (change(input_ref("mapping", "table_b")), InvalidBinding),
            (change(output_ref("table", "dest")), InvalidBinding),
            (change(output_ref("mapping", "table_out")), InvalidBinding),
            (
                change(Change::Input {
                    key: "mapping".into(),
                    value: Some(Input::Text("{\"column\":\"0007\"}".into())),
                }),
                InvalidBinding,
            ),
            (
                typed_v1_field(action, 2, 8, input_ref("table", "table_b")),
                InvalidBinding,
            ),
            (
                typed_v1_field("data.lookup", 1, 8, input_ref("table", "table_b")),
                InvalidBinding,
            ),
        ],
    );
    let source = change(input_ref("table", "table_b"));
    d.dispatch(source.clone()).unwrap();
    let mut source_only = inserted.clone();
    source_only["revision"] = json!(9);
    source_only["body"][0]["then"][0]["inputs"]["table"]["id"] = json!("table_b");
    assert_eq!(wire(&d), source_only);
    let source_history = d.editor().history_state();
    assert!(matches!(
        d.dispatch(source),
        Err(EditError::StaleRevision { .. })
    ));
    assert_eq!(wire(&d), source_only);
    assert_eq!(d.editor().history_state(), source_history);

    d.dispatch(typed_v1_field(
        action,
        1,
        9,
        output_ref("table", "table_out"),
    ))
    .unwrap();
    let mut updated = source_only.clone();
    updated["revision"] = json!(10);
    updated["body"][0]["then"][0]["outputs"]["table"] = json!("table_out");
    assert_eq!(wire(&d), updated);
    assert_eq!(d.editor().undo_depth(), 3);
    assert_typed_v1_save_reopen(&mut d);

    d.dispatch(Command::Undo).unwrap();
    source_only["revision"] = json!(11);
    assert_eq!(wire(&d), source_only);
    assert_eq!(d.editor().history_state(), source_history);
    d.dispatch(Command::Undo).unwrap();
    let mut restored = inserted;
    restored["revision"] = json!(12);
    assert_eq!(wire(&d), restored);
    assert_eq!(d.editor().history_state(), original_history);
    assert_eq!(d.editor().undo_depth(), 1);
}

#[test]
fn map_regex_v1_text_regex_round_trips_opaque_pattern_and_writable_list() {
    let mut d = map_regex_draft();
    let action = "text.regex";
    let original = "  tiếng việt 0007\n";
    let pattern = " [ 0007 "; // Deliberately unclosed: authoring never compiles it.
    let bindings = Bindings {
        inputs: [
            ("text".into(), Input::Text(original.into())),
            ("pattern".into(), Input::Text(pattern.into())),
        ]
        .into(),
        outputs: [("matches".into(), id("match_list"))].into(),
    };
    assert_eq!(
        Action::catalog(action, 2, bindings.clone()),
        Err(EditError::InvalidBinding)
    );
    d.dispatch(insert(Action::catalog(action, 1, bindings).unwrap()))
        .unwrap();
    assert_eq!(availability(action, Some(1)), Availability::Unsupported);
    let inserted = wire(&d);
    let step = &inserted["body"][0]["then"][0];
    let literal = |value: &str| json!({"kind":"literal","value":{"type":"Text","value":value}});
    assert_eq!(
        step["inputs"],
        json!({"text":literal(original),"pattern":literal(pattern)})
    );
    assert_eq!(step["outputs"], json!({"matches":"match_list"}));
    let original_history = d.editor().history_state();

    use EditError::{InvalidBinding, InvalidScope};
    let change = |c| typed_v1_field(action, 1, 8, c);
    assert_typed_v1_atomic_refusals(
        &mut d,
        [
            (change(output_ref("matches", "src")), InvalidScope),
            (change(output_ref("matches", "dest")), InvalidBinding),
            (change(output_ref("matches", "match_missing")), InvalidScope),
            (
                change(output_ref("pattern", "match_results")),
                InvalidBinding,
            ),
            (change(input_ref("pattern", "record_a")), InvalidBinding),
            (change(input_ref("pattern", "dest")), InvalidScope),
            (change(input_ref("matches", "src")), InvalidBinding),
            (
                change(Change::Input {
                    key: "pattern".into(),
                    value: None,
                }),
                InvalidBinding,
            ),
            (
                typed_v1_field(action, 2, 8, output_ref("matches", "match_results")),
                InvalidBinding,
            ),
        ],
    );
    let new_pattern = " (] 0007 e\u{301} ";
    d.dispatch(change(Change::Input {
        key: "pattern".into(),
        value: Some(Input::Text(new_pattern.into())),
    }))
    .unwrap();
    let mut checked = inserted.clone();
    checked["revision"] = json!(9);
    checked["body"][0]["then"][0]["inputs"]["pattern"] = literal(new_pattern);
    assert_eq!(wire(&d), checked);
    let after_pattern = d.editor().history_state();
    d.dispatch(typed_v1_field(
        action,
        1,
        9,
        output_ref("matches", "match_results"),
    ))
    .unwrap();
    let mut updated = checked.clone();
    updated["revision"] = json!(10);
    updated["body"][0]["then"][0]["outputs"]["matches"] = json!("match_results");
    assert_eq!(wire(&d), updated);
    assert_eq!(d.editor().undo_depth(), 3);
    assert_typed_v1_save_reopen(&mut d);
    d.dispatch(Command::Undo).unwrap();
    checked["revision"] = json!(11);
    assert_eq!(wire(&d), checked);
    assert_eq!(d.editor().history_state(), after_pattern);
    d.dispatch(Command::Undo).unwrap();
    let mut restored = inserted;
    restored["revision"] = json!(12);
    assert_eq!(wire(&d), restored);
    assert_eq!(d.editor().history_state(), original_history);
    assert_eq!(d.editor().undo_depth(), 1);
}

#[test]
fn file_info_v1_round_trips_inert_path_and_declared_record() {
    let mut document = wire(&parse_format_draft());
    document["variables"].as_array_mut().unwrap().extend([
        json!({"id":"path_source","name":"Path","type":"FilePath","scope":"input"}),
        json!({"id":"path_local","name":"Path","type":"FilePath","scope":"local"}),
    ]);
    let mut draft = editable(&serde_json::to_vec(&document).unwrap());
    let action = "file.info";
    let opaque = "  E:/never-probed/e\u{301}/0007.txt  ";
    let bindings = Bindings {
        inputs: [("path".into(), Input::FilePath(opaque.into()))].into(),
        outputs: [("info".into(), id("record_local"))].into(),
    };
    assert_eq!(
        Action::catalog(action, 2, bindings.clone()),
        Err(EditError::InvalidBinding)
    );
    draft
        .dispatch(insert(
            Action::catalog(action, 1, bindings)
                .expect("file.info v1 exact typed authoring contract"),
        ))
        .unwrap();
    assert_eq!(availability(action, Some(1)), Availability::Unsupported);
    let inserted = wire(&draft);
    let step = &inserted["body"][0]["then"][0];
    assert_eq!(step["action"], action);
    assert_eq!(step["version"], 1);
    assert_eq!(
        step["inputs"],
        json!({"path":{"kind":"literal","value":{"type":"FilePath","value":opaque}}})
    );
    assert_eq!(step["outputs"], json!({"info":"record_local"}));
    let inserted_history = draft.editor().history_state();

    use EditError::{InvalidBinding, InvalidScope};
    let change = |c| typed_v1_field(action, 1, 8, c);
    assert_typed_v1_atomic_refusals(
        &mut draft,
        [
            (change(input_ref("path", "path_local")), InvalidScope),
            (change(input_ref("path", "record_a")), InvalidBinding),
            (change(input_ref("path", "missing_path")), InvalidScope),
            (change(output_ref("info", "record_a")), InvalidScope),
            (change(output_ref("info", "date_output")), InvalidBinding),
            (change(output_ref("info", "missing_record")), InvalidScope),
            (change(output_ref("path", "record_output")), InvalidBinding),
            (change(input_ref("info", "path_source")), InvalidBinding),
            (
                change(Change::Input {
                    key: "path".into(),
                    value: Some(Input::Text(opaque.into())),
                }),
                InvalidBinding,
            ),
            (
                change(Change::Input {
                    key: "path".into(),
                    value: None,
                }),
                InvalidBinding,
            ),
            (
                change(Change::Output {
                    key: "info".into(),
                    value: None,
                }),
                InvalidBinding,
            ),
            (
                typed_v1_field(action, 2, 8, output_ref("info", "record_output")),
                InvalidBinding,
            ),
            (
                typed_v1_field("file.exists", 1, 8, input_ref("path", "path_source")),
                InvalidBinding,
            ),
        ],
    );

    let rebind = change(input_ref("path", "path_source"));
    draft.dispatch(rebind.clone()).unwrap();
    let mut rebound = inserted.clone();
    rebound["revision"] = json!(9);
    rebound["body"][0]["then"][0]["inputs"]["path"] = json!({"kind":"variable","id":"path_source"});
    assert_eq!(wire(&draft), rebound);
    let rebound_history = draft.editor().history_state();
    assert!(matches!(
        draft.dispatch(rebind),
        Err(EditError::StaleRevision { .. })
    ));
    assert_eq!(wire(&draft), rebound);
    assert_eq!(draft.editor().history_state(), rebound_history);
    assert_eq!(draft.editor().undo_depth(), 2);

    draft
        .dispatch(typed_v1_field(
            action,
            1,
            9,
            output_ref("info", "record_output"),
        ))
        .unwrap();
    let mut updated = rebound.clone();
    updated["revision"] = json!(10);
    updated["body"][0]["then"][0]["outputs"]["info"] = json!("record_output");
    assert_eq!(wire(&draft), updated);
    assert_eq!(draft.editor().undo_depth(), 3);
    assert_typed_v1_save_reopen(&mut draft);

    draft.dispatch(Command::Undo).unwrap();
    rebound["revision"] = json!(11);
    assert_eq!(wire(&draft), rebound);
    assert_eq!(draft.editor().history_state(), rebound_history);
    assert_eq!(draft.editor().undo_depth(), 2);
    draft.dispatch(Command::Undo).unwrap();
    let mut original_binding = inserted;
    original_binding["revision"] = json!(12);
    assert_eq!(wire(&draft), original_binding);
    assert_eq!(draft.editor().history_state(), inserted_history);
    assert_eq!(draft.editor().undo_depth(), 1);
}

fn persisted_replace(text: Input, replacement: Input) -> Action {
    Action::catalog(
        "text.replace",
        1,
        Bindings {
            inputs: [
                ("text".into(), text),
                ("from".into(), Input::Text("00".into())),
                ("to".into(), replacement),
            ]
            .into(),
            outputs: [("text".into(), id("dest"))].into(),
        },
    )
    .unwrap()
}

fn replace_escaped_text() -> Input {
    use lensweft_editor::workflow::MAX_WORKFLOW_BYTES;
    Input::Text("\"".repeat(MAX_WORKFLOW_BYTES / 2))
}

fn assert_replace_wire_refused(d: &mut WorkflowDraft, command: Command) {
    use lensweft_editor::workflow::{DraftEditError, WorkflowError};
    let bytes = d.to_bytes().unwrap();
    let state = d.editor().history_state();
    let depth = d.editor().undo_depth();
    let revision = d.editor().document().revision();
    let result = d.dispatch_with_diagnostic(command);
    if result.is_ok() {
        assert!(matches!(d.to_bytes(), Err(WorkflowError::TooLarge)));
        eprintln!("Replace accepted edit that the persistence encoder rejected");
    }
    assert_eq!(result, Err(DraftEditError::WireTooLarge));
    assert_eq!(d.editor().document().revision(), revision);
    assert_eq!(d.editor().history_state(), state);
    assert_eq!(d.editor().undo_depth(), depth);
    assert_eq!(d.to_bytes().unwrap(), bytes);
}

#[test]
fn persisted_replace_insert_refuses_escaped_wire_without_creating_step() {
    let mut d = draft();
    assert_replace_wire_refused(
        &mut d,
        insert(persisted_replace(
            replace_escaped_text(),
            Input::Text("".into()),
        )),
    );
}

#[test]
fn persisted_replace_edit_all_refuses_wire_and_keeps_existing_undo() {
    let mut d = draft();
    let bounded = persisted_replace(Input::Text("  Đơn 0007 \t ".into()), Input::Text("".into()));
    d.dispatch(insert(bounded)).unwrap();
    let Action::Catalog(updated) =
        persisted_replace(Input::Variable(id("src")), replace_escaped_text())
    else {
        panic!("expected Replace");
    };
    assert_replace_wire_refused(
        &mut d,
        Command::SetBinding {
            workflow: id("flow"),
            revision: 8,
            node_id: id("step"),
            binding: Binding::Catalog(updated),
        },
    );
}

#[test]
fn persisted_replace_single_binding_restores_opaque_text_with_one_undo() {
    let mut d = draft();
    d.dispatch(insert(persisted_replace(
        Input::Text("  Đơn 0007 \t ".into()),
        Input::Text("".into()),
    )))
    .unwrap();
    let original = wire(&d);
    let command = |value| Command::SetBinding {
        workflow: id("flow"),
        revision: 8,
        node_id: id("step"),
        binding: Binding::Field {
            action: "text.replace".into(),
            version: 1,
            change: Change::Input {
                key: "text".into(),
                value: Some(value),
            },
        },
    };
    assert_replace_wire_refused(&mut d, command(replace_escaped_text()));
    d.dispatch(command(Input::Variable(id("src")))).unwrap();
    let mut expected = original.clone();
    expected["revision"] = json!(9);
    expected["body"][0]["then"][0]["inputs"]["text"] = json!({"kind":"variable","id":"src"});
    let saved = d.to_bytes().unwrap();
    assert_eq!(wire(&editable(&saved)), expected);
    assert_eq!(d.editor().undo_depth(), 2);
    d.dispatch(Command::Undo).unwrap();
    expected = original;
    expected["revision"] = json!(10);
    assert_eq!(wire(&d), expected);
    assert_eq!(d.editor().undo_depth(), 1);
}

fn replace_with_new_local(revision: u64, name: &str) -> Command {
    let action = Action::catalog(
        "text.replace",
        1,
        Bindings {
            inputs: [
                ("text".into(), Input::Text("  Đơn 0007  ".into())),
                ("from".into(), Input::Text("00".into())),
                ("to".into(), Input::Text(String::new())),
            ]
            .into(),
            outputs: [("text".into(), id("fresh_replace"))].into(),
        },
    )
    .unwrap();
    let mut command = insert_with_local(
        action,
        Variable {
            id: id("fresh_replace"),
            name: name.into(),
            scope: Scope::Local,
            ty: Scalar::Text,
        },
    );
    let Command::InsertActionWithLocals { slot, .. } = &mut command else {
        unreachable!();
    };
    slot.revision = revision;
    command
}

fn bounded_replace_with_local_seed(overflow: usize) -> WorkflowDraft {
    use lensweft_editor::workflow::MAX_WORKFLOW_BYTES;
    let mut sample = draft();
    sample
        .dispatch(replace_with_new_local(7, "Results"))
        .unwrap();
    let compact = serde_json::to_vec(&wire(&sample)).unwrap().len();
    let mut seed = wire(&draft());
    let padding = "p".repeat(MAX_WORKFLOW_BYTES - compact + overflow);
    let name = seed["name"].as_str().unwrap().to_owned() + &padding;
    seed["name"] = json!(name);
    editable(&serde_json::to_vec(&seed).unwrap())
}

#[test]
fn persisted_replace_atomic_local_refuses_unsaveable_node_and_variable() {
    use lensweft_editor::workflow::{DraftEditError, WorkflowError};
    let mut d = bounded_replace_with_local_seed(1);
    let encoded_before = d.to_bytes().unwrap();
    let document_before = d.editor().document().clone();
    let state_before = d.editor().history_state();
    let result = d.dispatch_with_diagnostic(replace_with_new_local(7, "Results"));
    if result.is_ok() {
        assert!(matches!(d.to_bytes(), Err(WorkflowError::TooLarge)));
        assert_eq!(
            d.editor().document().variables().last().unwrap().id,
            id("fresh_replace")
        );
        let Node::If { then_body, .. } = &d.editor().document().body()[0] else {
            panic!("fixture needs a branch parent");
        };
        assert_eq!(then_body.len(), 1);
        assert_eq!(d.editor().undo_depth(), 1);
        eprintln!("stock published both Replace and Local, then persistence refused the workflow");
    }
    assert_eq!(result, Err(DraftEditError::WireTooLarge));
    assert_eq!(d.editor().document(), &document_before);
    assert_eq!(d.editor().history_state(), state_before);
    assert_eq!(d.editor().undo_depth(), 0);
    assert_eq!(d.to_bytes().unwrap(), encoded_before);
}

#[test]
fn persisted_replace_atomic_local_exact_fit_round_trips_and_undoes_together() {
    use lensweft_editor::workflow::{DraftEditError, MAX_WORKFLOW_BYTES};
    let mut d = bounded_replace_with_local_seed(0);
    let mut before = wire(&d);
    let state = d.editor().history_state();
    assert_eq!(
        d.dispatch_with_diagnostic(replace_with_new_local(7, "dest")),
        Err(DraftEditError::Edit(EditError::InvalidVariableName))
    );
    assert!(matches!(
        d.dispatch_with_diagnostic(replace_with_new_local(6, "Results")),
        Err(DraftEditError::Edit(EditError::StaleRevision { .. }))
    ));
    assert_eq!(wire(&d), before);
    assert_eq!(d.editor().undo_depth(), 0);
    d.dispatch_with_diagnostic(replace_with_new_local(7, "Results"))
        .unwrap();
    let saved = d.to_bytes().unwrap();
    assert_eq!(saved.len(), MAX_WORKFLOW_BYTES);
    let reopened = editable(&saved);
    assert_eq!(reopened.editor().document(), d.editor().document());
    let current = wire(&reopened);
    assert_eq!(
        current["body"][0]["then"][0]["outputs"]["text"],
        "fresh_replace"
    );
    assert_eq!(
        &current["variables"].as_array().unwrap()[..4],
        before["variables"].as_array().unwrap()
    );
    assert_eq!(
        current["variables"].as_array().unwrap().last().unwrap(),
        &json!({"id":"fresh_replace","name":"Results","scope":"local","type":"Text"})
    );
    assert_eq!(d.editor().undo_depth(), 1);
    d.dispatch(Command::Undo).unwrap();
    before["revision"] = json!(9);
    assert_eq!(wire(&d), before);
    assert_eq!(d.editor().history_state(), state);
    assert_eq!(d.editor().undo_depth(), 0);
}

const TEXT_LOCAL_CASES: [(&str, &str, Scalar, &str); 3] = [
    ("text.trim", "text", Scalar::Text, "Text"),
    ("text.split", "parts", Scalar::List, "List"),
    ("text.sanitize_filename", "name", Scalar::Text, "Text"),
];

fn text_local_binding_action(action: &str, output: &str, destination: Id) -> Action {
    let mut inputs =
        std::collections::BTreeMap::from([("text".into(), Input::Text("  Đơn 0007  ".into()))]);
    if action == "text.split" {
        inputs.insert("delimiter".into(), Input::Text(" ".into()));
    }
    Action::catalog(
        action,
        1,
        Bindings {
            inputs,
            outputs: [(output.into(), destination)].into(),
        },
    )
    .unwrap()
}

fn bounded_authoring_seed(seed: WorkflowDraft, command: Command, overflow: usize) -> WorkflowDraft {
    use lensweft_editor::workflow::MAX_WORKFLOW_BYTES;
    let mut seed = wire(&seed);
    let mut sample = editable(&serde_json::to_vec(&seed).unwrap());
    sample.dispatch(command).unwrap();
    let compact = serde_json::to_vec(&wire(&sample)).unwrap().len();
    let padding = "p".repeat(MAX_WORKFLOW_BYTES - compact + overflow);
    let name = seed["name"].as_str().unwrap().to_owned() + &padding;
    seed["name"] = json!(name);
    editable(&serde_json::to_vec(&seed).unwrap())
}

fn existing_text_destination_seed() -> WorkflowDraft {
    let mut doc = wire(&draft());
    doc["variables"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"existing_parts","name":"Parts","type":"List","scope":"output"}));
    editable(&serde_json::to_vec(&doc).unwrap())
}

#[test]
fn existing_text_standard_insert_enforces_persisted_capacity_without_creating_local() {
    use lensweft_editor::workflow::{DraftEditError, WorkflowError, MAX_WORKFLOW_BYTES};
    let mut stock_published = Vec::new();
    for (action, output, _, _) in TEXT_LOCAL_CASES {
        let destination = match action {
            "text.split" => "existing_parts",
            "text.sanitize_filename" => "out",
            _ => "dest",
        };
        let request = || insert(text_local_binding_action(action, output, id(destination)));
        let mut overflow = bounded_authoring_seed(existing_text_destination_seed(), request(), 1);
        let bytes = overflow.to_bytes().unwrap();
        let old = overflow.editor().document().clone();
        let history = overflow.editor().history_state();
        let mut stale = request();
        let Command::InsertAction { slot, .. } = &mut stale else {
            unreachable!()
        };
        slot.revision = 6;
        assert!(matches!(
            overflow.dispatch_with_diagnostic(stale),
            Err(DraftEditError::Edit(EditError::StaleRevision { .. }))
        ));
        let result = overflow.dispatch_with_diagnostic(request());
        assert_eq!(
            overflow.editor().document().variables(),
            old.variables(),
            "{action}"
        );
        if result.is_ok() {
            assert!(
                matches!(overflow.to_bytes(), Err(WorkflowError::TooLarge)),
                "{action}"
            );
            let Node::If { then_body, .. } = &overflow.editor().document().body()[0] else {
                panic!("{action}");
            };
            assert_eq!(then_body.len(), 1, "{action}");
            assert_eq!(overflow.editor().undo_depth(), 1, "{action}");
            stock_published.push(action);
        } else {
            assert_eq!(result, Err(DraftEditError::WireTooLarge), "{action}");
            assert_eq!(overflow.editor().document(), &old, "{action}");
            assert_eq!(overflow.editor().history_state(), history, "{action}");
            assert_eq!(overflow.editor().undo_depth(), 0, "{action}");
            assert_eq!(overflow.to_bytes().unwrap(), bytes, "{action}");
        }
        let mut exact = bounded_authoring_seed(existing_text_destination_seed(), request(), 0);
        let mut before = wire(&exact);
        exact.dispatch_with_diagnostic(request()).unwrap();
        let saved = exact.to_bytes().unwrap();
        assert_eq!(saved.len(), MAX_WORKFLOW_BYTES, "{action}");
        let reopened = editable(&saved);
        assert_eq!(
            reopened.editor().document(),
            exact.editor().document(),
            "{action}"
        );
        let doc = wire(&reopened);
        assert_eq!(doc["variables"], before["variables"], "{action}");
        let step = &doc["body"][0]["then"][0];
        assert_eq!(step["action"], action);
        assert_eq!(step["outputs"][output], destination);
        if action == "text.split" {
            assert_eq!(step["inputs"]["delimiter"]["value"]["value"], " ");
        }
        assert_eq!(exact.editor().undo_depth(), 1, "{action}");
        exact.dispatch(Command::Undo).unwrap();
        before["revision"] = json!(9);
        assert_eq!(wire(&exact), before, "{action}");
        assert_eq!(exact.editor().undo_depth(), 0, "{action}");
    }
    assert!(
        stock_published.is_empty(),
        "inserted using existing writable ID then failed to save: {stock_published:?}"
    );
}
