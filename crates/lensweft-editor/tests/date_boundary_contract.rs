//! Exact v1 Date Boundary authoring through the same entry points as Studio.
use lensweft_catalog::MonthBoundary;
use lensweft_editor::{
    workflow::{decode, open, OpenedWorkflow},
    Binding, Change, Command, EditError, Id, Input,
};
use serde_json::{json, Value};

fn literal_choice(raw: &str) -> Value {
    json!({"kind":"literal","value":{"type":"Text","value":raw}})
}

fn wire(choice: Value) -> Value {
    json!({
        "schema_version": 1, "workflow_id": "flow", "revision": 7, "name": "Synthetic Date",
        "resources": [], "subflows": [], "layout": {"positions": {}},
        "variables": [
            {"id":"date_source","name":"Same","scope":"input","type":"Date"},
            {"id":"date_out","name":"Same","scope":"output","type":"Date"},
            {"id":"choice_src","name":"Same","scope":"input","type":"Text"}
        ],
        "body": [{
            "kind":"action", "id":"step", "action":"date.boundary", "version":1,
            "inputs":{"value":{"kind":"variable","id":"date_source"}, "which": choice},
            "outputs":{"date":"date_out"}
        }]
    })
}

fn edit(revision: u64, value: Option<Input>) -> Command {
    Command::SetBinding {
        workflow: Id::new("flow").unwrap(),
        revision,
        node_id: Id::new("step").unwrap(),
        binding: Binding::Field {
            action: "date.boundary".into(),
            version: 1,
            change: Change::Input {
                key: "which".into(),
                value,
            },
        },
    }
}

#[test]
fn date_boundary_two_literal_choices_keep_exact_ids_save_and_undo() {
    for (before, after) in [
        (MonthBoundary::Start, MonthBoundary::End),
        (MonthBoundary::End, MonthBoundary::Start),
    ] {
        let initial = wire(literal_choice(before.wire()));
        let OpenedWorkflow::Editable(mut draft) =
            decode(&serde_json::to_vec(&initial).unwrap()).unwrap()
        else {
            panic!("the present v1 choice must open")
        };
        let initial_bytes = draft.to_bytes().unwrap();
        let initial_history = draft.editor().history_state();
        for refused in [
            None,
            Some(Input::Variable(Id::new("choice_src").unwrap())),
            Some(Input::Text("START_OF_MONTH".into())),
            Some(Input::Text("start_of_month ".into())),
            Some(Input::Boolean(false)),
        ] {
            assert_eq!(
                draft.dispatch(edit(7, refused)),
                Err(EditError::InvalidBinding)
            );
            assert_eq!(draft.to_bytes().unwrap(), initial_bytes);
            assert_eq!(draft.editor().history_state(), initial_history);
            assert_eq!(draft.editor().undo_depth(), 0);
        }

        draft
            .dispatch(edit(7, Some(Input::Text(after.wire().into()))))
            .unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        let mut expected: Value = serde_json::from_slice(&initial_bytes).unwrap();
        expected["revision"] = json!(8);
        expected["body"][0]["inputs"]["which"] = literal_choice(after.wire());
        let encoded = draft.to_bytes().unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&encoded).unwrap(), expected);
        assert!(matches!(
            draft.dispatch(edit(7, None)),
            Err(EditError::StaleRevision { .. })
        ));
        assert_eq!(draft.to_bytes().unwrap(), encoded);

        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("date-boundary.lwflow");
        draft.save_as(&path).unwrap();
        let OpenedWorkflow::Editable(reopened) = open(&path).unwrap() else {
            panic!("save as must reopen without repair")
        };
        assert_eq!(reopened.to_bytes().unwrap(), encoded);
        assert_eq!(reopened.editor().undo_depth(), 0);
        draft.dispatch(Command::Undo).unwrap();
        expected["revision"] = json!(9);
        expected["body"][0]["inputs"]["which"] = literal_choice(before.wire());
        assert_eq!(
            serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
            expected
        );
        assert_eq!(draft.editor().undo_depth(), 0);
    }
}

fn assert_historical_wire_refused(unsupported: Value) {
    let bytes = serde_json::to_vec(&wire(unsupported)).unwrap();
    let OpenedWorkflow::ReadOnly(view) = decode(&bytes).unwrap() else {
        panic!("same-version Date Boundary choice drift became editable")
    };
    assert_eq!(view.original_bytes(), bytes);
}

#[test]
fn date_boundary_rejects_expanded_choice_at_saved_wire_entry() {
    // An added metadata value must not silently change the v1 authoring vocabulary.
    assert_historical_wire_refused(literal_choice("middle_of_month"));
}

#[test]
fn date_boundary_rejects_reference_choice_at_saved_wire_entry() {
    // A Text workflow input is valid in other fields, but not as Boundary's choice.
    assert_historical_wire_refused(json!({"kind":"variable","id":"choice_src"}));
}
