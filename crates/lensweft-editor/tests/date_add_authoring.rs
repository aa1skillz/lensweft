//! Date Add v1 authoring only. No clock, timezone, adapter or execution.

use lensweft_catalog::{availability, Availability};
use lensweft_editor::{
    workflow::{decode, open, DraftEditError, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES},
    Action, Binding, Bindings, Change, Command, Date, EditError, EditorSession, HistoryStateId, Id,
    Input, InsertionSlot, Scalar, Scope, Variable, WorkflowDocument,
};
use serde_json::{json, Value};

mod own_result;

const ACTION: &str = "date.add";
const REV: u64 = 7;

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn date(wire: &str) -> Date {
    Date::from_wire(wire).unwrap()
}

fn variable(name: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(name),
        name: "Same label".into(),
        ty,
        scope,
    }
}

fn draft() -> WorkflowDraft {
    let declarations = vec![
        variable("date_a", Scalar::Date, Scope::Input),
        variable("date_b", Scalar::Date, Scope::Input),
        variable("text_input", Scalar::Text, Scope::Input),
        variable("date_local", Scalar::Date, Scope::Local),
        variable("date_out", Scalar::Date, Scope::Output),
        variable("text_out", Scalar::Text, Scope::Output),
    ];
    WorkflowDraft::new(
        "Synthetic Date Add",
        EditorSession::new(
            WorkflowDocument::with_variables(id("date_add"), REV, vec![], declarations).unwrap(),
        ),
    )
}

fn bindings(source: Input, amount: i64, output: &str) -> Bindings {
    Bindings {
        inputs: [
            ("value".into(), source),
            ("amount".into(), Input::Integer(amount)),
            ("unit".into(), Input::Text("day".into())),
        ]
        .into(),
        outputs: [("date".into(), id(output))].into(),
    }
}

fn apply_insert(draft: &mut WorkflowDraft, inputs: Bindings) -> Result<(), EditError> {
    draft.dispatch(Command::InsertAction {
        slot: slot(),
        node_id: id("step"),
        action: Action::catalog(ACTION, 1, inputs)?,
    })
}

fn slot() -> InsertionSlot {
    InsertionSlot {
        workflow: id("date_add"),
        revision: REV,
        scope: vec![],
        left: None,
        right: None,
    }
}

fn set(revision: u64, binding: Binding) -> Command {
    Command::SetBinding {
        workflow: id("date_add"),
        revision,
        node_id: id("step"),
        binding,
    }
}

fn field(revision: u64, change: Change) -> Command {
    set(
        revision,
        Binding::Field {
            action: ACTION.into(),
            version: 1,
            change,
        },
    )
}

fn input(revision: u64, key: &str, value: Option<Input>) -> Command {
    field(
        revision,
        Change::Input {
            key: key.into(),
            value,
        },
    )
}

fn snapshot(draft: &WorkflowDraft) -> (Vec<u8>, u64, HistoryStateId, usize) {
    (
        draft.to_bytes().unwrap(),
        draft.editor().document().revision(),
        draft.editor().history_state(),
        draft.editor().undo_depth(),
    )
}

fn reopened(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("expected editable Date Add v1");
    };
    draft
}

#[test]
fn date_add_checked_proleptic_gregorian_boundaries_and_signed_extremes() {
    for (source, amount, expected) in [
        ("2024-02-28", 1, "2024-02-29"),
        ("2024-02-28", 2, "2024-03-01"),
        ("2024-03-01", -1, "2024-02-29"),
        ("2024-03-01", -2, "2024-02-28"),
        ("1900-02-28", 1, "1900-03-01"),
        ("2000-02-28", 1, "2000-02-29"),
        ("2100-03-01", -1, "2100-02-28"),
        ("2400-03-01", -1, "2400-02-29"),
        ("2024-12-31", 1, "2025-01-01"),
        ("2025-01-01", -1, "2024-12-31"),
        ("0001-01-01", 0, "0001-01-01"),
        ("9999-12-31", 0, "9999-12-31"),
        ("0001-01-01", 3_652_058, "9999-12-31"),
        ("9999-12-31", -3_652_058, "0001-01-01"),
    ] {
        assert_eq!(
            date(source).checked_add_days(amount),
            Some(date(expected)),
            "{source} plus {amount} day(s)"
        );
    }
    for (source, amount) in [
        ("0001-01-01", -1),
        ("9999-12-31", 1),
        ("0001-01-01", 3_652_059),
        ("9999-12-31", -3_652_059),
        ("9999-12-31", i64::MAX),
        ("0001-01-01", i64::MIN),
    ] {
        assert_eq!(date(source).checked_add_days(amount), None);
    }
    for invalid in ["0000-01-01", "1900-02-29", "2024-04-31", "10000-01-01"] {
        assert_eq!(Date::from_wire(invalid), None);
    }
}

#[test]
fn date_add_insert_saved_edit_save_open_and_undo_keep_exact_directed_wire() {
    assert_eq!(availability(ACTION, Some(1)), Availability::Unsupported);
    let mut draft = draft();
    let empty = snapshot(&draft);
    apply_insert(
        &mut draft,
        bindings(Input::Date(date("2024-03-01")), -3, "date_local"),
    )
    .unwrap();
    let inserted = snapshot(&draft);
    let parsed: Value = serde_json::from_slice(&inserted.0).unwrap();
    assert_eq!(
        parsed["body"][0],
        json!({"id":"step","kind":"action","action":"date.add","version":1,
            "inputs":{
                "value":{"kind":"literal","value":{"type":"Date","value":"2024-03-01"}},
                "amount":{"kind":"literal","value":{"type":"Integer","value":-3}},
                "unit":{"kind":"literal","value":{"type":"Text","value":"day"}}
            },
            "outputs":{"date":"date_local"}})
    );
    assert_eq!((inserted.1, inserted.3), (REV + 1, 1));
    assert_eq!(reopened(&inserted.0).to_bytes().unwrap(), inserted.0);

    draft
        .dispatch(input(REV + 1, "amount", Some(Input::Integer(0))))
        .unwrap();
    let edited = snapshot(&draft);
    let mut expected = parsed;
    expected["revision"] = json!(REV + 2);
    expected["body"][0]["inputs"]["amount"]["value"]["value"] = json!(0);
    assert_eq!(
        serde_json::from_slice::<Value>(&edited.0).unwrap(),
        expected
    );
    assert_eq!(edited.3, 2);

    // Only the synthetic workflow is saved. No action value is read or run.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("date-add.lwflow");
    draft.save_as(&path).unwrap();
    let OpenedWorkflow::Editable(reopen) = open(&path).unwrap() else {
        panic!("synthetic workflow must reopen as editable");
    };
    assert_eq!(reopen.to_bytes().unwrap(), edited.0);
    assert_eq!(reopen.editor().undo_depth(), 0);

    draft.dispatch(Command::Undo).unwrap();
    let before_edit: Value = serde_json::from_slice(&inserted.0).unwrap();
    let undone: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    assert_eq!(undone["body"], before_edit["body"]);
    assert_eq!(draft.editor().history_state(), inserted.2);
    draft.dispatch(Command::Undo).unwrap();
    let before_insert: Value = serde_json::from_slice(&empty.0).unwrap();
    let undone: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    assert_eq!(undone["body"], before_insert["body"]);
    assert_eq!(undone["variables"], before_insert["variables"]);
    assert_eq!(draft.editor().history_state(), empty.2);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn date_add_defers_only_value_dependent_checks_for_exact_date_workflow_input() {
    for amount in [
        i64::MIN,
        -9_007_199_254_740_993,
        0,
        9_007_199_254_740_993,
        i64::MAX,
    ] {
        let mut draft = draft();
        apply_insert(
            &mut draft,
            bindings(Input::Variable(id("date_b")), amount, "date_out"),
        )
        .unwrap();
        let wire = draft.to_bytes().unwrap();
        let parsed: Value = serde_json::from_slice(&wire).unwrap();
        assert_eq!(
            parsed["body"][0]["inputs"]["value"],
            json!({"kind":"variable","id":"date_b"})
        );
        assert_eq!(
            parsed["body"][0]["inputs"]["amount"]["value"]["value"].as_i64(),
            Some(amount)
        );
        assert_eq!(
            parsed["body"][0]["inputs"]["amount"]["value"]["value"].to_string(),
            amount.to_string()
        );
        assert_eq!(parsed["body"][0]["outputs"]["date"], "date_out");
        assert_eq!(reopened(&wire).to_bytes().unwrap(), wire);
    }
    for (source, output, expected) in [
        ("date_local", "date_out", EditError::InvalidScope),
        ("date_out", "date_local", EditError::InvalidScope),
        ("retired", "date_out", EditError::InvalidScope),
        ("text_input", "date_out", EditError::InvalidBinding),
        ("date_a", "date_b", EditError::InvalidScope),
        ("date_a", "text_out", EditError::InvalidBinding),
    ] {
        let mut draft = draft();
        let before = snapshot(&draft);
        assert_eq!(
            apply_insert(&mut draft, bindings(Input::Variable(id(source)), 0, output)),
            Err(expected),
            "{source} -> {output}"
        );
        assert_eq!(snapshot(&draft), before);
    }
}

#[test]
fn date_add_rejects_wrong_type_unit_or_destination_before_mutation() {
    let mut draft = draft();
    let before = snapshot(&draft);
    let canonical = bindings(Input::Date(date("2024-02-29")), 1, "date_out");
    for unit in [
        "days",
        "DAY",
        "month",
        "business_day",
        "",
        " day",
        "day ",
        "ngày",
    ] {
        let mut proposed = canonical.clone();
        proposed
            .inputs
            .insert("unit".into(), Input::Text(unit.into()));
        assert_eq!(
            apply_insert(&mut draft, proposed),
            Err(EditError::InvalidBinding)
        );
        assert_eq!(snapshot(&draft), before);
    }
    for (key, wrong) in [
        ("amount", Input::Text("-3".into())),
        ("amount", Input::Boolean(true)),
        ("amount", Input::Variable(id("date_a"))),
        ("unit", Input::Variable(id("text_input"))),
        ("value", Input::Integer(0)),
    ] {
        let mut proposed = canonical.clone();
        proposed.inputs.insert(key.into(), wrong);
        assert_eq!(
            apply_insert(&mut draft, proposed),
            Err(EditError::InvalidBinding)
        );
        assert_eq!(snapshot(&draft), before);
    }
    for key in ["value", "amount", "unit"] {
        let mut proposed = canonical.clone();
        proposed.inputs.remove(key);
        assert_eq!(
            apply_insert(&mut draft, proposed),
            Err(EditError::InvalidBinding)
        );
        assert_eq!(snapshot(&draft), before);
    }

    let prospective = variable("prospective", Scalar::Date, Scope::Local);
    let meant_for_new_local = Action::catalog(
        ACTION,
        1,
        bindings(Input::Date(date("2024-02-29")), 1, "prospective"),
    )
    .unwrap();
    own_result::is_made_in_one_edit(
        &draft,
        Command::InsertActionWithLocals {
            slot: slot(),
            node_id: id("step"),
            action: meant_for_new_local,
            variables: vec![Variable {
                name: "New result".into(),
                ..prospective
            }],
        },
    );
    assert_eq!(snapshot(&draft), before);
}

#[test]
fn date_add_rejects_non_i64_wire_and_noncanonical_unit_without_rewriting_import() {
    let mut draft = draft();
    apply_insert(
        &mut draft,
        bindings(Input::Date(date("2024-02-29")), 1, "date_out"),
    )
    .unwrap();
    let wire: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    let assert_not_editable = |candidate: Value| {
        let original = serde_json::to_vec(&candidate).unwrap();
        match decode(&original) {
            Ok(OpenedWorkflow::ReadOnly(view)) => assert_eq!(view.original_bytes(), original),
            Err(_) => {} // malformed v1 may be rejected rather than presented read-only
            Ok(OpenedWorkflow::Editable(_)) => panic!("invalid Date Add wire became editable"),
        }
    };
    for invalid in [
        "1.0",
        "1e0",
        "\"1\"",
        "true",
        "null",
        "9223372036854775808",
        "-9223372036854775809",
    ] {
        let mut altered = wire.clone();
        altered["body"][0]["inputs"]["amount"]["value"]["value"] =
            serde_json::from_str(invalid).unwrap();
        assert_not_editable(altered);
    }
    let mut strange_tag = wire.clone();
    strange_tag["body"][0]["inputs"]["amount"]["value"]["type"] = json!("Number");
    assert_not_editable(strange_tag);
    let mut strange_unit = wire.clone();
    strange_unit["body"][0]["inputs"]["unit"]["value"]["value"] = json!("DAY");
    assert_not_editable(strange_unit);
    let mut invalid_date = wire.clone();
    invalid_date["body"][0]["inputs"]["value"]["value"]["value"] = json!("1900-02-29");
    assert_not_editable(invalid_date);
}

#[test]
fn date_add_validates_final_saved_pair_and_refuses_out_of_domain_without_partial_write() {
    let mut draft = draft();
    let empty = snapshot(&draft);
    for (when, amount) in [
        ("0001-01-01", -1),
        ("9999-12-31", 1),
        ("2000-02-29", i64::MAX),
    ] {
        assert_eq!(
            apply_insert(
                &mut draft,
                bindings(Input::Date(date(when)), amount, "date_out")
            ),
            Err(EditError::InvalidBinding)
        );
        assert_eq!(snapshot(&draft), empty);
    }
    apply_insert(
        &mut draft,
        bindings(Input::Date(date("9999-12-30")), 1, "date_out"),
    )
    .unwrap();
    let before = snapshot(&draft);
    let revision = REV + 1;
    for bad in [
        input(revision, "value", Some(Input::Date(date("9999-12-31")))),
        input(revision, "amount", Some(Input::Integer(2))),
        input(revision, "unit", Some(Input::Text("week".into()))),
        input(revision, "unit", None),
        input(revision, "date", Some(Input::Date(date("2024-03-01")))),
    ] {
        assert_eq!(draft.dispatch(bad), Err(EditError::InvalidBinding));
        assert_eq!(snapshot(&draft), before);
    }
    let forbidden_dest = field(
        revision,
        Change::Output {
            key: "date".into(),
            value: Some(id("date_a")),
        },
    );
    assert_eq!(draft.dispatch(forbidden_dest), Err(EditError::InvalidScope));
    assert_eq!(snapshot(&draft), before);
    assert_eq!(
        draft.dispatch(input(REV, "amount", Some(Input::Integer(0)))),
        Err(EditError::StaleRevision {
            expected: REV,
            actual: revision
        })
    );
    assert_eq!(snapshot(&draft), before);

    // Changing only value was invalid with amount=1. The final pair is legal:
    // the one whole-action edit must validate the pair, not an intermediate.
    let Action::Catalog(final_pair) = Action::catalog(
        ACTION,
        1,
        bindings(Input::Date(date("9999-12-31")), 0, "date_out"),
    )
    .unwrap() else {
        panic!("canonical date.add")
    };
    draft
        .dispatch(set(revision, Binding::Catalog(final_pair)))
        .unwrap();
    let after = snapshot(&draft);
    let mut expected: Value = serde_json::from_slice(&before.0).unwrap();
    expected["revision"] = json!(revision + 1);
    expected["body"][0]["inputs"]["value"]["value"]["value"] = json!("9999-12-31");
    expected["body"][0]["inputs"]["amount"]["value"]["value"] = json!(0);
    assert_eq!(serde_json::from_slice::<Value>(&after.0).unwrap(), expected);
    assert_eq!(after.3, before.3 + 1);
    draft.dispatch(Command::Undo).unwrap();
    let original: Value = serde_json::from_slice(&before.0).unwrap();
    let undone: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    assert_eq!(undone["body"], original["body"]);
    assert_eq!(draft.editor().history_state(), before.2);
    assert_eq!(draft.editor().undo_depth(), before.3);
}

#[test]
fn date_add_saved_i64_preserves_draft_and_undo_on_actual_compact_wire_overflow() {
    let mut small = draft();
    apply_insert(
        &mut small,
        bindings(Input::Variable(id("date_a")), 0, "date_out"),
    )
    .unwrap();
    let mut fixture: Value = serde_json::from_slice(&small.to_bytes().unwrap()).unwrap();
    fixture["name"] = json!("");
    let compact_frame = serde_json::to_vec(&fixture).unwrap().len();
    fixture["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - compact_frame - 2));
    let mut dense = reopened(&serde_json::to_vec(&fixture).unwrap());
    let before = snapshot(&dense);
    assert_eq!(before.0.len(), MAX_WORKFLOW_BYTES - 1);
    fixture["revision"] = json!(REV + 2);
    fixture["body"][0]["inputs"]["amount"]["value"]["value"] = json!(i64::MIN);
    assert!(serde_json::to_vec(&fixture).unwrap().len() > MAX_WORKFLOW_BYTES);

    let command = input(REV + 1, "amount", Some(Input::Integer(i64::MIN)));
    let mut bare = EditorSession::new(dense.editor().document().clone());
    bare.dispatch(command.clone()).unwrap();
    assert_eq!(bare.undo_depth(), 1);
    assert_eq!(
        dense.dispatch_with_diagnostic(command),
        Err(DraftEditError::WireTooLarge)
    );
    assert_eq!(snapshot(&dense), before);
    dense
        .dispatch(input(REV + 1, "amount", Some(Input::Integer(1))))
        .unwrap();
    assert_eq!(dense.editor().undo_depth(), 1);
    assert_eq!(dense.editor().document().revision(), REV + 2);
    let saved: Value = serde_json::from_slice(&dense.to_bytes().unwrap()).unwrap();
    assert_eq!(
        saved["body"][0]["inputs"]["amount"]["value"]["value"],
        json!(1)
    );
}
