use lensweft_catalog::{availability, resolve, Availability, Choices, Kind, MonthBoundary};
use lensweft_editor::{
    workflow::{decode, open, OpenedWorkflow, WorkflowDraft},
    Action, Binding, Bindings, Change, Command, Date, EditorSession, Id, Input, InsertionSlot,
    Scalar, Scope, Variable, WorkflowDocument,
};
use lensweft_runtime::{
    portable_date::{execute, Error, Request},
    simulation::{Plan, Problem},
    Bound,
};
use lensweft_wait::{Deadline, StopSignal, WaitControl, WaitError};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::Duration;

fn id(label: &str) -> Id {
    Id::new(label).unwrap()
}

fn date(value: &str) -> Date {
    Date::from_wire(value).unwrap()
}

fn draft(value: &str, which: MonthBoundary) -> WorkflowDraft {
    let mut draft = WorkflowDraft::new(
        "Calendar",
        EditorSession::new(WorkflowDocument::new(id("draft"), 0, vec![]).unwrap()),
    );
    draft
        .dispatch(Command::InsertActionWithLocal {
            slot: InsertionSlot {
                workflow: id("draft"),
                revision: 0,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: id("boundary"),
            action: Action::catalog(
                "date.boundary",
                1,
                Bindings {
                    inputs: [
                        ("value".into(), Input::Date(date(value))),
                        ("which".into(), Input::Text(which.wire().into())),
                    ]
                    .into(),
                    outputs: [("date".into(), id("result"))].into(),
                },
            )
            .unwrap(),
            variable: Variable {
                id: id("result"),
                name: "Calendar boundary".into(),
                ty: Scalar::Date,
                scope: Scope::Local,
            },
        })
        .unwrap();
    draft
}

fn deadline() -> Deadline {
    Deadline::after(Duration::from_secs(5)).unwrap()
}

fn request<'a>(bytes: &'a [u8], control: &'a WaitControl, deadline: Deadline) -> Request<'a> {
    Request {
        workflow: bytes,
        revision_hash: Sha256::digest(bytes).into(),
        control,
        deadline,
    }
}

fn run(bytes: &[u8]) -> Bound<Date> {
    let signal = StopSignal::default();
    let mut slot = None;
    execute(request(bytes, &signal.control(), deadline()), &mut slot).unwrap();
    slot.unwrap()
}

#[test]
fn exact_catalog_choice_and_gregorian_years() {
    let Kind::Action(action) = &resolve("date.boundary", Some(1)).unwrap().kind else {
        panic!("action descriptor");
    };
    let choice = action.fields.iter().find(|f| f.key == "which").unwrap();
    assert!(choice.required);
    assert_eq!(
        choice.choices,
        Choices::Known(&["start_of_month", "end_of_month"])
    );
    assert_eq!(
        availability("date.boundary", Some(1)),
        Availability::Unsupported
    );
    for (value, last) in [
        ("0001-01-03", "0001-01-31"),
        ("1900-02-17", "1900-02-28"),
        ("2000-02-10", "2000-02-29"),
        ("2023-02-10", "2023-02-28"),
        ("2024-02-29", "2024-02-29"),
        ("2025-04-10", "2025-04-30"),
        ("9999-12-23", "9999-12-31"),
    ] {
        let output = run(&draft(value, MonthBoundary::End).to_bytes().unwrap());
        assert_eq!(output.value.to_string(), last);
        assert_eq!(output.node_id, id("boundary"));
        assert_eq!(output.destination, id("result"));
    }
}

#[test]
fn editor_save_reopen_rebind_and_undo_drive_actual_portable_preview() {
    let root = tempfile::tempdir().unwrap();
    let a = root.path().join("start.lwflow");
    let b = root.path().join("end.lwflow");
    let restored = root.path().join("restored.lwflow");
    let mut draft = draft("2000-02-20", MonthBoundary::Start);
    draft.save_as(&a).unwrap();
    let a_bytes = std::fs::read(&a).unwrap();
    let OpenedWorkflow::Editable(mut draft) = open(&a).unwrap() else {
        panic!("first save not editable");
    };
    assert_eq!(run(&a_bytes).value, date("2000-02-01"));
    assert!(matches!(
        Plan::validate(draft.editor().document(), &[]),
        Err(Problem::Unsupported(_, "date.boundary"))
    ));

    draft
        .dispatch(Command::SetBinding {
            workflow: id("draft"),
            revision: 1,
            node_id: id("boundary"),
            binding: Binding::Field {
                action: "date.boundary".into(),
                version: 1,
                change: Change::Input {
                    key: "which".into(),
                    value: Some(Input::Text(MonthBoundary::End.wire().into())),
                },
            },
        })
        .unwrap();
    assert_eq!(draft.editor().undo_depth(), 1);
    draft.save_as(&b).unwrap();
    let b_bytes = std::fs::read(&b).unwrap();
    let OpenedWorkflow::Editable(check) = open(&b).unwrap() else {
        panic!("changed save not editable");
    };
    assert_eq!(check.editor().document(), draft.editor().document());
    let wire: Value = serde_json::from_slice(&b_bytes).unwrap();
    assert_eq!(wire["variables"][0]["type"], json!("Date"));
    assert_eq!(
        wire["body"][0]["inputs"],
        json!({
            "value":{"kind":"literal","value":{"type":"Date","value":"2000-02-20"}},
            "which":{"kind":"literal","value":{"type":"Text","value":"end_of_month"}}
        })
    );
    assert_eq!(run(&b_bytes).value, date("2000-02-29"));
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().undo_depth(), 0);
    draft.save_as(&restored).unwrap();
    let undo_bytes = std::fs::read(&restored).unwrap();
    let mut expected: Value = serde_json::from_slice(&a_bytes).unwrap();
    expected["revision"] = json!(3);
    assert_eq!(
        serde_json::from_slice::<Value>(&undo_bytes).unwrap(),
        expected
    );
    assert_eq!(run(&undo_bytes).value, date("2000-02-01"));
    assert_eq!(std::fs::read(a).unwrap(), a_bytes);
    assert_eq!(std::fs::read(b).unwrap(), b_bytes);
}

#[test]
fn invalid_tokens_dates_and_unsupported_bindings_stay_lossless() {
    let bytes = draft("2000-02-20", MonthBoundary::End).to_bytes().unwrap();
    let base: Value = serde_json::from_slice(&bytes).unwrap();
    let mut bad = vec![];
    for token in [
        "",
        "start",
        "End_Of_Month",
        "end_of_month ",
        " end_of_month",
        "cuối tháng",
        "end-of-month",
    ] {
        let mut wire = base.clone();
        wire["body"][0]["inputs"]["which"]["value"]["value"] = json!(token);
        bad.push(wire);
    }
    for invalid in [
        "1900-02-29",
        "2000-04-31",
        "2024-02-00",
        "2024-13-01",
        "0000-01-01",
        "2024-2-01",
        "2024-02-01Z",
        "2024-02-01T00:00:00Z",
        " 2024-02-01",
        "٢٠٢٤-02-01",
    ] {
        let mut wire = base.clone();
        wire["body"][0]["inputs"]["value"]["value"]["value"] = json!(invalid);
        bad.push(wire);
    }
    let mut missing = base.clone();
    missing["body"][0]["inputs"]
        .as_object_mut()
        .unwrap()
        .remove("which");
    bad.push(missing);
    let mut wrong_output = base.clone();
    wrong_output["variables"][0]["type"] = json!("Text");
    bad.push(wrong_output);
    let mut wrong_tag = base.clone();
    wrong_tag["body"][0]["inputs"]["value"]["value"]["type"] = json!("Text");
    bad.push(wrong_tag);
    let mut wrong_mode = base;
    wrong_mode["body"][0]["inputs"]["which"] = json!({"kind":"variable", "id":"result"});
    bad.push(wrong_mode);

    let stop = StopSignal::default();
    for wire in bad {
        let bytes = serde_json::to_vec_pretty(&wire).unwrap();
        let OpenedWorkflow::ReadOnly(original) = decode(&bytes).unwrap() else {
            panic!("unexpected coercion or fallback");
        };
        assert_eq!(original.original_bytes(), bytes);
        let mut slot = None;
        assert_eq!(
            execute(request(&bytes, &stop.control(), deadline()), &mut slot),
            Err(Error::InvalidBinding)
        );
        assert!(slot.is_none());
    }
}

#[test]
fn pinned_process_refuses_stale_occupied_unsupported_and_stopped_requests() {
    let bytes = draft("2024-02-10", MonthBoundary::End).to_bytes().unwrap();
    let stop = StopSignal::default();
    let control = stop.control();
    let mut slot = None;
    let mut req = request(&bytes, &control, deadline());
    req.revision_hash = [0; 32];
    assert_eq!(execute(req, &mut slot), Err(Error::StaleRevision));
    assert!(slot.is_none());

    let extra = serde_json::from_slice::<Value>(&bytes).unwrap();
    let mut extra = extra;
    let mut more = extra["body"][0].clone();
    more["id"] = json!("extra");
    extra["body"].as_array_mut().unwrap().push(more);
    let extra = serde_json::to_vec(&extra).unwrap();
    assert_eq!(
        execute(request(&extra, &control, deadline()), &mut slot),
        Err(Error::Unsupported)
    );
    assert!(slot.is_none());

    let oversized = vec![0; lensweft_editor::workflow::MAX_WORKFLOW_BYTES + 1];
    assert_eq!(
        execute(request(&oversized, &control, deadline()), &mut slot),
        Err(Error::TooLarge)
    );
    assert!(slot.is_none());

    let mut occupied = Some(run(&bytes));
    assert_eq!(
        execute(request(&bytes, &control, deadline()), &mut occupied),
        Err(Error::Occupied)
    );
    assert_eq!(occupied.unwrap().value, date("2024-02-29"));
    control.cancel();
    assert_eq!(
        execute(request(&bytes, &control, deadline()), &mut slot),
        Err(Error::Wait(WaitError::Cancelled))
    );
    assert!(slot.is_none());
    stop.stop();
    assert_eq!(
        execute(request(&bytes, &control, deadline()), &mut slot),
        Err(Error::Wait(WaitError::Stopped))
    );
    assert!(slot.is_none());

    let live = StopSignal::default().control();
    let expires = Deadline::after(Duration::from_millis(1)).unwrap();
    std::thread::sleep(expires.remaining());
    assert_eq!(
        execute(request(&bytes, &live, expires), &mut slot),
        Err(Error::Wait(WaitError::TimedOut))
    );
    assert!(slot.is_none());
}
