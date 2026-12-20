//! Saved CSV Read option/typed destination edits preserve exact authoring
//! identity and a persistable draft. No file or CSV data is read or executed.

use lensweft_editor::{
    workflow::{
        decode, DraftEditError, OpenedWorkflow, WorkflowDraft, WorkflowError, MAX_WORKFLOW_BYTES,
    },
    Binding, Change, Command, EditError, EditorSession, Id, Input,
};
use serde_json::{json, Value};

const OTHER_TABLE: &str = "existing_workflow_output_table_destination";
const ENCODING_INPUT: &str = "workflow_input_canonical_encoding_value";

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn literal(value: &str, ty: &str) -> Value {
    json!({"kind":"literal","value":{"type":ty,"value":value}})
}

fn fixture(delimiter: &str, include_encoding: bool, headroom: Option<usize>) -> WorkflowDraft {
    let mut wire = json!({
        "schema_version":1, "workflow_id":"saved_csv_options", "name":"", "revision":7,
        "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"table_here","name":"Rows","type":"DataTable","scope":"local"},
            {"id":OTHER_TABLE,"name":"Rows","type":"DataTable","scope":"output"},
            {"id":"input_table","name":"Rows","type":"DataTable","scope":"input"},
            {"id":ENCODING_INPUT,"name":"Encoding","type":"Text","scope":"input"}
        ],
        "body":[{"id":"read","kind":"action","action":"csv.read","version":1,
            "inputs":{"path":literal("  synthetic/e\u{301}/0007.csv  ", "FilePath"),
                      "delimiter":literal(delimiter,"Text")},
            "outputs":{"table":"table_here"}}]
    });
    if include_encoding {
        wire["body"][0]["inputs"]["encoding"] = literal("utf-8", "Text");
    }
    if let Some(headroom) = headroom {
        let initial = serde_json::to_vec(&wire).unwrap();
        // Near the cap, the encoder uses compact JSON and appends a newline
        // only when the compact payload is strictly below the byte limit.
        let framing = usize::from(headroom != 0);
        let padding = MAX_WORKFLOW_BYTES - headroom - framing - initial.len();
        wire["name"] = json!("a".repeat(padding));
    }
    let bytes = serde_json::to_vec(&wire).unwrap();
    let draft = read(&bytes);
    if let Some(headroom) = headroom {
        assert_eq!(
            draft.to_bytes().unwrap().len(),
            MAX_WORKFLOW_BYTES - headroom
        );
    }
    draft
}

fn read(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("valid existing inert CSV Read authoring wire")
    };
    draft
}

fn compact_len(draft: &WorkflowDraft) -> usize {
    let value: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    serde_json::to_vec(&value).unwrap().len()
}

fn edit(draft: &WorkflowDraft, change: Change) -> Command {
    let doc = draft.editor().document();
    Command::SetBinding {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        node_id: id("read"),
        binding: Binding::Field {
            action: "csv.read".into(),
            version: 1,
            change,
        },
    }
}

fn cases() -> [(&'static str, &'static str, Change); 4] {
    [
        (
            "encoding literal",
            "\t",
            Change::Input {
                key: "encoding".into(),
                value: Some(Input::Text("inert long authoring Text option".into())),
            },
        ),
        (
            "encoding typed reference",
            "\t",
            Change::Input {
                key: "encoding".into(),
                value: Some(Input::Variable(id(ENCODING_INPUT))),
            },
        ),
        (
            "single TAB delimiter",
            ",",
            Change::Input {
                key: "delimiter".into(),
                value: Some(Input::Text("\t".into())),
            },
        ),
        (
            "existing writable table",
            "\t",
            Change::Output {
                key: "table".into(),
                value: Some(id(OTHER_TABLE)),
            },
        ),
    ]
}

#[test]
fn saved_csv_options_and_table_refuse_overflow_before_edit_or_undo() {
    for (case, delimiter, change) in cases() {
        let mut draft = fixture(delimiter, true, Some(0));
        let initial = draft.to_bytes().unwrap();
        let history = draft.editor().history_state();
        let doc = draft.editor().document().clone();
        let command = edit(&draft, change);
        // A bare EditorSession has no persistent workflow metadata; keep its behavior.
        let mut bare = EditorSession::new(doc.clone());
        bare.dispatch(command.clone()).unwrap();
        assert_eq!(
            bare.undo_depth(),
            1,
            "{case}: an otherwise valid authoring edit"
        );

        let actual = draft.dispatch_with_diagnostic(command);
        if actual.is_ok() {
            assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooLarge)));
            eprintln!("{case}: stock committed the change, but the canonical encoder refuses it");
        }
        assert_eq!(actual, Err(DraftEditError::WireTooLarge), "{case}");
        assert_eq!(draft.to_bytes().unwrap(), initial);
        assert_eq!(draft.editor().document(), &doc);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), 0);
    }
}

#[test]
fn saved_csv_fields_fit_exact_wire_round_trip_and_one_undo() {
    for (case, delimiter, change) in cases() {
        let mut small = fixture(delimiter, true, None);
        // Literal and reference shapes can have different pretty-print overhead.
        let baseline = compact_len(&small);
        small.dispatch(edit(&small, change.clone())).unwrap();
        let growth = compact_len(&small).checked_sub(baseline).unwrap();
        assert!(growth > 0, "{case} must grow the persisted encoding");

        let mut draft = fixture(delimiter, true, Some(growth));
        let before: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
        let original_history = draft.editor().history_state();
        let mut expected = before.clone();
        expected["revision"] = json!(8);
        match &change {
            Change::Input {
                key,
                value: Some(Input::Text(value)),
            } => expected["body"][0]["inputs"][key.as_str()] = literal(value, "Text"),
            Change::Input {
                key,
                value: Some(Input::Variable(value)),
            } => {
                expected["body"][0]["inputs"][key.as_str()] =
                    json!({"kind":"variable","id":value.as_str()})
            }
            Change::Output {
                key,
                value: Some(value),
            } => expected["body"][0]["outputs"][key.as_str()] = json!(value.as_str()),
            _ => panic!("unsupported witness case"),
        }
        draft.dispatch(edit(&draft, change)).unwrap();
        let saved = draft.to_bytes().unwrap();
        assert_eq!(saved.len(), MAX_WORKFLOW_BYTES, "{case}");
        assert_eq!(
            serde_json::from_slice::<Value>(&saved).unwrap(),
            expected,
            "{case}: only the exact directed field changes"
        );
        assert_eq!(read(&saved).to_bytes().unwrap(), saved);
        assert_eq!(draft.editor().undo_depth(), 1);
        draft.dispatch(Command::Undo).unwrap();
        let mut undone = before;
        undone["revision"] = json!(9);
        assert_eq!(
            serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
            undone
        );
        assert_eq!(draft.editor().undo_depth(), 0);
        assert_eq!(draft.editor().history_state(), original_history);
    }
}

#[test]
fn saved_csv_encoding_can_be_omitted_without_touching_tab_or_table_and_wrong_scope_refuses() {
    let mut draft = fixture("\t", true, Some(0));
    let before = draft.to_bytes().unwrap();
    let baseline: Value = serde_json::from_slice(&before).unwrap();
    let original_history = draft.editor().history_state();

    let same = Change::Input {
        key: "encoding".into(),
        value: Some(Input::Text("utf-8".into())),
    };
    draft.dispatch(edit(&draft, same)).unwrap();
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().undo_depth(), 0);
    assert_eq!(draft.editor().history_state(), original_history);
    let wrong = Change::Output {
        key: "table".into(),
        value: Some(id("input_table")),
    };
    assert_eq!(
        draft.dispatch_with_diagnostic(edit(&draft, wrong)),
        Err(DraftEditError::Edit(EditError::InvalidScope))
    );
    assert_eq!(draft.to_bytes().unwrap(), before);

    let clear = Change::Input {
        key: "encoding".into(),
        value: None,
    };
    draft.dispatch(edit(&draft, clear)).unwrap();
    let mut expected = baseline.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["inputs"]
        .as_object_mut()
        .unwrap()
        .remove("encoding");
    let saved = draft.to_bytes().unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&saved).unwrap(), expected);
    assert_eq!(read(&saved).to_bytes().unwrap(), saved);
    assert_eq!(draft.editor().undo_depth(), 1);

    let same_tab = Change::Input {
        key: "delimiter".into(),
        value: Some(Input::Text("\t".into())),
    };
    let mut reopened = read(&saved);
    reopened.dispatch(edit(&reopened, same_tab)).unwrap();
    assert_eq!(
        reopened.to_bytes().unwrap(),
        saved,
        "absent encoding remains absent"
    );
    assert_eq!(reopened.editor().undo_depth(), 0);
    draft.dispatch(Command::Undo).unwrap();
    let mut reversed = baseline;
    reversed["revision"] = json!(9);
    assert_eq!(
        serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
        reversed
    );
    assert_eq!(draft.editor().undo_depth(), 0);
    assert_eq!(draft.editor().history_state(), original_history);
}
