use lensweft_catalog::{availability, Availability};
use lensweft_editor::{
    workflow::{decode, open, OpenedWorkflow, WorkflowDraft},
    Binding, Change, Command, EditError, Id, Input,
};
use serde_json::{json, Value};

const READS: [(&str, &str); 3] = [
    ("file.exists", "exists"),
    ("file.checksum", "sha256"),
    ("file.read_text", "text"),
];

fn document(action: &str, output: &str) -> Value {
    let ty = if action == "file.exists" {
        "Boolean"
    } else {
        "Text"
    };
    json!({
        "schema_version":1, "workflow_id":"demo", "name":"Documents", "revision":7,
        "variables":[
            {"id":"source","name":"Source","type":"FilePath","scope":"input"},
            {"id":"charset","name":"Charset","type":"Text","scope":"input"},
            {"id":"result","name":"Result","type":ty,"scope":"local"},
            {"id":"report","name":"Report","type":ty,"scope":"output"}
        ],
        "resources":[], "subflows":[], "layout":{"positions":{}},
        "body":[{"id":"read","kind":"action","action":action,"version":1,
            "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":r"C:\fixture\Đơn.txt"}}},
            "outputs":{(output):"result"}}]
    })
}

fn editable(doc: &Value) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(doc).unwrap()).unwrap() else {
        panic!("expected editable workflow")
    };
    draft
}

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn edit(action: &str, revision: u64, change: Change) -> Command {
    Command::SetBinding {
        workflow: id("demo"),
        revision,
        node_id: id("read"),
        binding: Binding::Field {
            action: action.into(),
            version: 1,
            change,
        },
    }
}

#[test]
fn literal_and_rebound_reads_save_and_reopen_as_v1() {
    for (action, output) in READS {
        assert_eq!(availability(action, Some(1)), Availability::Unsupported);
        let mut expected = document(action, output);
        if action == "file.read_text" {
            expected["body"][0]["inputs"]["encoding"] =
                json!({"kind":"literal","value":{"type":"Text","value":"utf-8"}});
        }
        let mut draft = editable(&expected);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("read.lwflow");
        draft.save_as(&path).unwrap();
        let reopen = |expected: &Value| {
            let OpenedWorkflow::Editable(draft) = open(&path).unwrap() else {
                panic!("read-only")
            };
            assert_eq!(
                &serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
                expected
            );
            draft
        };
        let mut reopened = reopen(&expected);
        let path_edit = Change::Input {
            key: "path".into(),
            value: Some(Input::Variable(id("source"))),
        };
        let output_edit = Change::Output {
            key: output.into(),
            value: Some(id("report")),
        };
        reopened.dispatch(edit(action, 7, path_edit)).unwrap();
        reopened.dispatch(edit(action, 8, output_edit)).unwrap();
        reopened.save().unwrap();
        expected["revision"] = json!(9);
        expected["body"][0]["inputs"]["path"] = json!({"kind":"variable","id":"source"});
        expected["body"][0]["outputs"][output] = json!("report");
        reopen(&expected);
    }
}

#[test]
fn invalid_edits_leave_one_undo_per_successful_binding() {
    for (action, output) in READS {
        let mut doc = document(action, output);
        let mut draft = editable(&doc);
        let input = |key: &str, value| Change::Input {
            key: key.into(),
            value: Some(value),
        };
        let dest = |name| Change::Output {
            key: output.into(),
            value: Some(id(name)),
        };
        draft.dispatch(edit(action, 7, dest("report"))).unwrap();
        let before = draft.to_bytes().unwrap();
        for (change, error) in [
            (
                input("path", Input::Text("a".into())),
                EditError::InvalidBinding,
            ),
            (
                input("path", Input::Variable(id("charset"))),
                EditError::InvalidBinding,
            ),
            (
                input("path", Input::Variable(id("result"))),
                EditError::InvalidScope,
            ),
            (dest("charset"), EditError::InvalidScope),
            (dest("missing"), EditError::InvalidScope),
            (
                input("encoding", Input::Boolean(true)),
                EditError::InvalidBinding,
            ),
        ] {
            assert_eq!(draft.dispatch(edit(action, 8, change)), Err(error));
            assert_eq!(draft.to_bytes().unwrap(), before);
        }
        if action == "file.read_text" {
            draft
                .dispatch(edit(
                    action,
                    8,
                    input("encoding", Input::Variable(id("charset"))),
                ))
                .unwrap();
            assert_eq!(draft.editor().undo_depth(), 2);
            draft.dispatch(Command::Undo).unwrap();
            doc["revision"] = json!(11);
        } else {
            doc["revision"] = json!(9);
        }
        assert_eq!(draft.editor().undo_depth(), 1);
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
            doc
        );
    }
}

#[test]
fn authored_file_path_rejects_a_new_blank_but_preserves_the_exact_imported_path() {
    use lensweft_editor::{Action, Bindings};

    let imported = " \t\u{2003} ";
    let opaque = "  inert/part\t0007\r\ne\u{301}  ";
    let literal = |value| json!({"kind":"literal","value":{"type":"FilePath","value":value}});
    let snapshot = |draft: &WorkflowDraft| {
        (
            draft.to_bytes().unwrap(),
            draft.editor().history_state(),
            draft.editor().undo_depth(),
        )
    };
    for (action, output) in READS.into_iter().chain([("file.info", "info")]) {
        let mut source = document(action, output);
        if action == "file.info" {
            for i in [2, 3] {
                source["variables"][i]["type"] = json!("Record");
            }
        }
        source["body"][0]["inputs"]["path"] = literal(imported);

        for whole in [false, true] {
            let mut draft = editable(&source);
            let original = snapshot(&draft);
            let path_edit = |revision, raw: &str, dest: &str| {
                if !whole {
                    return edit(
                        action,
                        revision,
                        Change::Input {
                            key: "path".into(),
                            value: Some(Input::FilePath(raw.into())),
                        },
                    );
                }
                let Action::Catalog(node) = Action::catalog(
                    action,
                    1,
                    Bindings {
                        inputs: [("path".into(), Input::FilePath(raw.into()))].into(),
                        outputs: [(output.into(), id(dest))].into(),
                    },
                )
                .unwrap() else {
                    panic!("expected existing canonical File action");
                };
                Command::SetBinding {
                    workflow: id("demo"),
                    revision,
                    node_id: id("read"),
                    binding: Binding::Catalog(node),
                }
            };
            for raw in ["", " ", "\r\n"] {
                assert_eq!(
                    draft.dispatch(path_edit(7, raw, "result")),
                    Err(EditError::InvalidBinding),
                    "{action}, whole={whole}: changed blank must not be authored"
                );
                assert_eq!(snapshot(&draft), original);
            }
            draft.dispatch(path_edit(7, imported, "result")).unwrap();
            assert_eq!(snapshot(&draft), original);
            let output_repair = if whole {
                path_edit(7, imported, "report")
            } else {
                edit(
                    action,
                    7,
                    Change::Output {
                        key: output.into(),
                        value: Some(id("report")),
                    },
                )
            };
            draft.dispatch(output_repair).unwrap();
            let mut expected = source.clone();
            expected["revision"] = json!(8);
            expected["body"][0]["outputs"][output] = json!("report");
            let repaired = snapshot(&draft);
            assert_eq!(repaired.2, 1);
            assert_eq!(
                serde_json::from_slice::<Value>(&repaired.0).unwrap(),
                expected
            );

            draft.dispatch(path_edit(8, opaque, "report")).unwrap();
            expected["revision"] = json!(9);
            expected["body"][0]["inputs"]["path"] = literal(opaque);
            let changed = snapshot(&draft);
            assert_eq!(changed.2, 2);
            assert_eq!(
                serde_json::from_slice::<Value>(&changed.0).unwrap(),
                expected
            );
            assert_eq!(editable(&expected).to_bytes().unwrap(), changed.0);
            draft.dispatch(Command::Undo).unwrap();
            expected["revision"] = json!(10);
            expected["body"][0]["inputs"]["path"] = literal(imported);
            assert_eq!(draft.editor().history_state(), repaired.1);
            assert_eq!(draft.editor().undo_depth(), 1);
            assert_eq!(
                serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
                expected
            );
        }
    }
}

#[test]
fn unsupported_forms_preserve_original_bytes() {
    for (action, output) in READS {
        for (pointer, value) in [
            ("/body/0/version", json!(2)),
            ("/body/0/inputs", json!({})),
            ("/body/0/inputs/path/value/type", json!("Text")),
            (
                "/body/0/inputs/path",
                json!({"kind":"resource","id":"source"}),
            ),
            ("/body/0/outputs", json!({})),
            (
                "/variables/2/type",
                json!(if action == "file.exists" {
                    "Text"
                } else {
                    "Boolean"
                }),
            ),
            ("/variables/2/scope", json!("input")),
        ] {
            let mut doc = document(action, output);
            *doc.pointer_mut(pointer).unwrap() = value;
            assert_read_only(doc);
        }
    }
    let other = document("file.delete", "exists");
    assert_read_only(other);
}

fn assert_read_only(doc: Value) {
    let bytes = serde_json::to_vec_pretty(&doc).unwrap();
    let OpenedWorkflow::ReadOnly(view) = decode(&bytes).unwrap() else {
        panic!("unexpected editable workflow")
    };
    assert_eq!(view.original_bytes(), bytes);
}

fn saved_file_reader_destination_budget(action: &str, output: &str) {
    use lensweft_editor::{workflow::MAX_WORKFLOW_BYTES, EditorSession};

    let rebind = |revision, target| {
        edit(
            action,
            revision,
            Change::Output {
                key: output.into(),
                value: Some(id(target)),
            },
        )
    };
    let mut initial = document(action, output);
    let longer_id = format!("report_{}", "z".repeat(55));
    initial["variables"][3]["id"] = json!(longer_id);
    initial["body"][0]["inputs"]["path"] = json!({"kind":"variable","id":"source"});
    if action == "file.read_text" {
        initial["body"][0]["inputs"]["encoding"] =
            json!({"kind":"literal","value":{"type":"Text","value":""}});
    }
    let mut roomy = editable(&initial);
    let roomy_history = roomy.editor().history_state();
    roomy.dispatch(rebind(7, &longer_id)).unwrap();
    assert_eq!(roomy.editor().undo_depth(), 1);
    let bytes = roomy.to_bytes().unwrap();
    let saved: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(saved["body"][0]["outputs"][output], longer_id);
    assert_eq!(saved["body"][0]["inputs"], initial["body"][0]["inputs"]);
    assert_eq!(saved["variables"], initial["variables"]);
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("an eligible persisted File destination must reopen");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    roomy.dispatch(Command::Undo).unwrap();
    assert_eq!(roomy.editor().history_state(), roomy_history);
    assert_eq!(roomy.editor().undo_depth(), 0);
    let restored: Value = serde_json::from_slice(&roomy.to_bytes().unwrap()).unwrap();
    assert_eq!(restored["body"], initial["body"]);

    initial["name"] = json!("");
    let framing = serde_json::to_vec(&initial).unwrap().len();
    initial["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - framing - 8));
    let mut draft = editable(&initial);
    let before = draft.to_bytes().unwrap();
    assert!(MAX_WORKFLOW_BYTES - before.len() < longer_id.len() - "result".len());
    let history = draft.editor().history_state();
    let mut bare = EditorSession::new(draft.editor().document().clone());
    bare.dispatch(rebind(7, &longer_id)).unwrap();
    assert_eq!(bare.undo_depth(), 1);

    draft.dispatch(rebind(7, "result")).unwrap();
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
    // Revision and valid direction still come from the original Editor path,
    // before attempting to encode a candidate. No path value was accessed.
    assert_eq!(
        draft.dispatch(rebind(6, &longer_id)),
        Err(EditError::StaleRevision {
            expected: 6,
            actual: 7,
        })
    );
    assert_eq!(
        draft.dispatch(rebind(7, "source")),
        Err(EditError::InvalidScope)
    );
    assert_eq!(
        draft.dispatch(rebind(7, &longer_id)),
        Err(EditError::InvalidBinding),
        "{action}: a longer valid destination must not make a saved draft unsavable"
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().document().revision(), 7);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn saved_file_reader_destination_exists_fits_workflow_budget() {
    saved_file_reader_destination_budget("file.exists", "exists");
}

#[test]
fn saved_file_reader_destination_checksum_fits_workflow_budget() {
    saved_file_reader_destination_budget("file.checksum", "sha256");
}

#[test]
fn saved_file_reader_destination_read_text_fits_workflow_budget() {
    saved_file_reader_destination_budget("file.read_text", "text");
}

fn file_info_existing_destination_draft() -> WorkflowDraft {
    let mut initial = document("file.info", "info");
    for index in [2, 3] {
        initial["variables"][index]["type"] = json!("Record");
    }
    initial["body"] = json!([]);
    editable(&initial)
}

fn insert_file_info_for_existing_destination(revision: u64, path: Input) -> Command {
    use lensweft_editor::{Action, Bindings, InsertionSlot};

    Command::InsertAction {
        slot: InsertionSlot {
            workflow: id("demo"),
            revision,
            scope: vec![],
            left: None,
            right: None,
        },
        node_id: id("read"),
        action: Action::catalog(
            "file.info",
            1,
            Bindings {
                inputs: [("path".into(), path)].into(),
                outputs: [("info".into(), id("result"))].into(),
            },
        )
        .unwrap(),
    }
}

#[test]
fn saved_file_info_insert_refuses_nonpersistable_literal_path() {
    use lensweft_editor::{workflow::MAX_WORKFLOW_BYTES, EditorSession};

    let mut draft = file_info_existing_destination_draft();
    // Inert literal input; escaping the quotes plus workflow framing exceeds
    // the saved-workflow budget, even though the unencoded value fits.
    let command = |revision| {
        insert_file_info_for_existing_destination(
            revision,
            Input::FilePath("\"".repeat(MAX_WORKFLOW_BYTES / 2)),
        )
    };
    let before = draft.to_bytes().unwrap();
    let revision = draft.editor().document().revision();
    let history = draft.editor().history_state();
    let variables = draft.editor().document().variables().to_vec();
    assert_eq!(
        draft.dispatch(command(6)),
        Err(EditError::StaleRevision {
            expected: 6,
            actual: 7
        })
    );
    assert_eq!(draft.to_bytes().unwrap(), before);

    let mut bare = EditorSession::new(draft.editor().document().clone());
    bare.dispatch(command(revision)).unwrap();
    assert_eq!(bare.undo_depth(), 1);
    assert_eq!(bare.document().body().len(), 1);
    assert_eq!(
        draft.dispatch(command(revision)),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().document().revision(), revision);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
    assert_eq!(draft.editor().document().variables(), variables.as_slice());
    assert!(draft.editor().document().body().is_empty());
}

#[test]
fn saved_file_info_insert_preserves_exact_modes_and_single_undo_without_execution() {
    assert_eq!(
        availability("file.info", Some(1)),
        Availability::Unsupported
    );
    let raw = "  inert \"name\"\t0007\n/e\u{301}  ";
    for (path, expected_path) in [
        (
            Input::FilePath(raw.into()),
            json!({"kind":"literal","value":{"type":"FilePath","value":raw}}),
        ),
        (
            Input::Variable(id("source")),
            json!({"kind":"variable","id":"source"}),
        ),
    ] {
        let mut draft = file_info_existing_destination_draft();
        let before: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
        let original = draft.editor().history_state();
        assert_eq!(
            draft.dispatch(insert_file_info_for_existing_destination(
                7,
                Input::Variable(id("charset")),
            )),
            Err(EditError::InvalidBinding)
        );
        assert_eq!(draft.editor().history_state(), original);
        assert_eq!(draft.editor().undo_depth(), 0);
        draft
            .dispatch(insert_file_info_for_existing_destination(7, path))
            .unwrap();
        let bytes = draft.to_bytes().unwrap();
        let expected: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            expected["body"],
            json!([{"id":"read","kind":"action","action":"file.info","version":1,
                    "inputs":{"path":expected_path},"outputs":{"info":"result"}}])
        );
        assert_eq!(expected["variables"], before["variables"]);
        assert_eq!(expected["resources"], before["resources"]);
        assert_eq!(expected["revision"], 8);
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("authored File Info must reopen");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        assert_eq!(draft.editor().undo_depth(), 1);
        draft.dispatch(Command::Undo).unwrap();
        let restored: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
        assert_eq!(restored["body"], before["body"]);
        assert_eq!(restored["variables"], before["variables"]);
        assert_eq!(restored["resources"], before["resources"]);
        assert_eq!(restored["revision"], 9);
        assert_eq!(draft.editor().history_state(), original);
        assert_eq!(draft.editor().undo_depth(), 0);
    }
}

fn rebind_saved_file_path(action: &str, revision: u64, target: &str) -> Command {
    edit(
        action,
        revision,
        Change::Input {
            key: "path".into(),
            value: Some(Input::Variable(id(target))),
        },
    )
}

fn file_path_rebind_fixture(action: &str, output: &str, target: &str) -> Value {
    let mut fixture = document(action, output);
    fixture["variables"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":target,"name":"Source","type":"FilePath","scope":"input"}));
    fixture["body"][0]["inputs"]["path"] = json!({"kind":"variable","id":"source"});
    if action == "file.read_text" {
        fixture["body"][0]["inputs"]["encoding"] =
            json!({"kind":"literal","value":{"type":"Text","value":""}});
    }
    fixture
}

#[test]
fn saved_file_path_reference_refuses_wire_growth_atomically() {
    use lensweft_editor::{workflow::MAX_WORKFLOW_BYTES, EditorSession};

    let target = format!("another_{}", "f".repeat(80));
    let mut observed = Vec::new();
    for (action, output) in READS {
        let mut fixture = file_path_rebind_fixture(action, output, &target);
        fixture["name"] = json!("");
        let wire: Value = serde_json::from_slice(&editable(&fixture).to_bytes().unwrap()).unwrap();
        let frame = serde_json::to_vec(&wire).unwrap().len() + 1;
        fixture["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - frame - 1));
        let mut draft = editable(&fixture);
        let before = draft.to_bytes().unwrap();
        assert_eq!(before.len(), MAX_WORKFLOW_BYTES - 1);
        let history = draft.editor().history_state();

        let command = rebind_saved_file_path(action, 7, &target);
        let mut bare = EditorSession::new(draft.editor().document().clone());
        bare.dispatch(command.clone()).unwrap();
        assert_eq!(bare.undo_depth(), 1);
        draft
            .dispatch(rebind_saved_file_path(action, 7, "source"))
            .unwrap();
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), 0);
        assert_eq!(
            draft.dispatch(rebind_saved_file_path(action, 6, &target)),
            Err(EditError::StaleRevision {
                expected: 6,
                actual: 7,
            })
        );
        assert_eq!(
            draft.dispatch(rebind_saved_file_path(action, 7, "charset")),
            Err(EditError::InvalidBinding)
        );
        assert_eq!(draft.to_bytes().unwrap(), before);

        let result = draft.dispatch(command);
        let editor = draft.editor();
        observed.push((
            action,
            result,
            editor.document().revision(),
            editor.history_state() == history,
            editor.undo_depth(),
            draft.to_bytes().is_ok_and(|written| written == before),
        ));
    }
    assert_eq!(
        observed,
        READS.map(|(action, _)| (action, Err(EditError::InvalidBinding), 7, true, 0, true))
    );
}

#[test]
fn saved_file_path_reference_keeps_exact_choice_and_one_undo() {
    let target = "source_alias";
    for (action, output) in READS {
        let fixture = file_path_rebind_fixture(action, output, target);
        let mut draft = editable(&fixture);
        let initial_state = draft.editor().history_state();
        draft
            .dispatch(rebind_saved_file_path(action, 7, target))
            .unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        let bytes = draft.to_bytes().unwrap();
        let mut expected = fixture.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["inputs"]["path"] = json!({"kind":"variable","id":target});
        assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("an eligible legacy FilePath reference must reopen");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().history_state(), initial_state);
        assert_eq!(draft.editor().undo_depth(), 0);
        let mut original = fixture;
        original["revision"] = json!(9);
        assert_eq!(
            serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
            original
        );
    }
}

fn change_read_text_encoding(revision: u64, value: Option<Input>) -> Command {
    edit(
        "file.read_text",
        revision,
        Change::Input {
            key: "encoding".into(),
            value,
        },
    )
}

fn assert_encoding_wire_refused(draft: &mut WorkflowDraft, command: Command) {
    use lensweft_editor::EditorSession;

    let mut bare = EditorSession::new(draft.editor().document().clone());
    bare.dispatch(command.clone()).unwrap();
    assert_eq!(bare.undo_depth(), 1, "bare Editor behavior is unchanged");

    let before = draft.to_bytes().unwrap();
    let revision = draft.editor().document().revision();
    let history = draft.editor().history_state();
    assert_eq!(
        draft.dispatch(command),
        Err(EditError::InvalidBinding),
        "a new Encoding must not make the existing saved workflow unsavable"
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().document().revision(), revision);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn saved_read_text_encoding_refuses_nonpersistable_escaped_literal() {
    use lensweft_editor::workflow::MAX_WORKFLOW_BYTES;

    let mut initial = document("file.read_text", "text");
    initial["body"][0]["inputs"]["encoding"] =
        json!({"kind":"literal","value":{"type":"Text","value":""}});
    let mut draft = editable(&initial);
    let huge = || Some(Input::Text("\"".repeat(MAX_WORKFLOW_BYTES / 2)));
    let before = draft.to_bytes().unwrap();
    let original = draft.editor().history_state();
    draft
        .dispatch(change_read_text_encoding(
            7,
            Some(Input::Text(String::new())),
        ))
        .unwrap();
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), original);
    assert_eq!(draft.editor().undo_depth(), 0);
    assert_eq!(
        draft.dispatch(change_read_text_encoding(6, huge())),
        Err(EditError::StaleRevision {
            expected: 6,
            actual: 7,
        })
    );
    assert_encoding_wire_refused(&mut draft, change_read_text_encoding(7, huge()));
}

#[test]
fn saved_read_text_encoding_reference_checks_remaining_wire_budget() {
    use lensweft_editor::workflow::MAX_WORKFLOW_BYTES;

    let mut initial = document("file.read_text", "text");
    initial["name"] = json!("");
    let framing = serde_json::to_vec(&initial).unwrap().len();
    initial["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - framing - 8));
    let mut draft = editable(&initial);
    assert!(MAX_WORKFLOW_BYTES - draft.to_bytes().unwrap().len() <= 16);
    assert_eq!(
        draft.dispatch(change_read_text_encoding(
            7,
            Some(Input::Variable(id("source")))
        )),
        Err(EditError::InvalidBinding)
    );
    assert_encoding_wire_refused(
        &mut draft,
        change_read_text_encoding(7, Some(Input::Variable(id("charset")))),
    );
}

#[test]
fn saved_read_text_encoding_round_trips_existing_modes_with_one_undo() {
    let literal = "  inert quote=\" and e\u{301}  ";
    for (replace, expected) in [
        (
            Some(Input::Text(literal.into())),
            json!({"kind":"literal","value":{"type":"Text","value":literal}}),
        ),
        (
            Some(Input::Variable(id("charset"))),
            json!({"kind":"variable","id":"charset"}),
        ),
        (None, Value::Null),
    ] {
        let mut original = document("file.read_text", "text");
        original["body"][0]["inputs"]["encoding"] =
            json!({"kind":"literal","value":{"type":"Text","value":""}});
        let mut draft = editable(&original);
        let initial_history = draft.editor().history_state();
        draft
            .dispatch(change_read_text_encoding(7, replace))
            .unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        let bytes = draft.to_bytes().unwrap();
        let written: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(written["body"][0]["inputs"]["encoding"], expected);
        if expected.is_null() {
            assert!(written["body"][0]["inputs"].get("encoding").is_none());
        }
        assert_eq!(
            written["body"][0]["inputs"]["path"],
            original["body"][0]["inputs"]["path"]
        );
        assert_eq!(
            written["body"][0]["outputs"],
            original["body"][0]["outputs"]
        );
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("eligible Read Text Encoding must remain reopenable");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        draft.dispatch(Command::Undo).unwrap();
        let restored: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
        assert_eq!(restored["body"], original["body"]);
        assert_eq!(restored["variables"], original["variables"]);
        assert_eq!(draft.editor().history_state(), initial_history);
        assert_eq!(draft.editor().undo_depth(), 0);
    }
}

#[test]
fn saved_read_text_path_and_encoding_share_one_wire_budget() {
    use lensweft_editor::{workflow::MAX_WORKFLOW_BYTES, EditorSession};

    let target = format!("another_{}", "f".repeat(80));
    let encoding = "\"".repeat(80);
    let mut fixture = file_path_rebind_fixture("file.read_text", "text", &target);
    fixture["name"] = json!("");
    let canonical =
        serde_json::from_slice::<Value>(&editable(&fixture).to_bytes().unwrap()).unwrap();
    let frame = serde_json::to_vec(&canonical).unwrap().len();
    fixture["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - frame - 185));

    for path_first in [true, false] {
        let mut draft = editable(&fixture);
        let path = |revision| rebind_saved_file_path("file.read_text", revision, &target);
        let enc =
            |revision| change_read_text_encoding(revision, Some(Input::Text(encoding.clone())));
        let (first, second) = if path_first {
            (path(7), enc(8))
        } else {
            (enc(7), path(8))
        };
        let initial_wire = serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap();
        assert_eq!(
            serde_json::to_vec(&initial_wire).unwrap().len(),
            MAX_WORKFLOW_BYTES - 185
        );
        let mut both = initial_wire;
        both["revision"] = json!(9);
        both["body"][0]["inputs"]["path"] = json!({"kind":"variable","id":target});
        both["body"][0]["inputs"]["encoding"]["value"]["value"] = json!(encoding);
        assert!(serde_json::to_vec(&both).unwrap().len() > MAX_WORKFLOW_BYTES);
        let original = draft.editor().history_state();
        draft.dispatch(first).unwrap();
        let after_first = draft.to_bytes().unwrap();
        let first_history = draft.editor().history_state();
        assert_eq!(draft.editor().undo_depth(), 1);
        let OpenedWorkflow::Editable(reopened) = decode(&after_first).unwrap() else {
            panic!("the first change must remain writable and reopenable");
        };
        assert_eq!(reopened.to_bytes().unwrap(), after_first);

        let mut bare = EditorSession::new(draft.editor().document().clone());
        bare.dispatch(second.clone()).unwrap();
        assert_eq!(bare.undo_depth(), 1, "the binding itself is valid");
        assert_eq!(draft.dispatch(second), Err(EditError::InvalidBinding));
        assert_eq!(draft.editor().document().revision(), 8);
        assert_eq!(draft.editor().undo_depth(), 1);
        assert_eq!(draft.editor().history_state(), first_history);
        assert_eq!(draft.to_bytes().unwrap(), after_first);

        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().undo_depth(), 0);
        assert_eq!(draft.editor().history_state(), original);
        let mut expected = fixture.clone();
        expected["revision"] = json!(9);
        assert_eq!(
            serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
            expected
        );
    }
}

#[test]
fn saved_read_text_literal_path_insert_preflights_wire_capacity() {
    use lensweft_editor::{workflow::MAX_WORKFLOW_BYTES, Action, Bindings, InsertionSlot};

    let mut fixture = document("file.read_text", "text");
    fixture["body"] = json!([]);
    fixture["name"] = json!("");
    let framing = serde_json::to_vec(&fixture).unwrap().len();
    fixture["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - framing - 64));
    let mut draft = editable(&fixture);
    let before = draft.to_bytes().unwrap();
    assert!(before.len() < MAX_WORKFLOW_BYTES);
    let path = "\\".repeat(80_000);
    let command = Command::InsertAction {
        slot: InsertionSlot {
            workflow: id("demo"),
            revision: 7,
            scope: vec![],
            left: None,
            right: None,
        },
        node_id: id("read"),
        action: Action::catalog(
            "file.read_text",
            1,
            Bindings {
                inputs: [
                    ("path".into(), Input::FilePath(path.clone())),
                    ("encoding".into(), Input::Text(String::new())),
                ]
                .into(),
                outputs: [("text".into(), id("result"))].into(),
            },
        )
        .unwrap(),
    };
    let history = draft.editor().history_state();
    assert_eq!(draft.dispatch(command), Err(EditError::InvalidBinding));
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().document().revision(), 7);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn saved_read_text_literal_path_binding_preflights_wire_capacity() {
    use lensweft_editor::workflow::MAX_WORKFLOW_BYTES;

    let mut fixture = document("file.read_text", "text");
    fixture["body"][0]["inputs"]["path"] =
        json!({"kind":"literal","value":{"type":"FilePath","value":"C:\\fixture.txt"}});
    fixture["name"] = json!("");
    let framing = serde_json::to_vec(&fixture).unwrap().len();
    fixture["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - framing - 64));
    let mut draft = editable(&fixture);
    let before = draft.to_bytes().unwrap();
    let replacement = "\\".repeat(80_000);
    let command = edit(
        "file.read_text",
        7,
        Change::Input {
            key: "path".into(),
            value: Some(Input::FilePath(replacement)),
        },
    );
    let history = draft.editor().history_state();
    assert_eq!(draft.dispatch(command), Err(EditError::InvalidBinding));
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().document().revision(), 7);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn saved_read_text_literal_path_at_wire_boundary_is_accepted() {
    use lensweft_editor::workflow::MAX_WORKFLOW_BYTES;

    let path = r"C:\fixture\Đơn.txt";
    let mut candidate = document("file.read_text", "text");
    candidate["body"][0]["inputs"]["path"] =
        json!({"kind":"literal","value":{"type":"FilePath","value":path}});
    candidate["body"][0]["inputs"]["encoding"] =
        json!({"kind":"literal","value":{"type":"Text","value":""}});
    candidate["name"] = json!("");
    candidate["revision"] = json!(8);
    let framing = serde_json::to_vec(&candidate).unwrap().len();
    candidate["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - framing));
    let mut initial = candidate.clone();
    initial["body"][0]["inputs"]["path"] =
        json!({"kind":"literal","value":{"type":"FilePath","value":"C:\\fixture.txt"}});
    let mut draft = editable(&initial);
    draft
        .dispatch(edit(
            "file.read_text",
            8,
            Change::Input {
                key: "path".into(),
                value: Some(Input::FilePath(path.into())),
            },
        ))
        .unwrap();
    assert_eq!(draft.to_bytes().unwrap().len(), MAX_WORKFLOW_BYTES);
    assert_eq!(draft.editor().undo_depth(), 1);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().undo_depth(), 0);
    let mut expected = initial;
    expected["revision"] = json!(10);
    assert_eq!(
        serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
        expected
    );
}

#[test]
fn saved_read_text_catalog_literal_path_preflights_wire_capacity() {
    use lensweft_editor::{workflow::MAX_WORKFLOW_BYTES, Action, Bindings, EditorSession};

    let mut fixture = document("file.read_text", "text");
    fixture["name"] = json!("");
    let framing = serde_json::to_vec(&fixture).unwrap().len();
    fixture["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - framing - 256));
    let mut draft = editable(&fixture);
    let path = "\\".repeat(80_000);
    let Action::Catalog(action) = Action::catalog(
        "file.read_text",
        1,
        Bindings {
            inputs: [
                ("path".into(), Input::FilePath(path)),
                ("encoding".into(), Input::Text(String::new())),
            ]
            .into(),
            outputs: [("text".into(), id("result"))].into(),
        },
    )
    .unwrap() else {
        panic!("canonical Read Text");
    };
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let command = Command::SetBinding {
        workflow: id("demo"),
        revision: 7,
        node_id: id("read"),
        binding: Binding::Catalog(action),
    };
    let mut bare = EditorSession::new(draft.editor().document().clone());
    bare.dispatch(command.clone()).unwrap();
    assert_eq!(bare.undo_depth(), 1);
    assert_eq!(draft.dispatch(command), Err(EditError::InvalidBinding));
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);

    let mut valid = editable(&fixture);
    let Action::Catalog(action) = Action::catalog(
        "file.read_text",
        1,
        Bindings {
            inputs: [
                (
                    "path".into(),
                    Input::FilePath(r"C:\fixture\other.txt".into()),
                ),
                ("encoding".into(), Input::Text(String::new())),
            ]
            .into(),
            outputs: [("text".into(), id("result"))].into(),
        },
    )
    .unwrap() else {
        panic!("canonical Read Text");
    };
    valid
        .dispatch(Command::SetBinding {
            workflow: id("demo"),
            revision: 7,
            node_id: id("read"),
            binding: Binding::Catalog(action),
        })
        .unwrap();
    assert_eq!(valid.editor().undo_depth(), 1);
}

#[test]
fn saved_read_text_undo_refuses_revision_growth_at_wire_boundary() {
    use lensweft_editor::workflow::{DraftEditError, MAX_WORKFLOW_BYTES};

    let path = r"C:\fixture\Đơn.txt";
    let mut fixture = document("file.read_text", "text");
    fixture["body"][0]["inputs"]["path"] =
        json!({"kind":"literal","value":{"type":"FilePath","value":path}});
    fixture["body"][0]["inputs"]["encoding"] =
        json!({"kind":"literal","value":{"type":"Text","value":""}});
    fixture["name"] = json!("");
    fixture["revision"] = json!(8);
    let framing = serde_json::to_vec(&fixture).unwrap().len();
    fixture["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - framing));
    let mut draft = editable(&fixture);
    assert_eq!(draft.to_bytes().unwrap().len(), MAX_WORKFLOW_BYTES);
    draft
        .dispatch(edit(
            "file.read_text",
            8,
            Change::Input {
                key: "path".into(),
                value: Some(Input::FilePath("x".into())),
            },
        ))
        .unwrap();
    let after_edit = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    assert_eq!(
        draft.dispatch_with_diagnostic(Command::Undo),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(draft.to_bytes().unwrap(), after_edit);
    assert_eq!(draft.editor().document().revision(), 9);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 1);

    let mut legal = editable(&document("file.read_text", "text"));
    legal
        .dispatch(edit(
            "file.read_text",
            7,
            Change::Input {
                key: "path".into(),
                value: Some(Input::FilePath("x".into())),
            },
        ))
        .unwrap();
    legal.dispatch(Command::Undo).unwrap();
    assert_eq!(legal.editor().undo_depth(), 0);
}

#[test]
fn saved_read_text_undo_refuses_label_restore_wire_growth() {
    use lensweft_editor::workflow::{DraftEditError, MAX_WORKFLOW_BYTES};

    let mut fixture = document("file.read_text", "text");
    fixture["body"][0]["label"] = json!("Long name");
    fixture["revision"] = json!(10);
    fixture["name"] = json!("");
    let framing = serde_json::to_vec(&fixture).unwrap().len();
    fixture["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - framing + 1));
    fixture["revision"] = json!(8);
    let mut draft = editable(&fixture);
    let command = Command::RenameStep {
        workflow: id("demo"),
        revision: 8,
        node_id: id("read"),
        label: None,
    };
    draft.dispatch(command).unwrap();
    let after = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    assert_eq!(
        draft.dispatch_with_diagnostic(Command::Undo),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(draft.to_bytes().unwrap(), after);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 1);
}

#[test]
fn saved_read_text_insert_with_local_literal_path_preflights_wire_capacity() {
    use lensweft_editor::{
        workflow::MAX_WORKFLOW_BYTES, Action, Bindings, InsertionSlot, Scalar, Scope, Variable,
    };

    let mut fixture = document("file.read_text", "text");
    fixture["body"] = json!([]);
    fixture["name"] = json!("");
    let framing = serde_json::to_vec(&fixture).unwrap().len();
    fixture["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - framing - 64));
    let mut draft = editable(&fixture);
    let path = "\\".repeat(80_000);
    let action = Action::catalog(
        "file.read_text",
        1,
        Bindings {
            inputs: [
                ("path".into(), Input::FilePath(path)),
                ("encoding".into(), Input::Text(String::new())),
            ]
            .into(),
            outputs: [("text".into(), id("fresh"))].into(),
        },
    )
    .unwrap();
    let command = Command::InsertActionWithLocals {
        slot: InsertionSlot {
            workflow: id("demo"),
            revision: 7,
            scope: vec![],
            left: None,
            right: None,
        },
        node_id: id("read"),
        action,
        variables: vec![Variable {
            id: id("fresh"),
            name: "Fresh".into(),
            ty: Scalar::Text,
            scope: Scope::Local,
        }],
    };
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    assert_eq!(draft.dispatch(command), Err(EditError::InvalidBinding));
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn saved_file_info_record_refuses_unpersistable_change_before_revision_or_undo() {
    use lensweft_editor::{
        workflow::{DraftEditError, MAX_WORKFLOW_BYTES},
        EditorSession,
    };

    let mut initial = document("file.info", "info");
    let target = format!("record_{}", "x".repeat(80));
    initial["variables"][2]["type"] = json!("Record");
    initial["variables"][3]["type"] = json!("Record");
    initial["variables"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":target,"name":"Report","type":"Record","scope":"output"}));
    initial["name"] = json!("");
    // The real encoder falls back to compact JSON before refusing the draft.
    let frame: Value = serde_json::from_slice(&editable(&initial).to_bytes().unwrap()).unwrap();
    let compact_frame = serde_json::to_vec(&frame).unwrap().len();
    initial["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - compact_frame - 2));
    let mut draft = editable(&initial);
    let before = draft.to_bytes().unwrap();
    assert_eq!(before.len(), MAX_WORKFLOW_BYTES - 1);
    let mut over_cap: Value = serde_json::from_slice(&before).unwrap();
    over_cap["revision"] = json!(8);
    over_cap["body"][0]["outputs"]["info"] = json!(target);
    assert!(serde_json::to_vec(&over_cap).unwrap().len() > MAX_WORKFLOW_BYTES);
    let history = draft.editor().history_state();
    let output = |value: &str| {
        edit(
            "file.info",
            7,
            Change::Output {
                key: "info".into(),
                value: Some(id(value)),
            },
        )
    };
    let command = output(&target);
    let mut bare = EditorSession::new(draft.editor().document().clone());
    bare.dispatch(command.clone()).unwrap();
    assert_eq!(bare.undo_depth(), 1);
    assert_eq!(
        draft.dispatch_with_diagnostic(command),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().document().revision(), 7);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
    draft.dispatch_with_diagnostic(output("report")).unwrap();
    let saved = draft.to_bytes().unwrap();
    let mut expected: Value = serde_json::from_slice(&before).unwrap();
    expected["revision"] = json!(8);
    expected["body"][0]["outputs"]["info"] = json!("report");
    assert_eq!(serde_json::from_slice::<Value>(&saved).unwrap(), expected);
    assert_eq!(draft.editor().undo_depth(), 1);
    draft.dispatch(Command::Undo).unwrap();
    let undone: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    let before: Value = serde_json::from_slice(&before).unwrap();
    assert_eq!(undone["body"], before["body"]);
    assert_eq!(draft.editor().undo_depth(), 0);
}

// Preserve C14's original directed and whole-action File Info wire guard.
// A bare Editor still validates the binding but does not own persistence.
fn saved_file_info_path_requires_existing_workflow_wire(whole: bool) {
    use lensweft_editor::{
        workflow::{DraftEditError, MAX_WORKFLOW_BYTES},
        Action, Bindings, EditorSession,
    };

    let change = |revision, path| {
        if !whole {
            return edit(
                "file.info",
                revision,
                Change::Input {
                    key: "path".into(),
                    value: Some(path),
                },
            );
        }
        let Action::Catalog(action) = Action::catalog(
            "file.info",
            1,
            Bindings {
                inputs: [("path".into(), path)].into(),
                outputs: [("info".into(), id("result"))].into(),
            },
        )
        .unwrap() else {
            panic!("canonical File Info");
        };
        Command::SetBinding {
            workflow: id("demo"),
            revision,
            node_id: id("read"),
            binding: Binding::Catalog(action),
        }
    };
    let rejects_without_edit = |draft: &mut WorkflowDraft, path: Input| {
        let initial = draft.to_bytes().unwrap();
        let history = draft.editor().history_state();
        let command = change(7, path);
        let mut bare = EditorSession::new(draft.editor().document().clone());
        bare.dispatch(command.clone()).unwrap();
        assert_eq!(bare.undo_depth(), 1);
        assert_eq!(
            draft.dispatch_with_diagnostic(command),
            Err(DraftEditError::WireTooLarge)
        );
        assert_eq!(draft.to_bytes().unwrap(), initial);
        assert_eq!(draft.editor().document().revision(), 7);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), 0);
    };

    let mut initial = document("file.info", "info");
    initial["variables"][2]["type"] = json!("Record");
    initial["variables"][3]["type"] = json!("Record");

    let oversized_literal = || Input::FilePath("\"".repeat(MAX_WORKFLOW_BYTES / 2));
    let mut literal = editable(&initial);
    assert_eq!(
        literal.dispatch_with_diagnostic(change(6, oversized_literal())),
        Err(DraftEditError::Edit(EditError::StaleRevision {
            expected: 6,
            actual: 7,
        }))
    );
    // The compact escaped literal alone fills the cap, before document framing.
    rejects_without_edit(&mut literal, oversized_literal());

    let long_ref = format!("source_{}", "x".repeat(80));
    initial["variables"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":long_ref,"name":"Source","type":"FilePath","scope":"input"}));
    let mut dense = initial.clone();
    dense["name"] = json!("");
    let frame: Value = serde_json::from_slice(&editable(&dense).to_bytes().unwrap()).unwrap();
    let compact_frame = serde_json::to_vec(&frame).unwrap().len();
    dense["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - compact_frame - 2));
    let mut dense = editable(&dense);
    let before = dense.to_bytes().unwrap();
    assert_eq!(before.len(), MAX_WORKFLOW_BYTES - 1);
    let mut irreducible: Value = serde_json::from_slice(&before).unwrap();
    irreducible["revision"] = json!(8);
    irreducible["body"][0]["inputs"]["path"] = json!({"kind":"variable","id":long_ref});
    assert!(serde_json::to_vec(&irreducible).unwrap().len() > MAX_WORKFLOW_BYTES);
    rejects_without_edit(&mut dense, Input::Variable(id(&long_ref)));

    let raw = "  inert \"metadata\"\t0007\n/e\u{301}  ";
    for (value, expected) in [
        (
            Input::FilePath(raw.into()),
            json!({"kind":"literal","value":{"type":"FilePath","value":raw}}),
        ),
        (
            Input::Variable(id(&long_ref)),
            json!({"kind":"variable","id":long_ref}),
        ),
    ] {
        let mut draft = editable(&initial);
        let history = draft.editor().history_state();
        draft.dispatch_with_diagnostic(change(7, value)).unwrap();
        let bytes = draft.to_bytes().unwrap();
        let mut expected_doc = initial.clone();
        expected_doc["revision"] = json!(8);
        expected_doc["body"][0]["inputs"]["path"] = expected;
        assert_eq!(
            serde_json::from_slice::<Value>(&bytes).unwrap(),
            expected_doc
        );
        assert_eq!(draft.editor().undo_depth(), 1);
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("the safe FilePath edit must reopen");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        draft.dispatch(Command::Undo).unwrap();
        let undone: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
        assert_eq!(undone["body"], initial["body"]);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), 0);
    }
}

#[test]
fn saved_file_info_field_path_preserves_wire_budget() {
    saved_file_info_path_requires_existing_workflow_wire(false);
}

#[test]
fn saved_file_info_whole_path_preserves_wire_budget() {
    saved_file_info_path_requires_existing_workflow_wire(true);
}

fn check_saved_legacy_file_literal_path(action: &str, output: &str) {
    use lensweft_editor::{
        workflow::{DraftEditError, WorkflowError, MAX_WORKFLOW_BYTES},
        EditorSession,
    };

    let mut seed = document(action, output);
    seed["body"][0]["inputs"]["path"] = json!({"kind":"variable","id":"source"});
    seed["layout"]["groups"] = json!([{"id":"pad","name":"","members":[]}]);
    let overhead = serde_json::to_vec(&seed).unwrap().len();
    seed["layout"]["groups"][0]["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - overhead - 97));
    let mut draft = editable(&seed);
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    assert_eq!(before.len(), MAX_WORKFLOW_BYTES - 96);
    let command = |change| edit(action, 7, change);
    let path = |value: Input| Change::Input {
        key: "path".into(),
        value: Some(value),
    };
    let literal = |value: &str| json!({"kind":"literal","value":{"type":"FilePath","value":value}});
    let escaped = "\"".repeat(100);
    let mut over = seed.clone();
    over["revision"] = json!(8);
    over["body"][0]["inputs"]["path"] = literal(&escaped);
    assert!(serde_json::to_vec(&over).unwrap().len() > MAX_WORKFLOW_BYTES);
    drop(over);

    let oversized = command(path(Input::FilePath(escaped)));
    let mut bare = EditorSession::new(draft.editor().document().clone());
    bare.dispatch(oversized.clone())
        .expect("the already-admitted typed path is valid");
    assert_eq!(bare.undo_depth(), 1);

    let result = draft.dispatch_with_diagnostic(oversized);
    if result.is_ok() {
        assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooLarge)));
        eprintln!(
            "stock {action} published an opaque FilePath that the actual v1 encoder cannot save"
        );
    }
    assert_eq!(result, Err(DraftEditError::WireTooLarge));
    assert_eq!(draft.editor().document().revision(), 7);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
    assert!(draft.to_bytes().unwrap() == before);

    assert_eq!(
        draft.dispatch_with_diagnostic(command(path(Input::FilePath(" \t ".into())))),
        Err(DraftEditError::Edit(EditError::InvalidBinding))
    );
    assert!(draft.to_bytes().unwrap() == before);
    assert_eq!(draft.editor().undo_depth(), 0);
    let inert = "  opaque/Đo\u{301}t/\t0007\n  ";
    draft
        .dispatch(command(path(Input::FilePath(inert.into()))))
        .unwrap();
    let saved = draft.to_bytes().unwrap();
    let mut expected = seed;
    expected["revision"] = json!(8);
    expected["body"][0]["inputs"]["path"] = literal(inert);
    let wire: Value = serde_json::from_slice(&saved).unwrap();
    assert!(wire == expected, "only the previously bound Path changes");
    assert!(editable(&wire).to_bytes().unwrap() == saved);
    assert_eq!(draft.editor().undo_depth(), 1);
    draft.dispatch(Command::Undo).unwrap();
    let mut original: Value = serde_json::from_slice(&before).unwrap();
    original["revision"] = json!(9);
    assert!(serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap() == original);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn saved_file_exists_literal_path_refuses_encoded_overflow_before_any_edit() {
    check_saved_legacy_file_literal_path("file.exists", "exists");
}

#[test]
fn saved_file_checksum_literal_path_refuses_encoded_overflow_before_any_edit() {
    check_saved_legacy_file_literal_path("file.checksum", "sha256");
}
