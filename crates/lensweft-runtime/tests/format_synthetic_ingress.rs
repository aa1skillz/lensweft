//! Scoped synthetic Format input tested on a real authored immutable wire.
//! Admission/pending pure evaluation only, not a coordinator execution grant.
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Bindings, Command, EditorSession, Id, Input, InsertionSlot, Scalar, Scope, Variable,
    WorkflowDocument,
};
use lensweft_runtime::{
    portable_format::synthetic_ingress::{
        admit_synthetic_format_input, FormatCapture, FormatVisitKey, SyntheticField,
        SyntheticRecordOffer,
    },
    portable_text::{Error, MAX_TEXT_BYTES},
    runtime_v1::{run, Failure, Request, Terminal, Value},
};
use lensweft_wait::{Deadline, StopSignal, WaitError};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

fn id(raw: &str) -> Id {
    Id::new(raw).unwrap()
}
fn var(key: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(key),
        name: "Same caption".into(),
        ty,
        scope,
    }
}
fn format(template: Input, record: &str, out: &str) -> Action {
    Action::catalog(
        "text.format",
        1,
        Bindings {
            inputs: [
                ("template".into(), template),
                ("values".into(), Input::Variable(id(record))),
            ]
            .into(),
            outputs: [("text".into(), id(out))].into(),
        },
    )
    .unwrap()
}
fn fixture() -> WorkflowDraft {
    let mut draft = WorkflowDraft::new(
        "Scoped Format fixture",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("format_flow"),
                7,
                vec![],
                vec![
                    var("record", Scalar::Record, Scope::Input),
                    var("other_record", Scalar::Record, Scope::Input),
                    var("template", Scalar::Text, Scope::Input),
                    var("result", Scalar::Text, Scope::Output),
                    var("second", Scalar::Text, Scope::Output),
                    var("trimmed", Scalar::Text, Scope::Output),
                ],
            )
            .unwrap(),
        ),
    );
    let steps = [
        (
            "format_a",
            None,
            format(Input::Text("{{{Tên}}} {key}".into()), "record", "result"),
        ),
        (
            "format_b",
            Some("format_a"),
            format(Input::Variable(id("template")), "record", "second"),
        ),
        (
            "trim",
            Some("format_b"),
            Action::catalog(
                "text.trim",
                1,
                Bindings {
                    inputs: [("text".into(), Input::Text(" x ".into()))].into(),
                    outputs: [("text".into(), id("trimmed"))].into(),
                },
            )
            .unwrap(),
        ),
    ];
    for (node, left, action) in steps {
        let doc = draft.editor().document();
        draft
            .dispatch(Command::InsertAction {
                slot: InsertionSlot {
                    workflow: doc.id().clone(),
                    revision: doc.revision(),
                    scope: vec![],
                    left: left.map(id),
                    right: None,
                },
                node_id: id(node),
                action,
            })
            .unwrap();
    }
    draft
}
fn capture<'a>(
    draft: &'a WorkflowDraft,
    wire: &'a [u8],
    consumer: &'a Id,
    input: &'a Id,
    generation: u64,
) -> FormatCapture<'a> {
    FormatCapture {
        key: FormatVisitKey {
            workflow_id: draft.editor().document().id(),
            revision: draft.editor().document().revision(),
            revision_hash: Sha256::digest(wire).into(),
            generation,
            consumer,
            input,
        },
        workflow: wire,
    }
}
#[test]
fn exact_input_and_consumer_admission_returns_pending_text_without_mutating_workflow() {
    let draft = fixture();
    let wire = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("authored wire")
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    let node = id("format_a");
    let node_b = id("format_b");
    let source = id("record");
    let visit = capture(&reopened, &wire, &node, &source, 7);
    let second = capture(&reopened, &wire, &node_b, &source, 7);
    let t = Value::Text("Đơn".into());
    let k = Value::Text(" 007 ".into());
    let fields = [
        SyntheticField {
            key: "Tên",
            value: &t,
        },
        SyntheticField {
            key: "key",
            value: &k,
        },
    ];
    let proof = admit_synthetic_format_input(
        &visit,
        &SyntheticRecordOffer {
            key: visit.key,
            fields: &fields,
        },
        || Ok(()),
    )
    .unwrap();
    assert_eq!(
        proof.payload_bytes(),
        "Tên".len() + "Đơn".len() + "key".len() + " 007 ".len()
    );
    let pending = proof
        .evaluate(
            &visit,
            |_| panic!("literal template must not read a provider"),
            || Ok(()),
        )
        .unwrap();
    assert_eq!(
        (pending.destination, pending.text),
        (id("result"), "{Đơn}  007 ".into())
    );
    // Another exact consumer needs its own separate explicit admission.
    assert!(matches!(
        admit_synthetic_format_input(
            &second,
            &SyntheticRecordOffer {
                key: visit.key,
                fields: &fields
            },
            || Ok(())
        ),
        Err(Error::StaleRevision)
    ));
    let second_proof = admit_synthetic_format_input(
        &second,
        &SyntheticRecordOffer {
            key: second.key,
            fields: &fields,
        },
        || Ok(()),
    )
    .unwrap();
    let pending = second_proof
        .evaluate(
            &second,
            |source| {
                assert_eq!(source, &id("template"));
                Ok("{Tên}/{key}")
            },
            || Ok(()),
        )
        .unwrap();
    assert_eq!(
        (pending.destination, pending.text),
        (id("second"), "Đơn/ 007 ".into())
    );
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    assert_eq!(draft.to_bytes().unwrap(), wire);
    assert_eq!(draft.editor().history_state(), history);
}
#[test]
fn stale_visit_or_wrong_actual_declaration_is_refused_before_value_access() {
    let draft = fixture();
    let wire = draft.to_bytes().unwrap();
    let node = id("format_a");
    let node_b = id("format_b");
    let other = id("other_record");
    let source = id("record");
    let trim = id("trim");
    let other_workflow = id("wrong");
    let visit = capture(&draft, &wire, &node, &source, 7);
    let t = Value::Text("x".into());
    let fields = [SyntheticField {
        key: "Tên",
        value: &t,
    }];
    for stale in [
        FormatVisitKey {
            workflow_id: &other_workflow,
            ..visit.key
        },
        FormatVisitKey {
            revision: visit.key.revision + 1,
            ..visit.key
        },
        FormatVisitKey {
            revision_hash: [7; 32],
            ..visit.key
        },
        FormatVisitKey {
            generation: 8,
            ..visit.key
        },
        FormatVisitKey {
            consumer: &node_b,
            ..visit.key
        },
        FormatVisitKey {
            input: &other,
            ..visit.key
        },
    ] {
        assert!(matches!(
            admit_synthetic_format_input(
                &visit,
                &SyntheticRecordOffer {
                    key: stale,
                    fields: &fields
                },
                || Ok(())
            ),
            Err(Error::StaleRevision)
        ));
        let proof = admit_synthetic_format_input(
            &visit,
            &SyntheticRecordOffer {
                key: visit.key,
                fields: &fields,
            },
            || Ok(()),
        )
        .unwrap();
        let current = FormatCapture {
            key: stale,
            workflow: &wire,
        };
        assert!(matches!(
            proof.evaluate(&current, |_| panic!("must not resolve"), || Ok(())),
            Err(Error::StaleRevision)
        ));
    }
    let wrong = capture(&draft, &wire, &node, &other, 7);
    assert!(matches!(
        admit_synthetic_format_input(
            &wrong,
            &SyntheticRecordOffer {
                key: wrong.key,
                fields: &fields
            },
            || Ok(())
        ),
        Err(Error::InvalidBinding)
    ));
    let wrong = capture(&draft, &wire, &trim, &source, 7);
    assert!(matches!(
        admit_synthetic_format_input(
            &wrong,
            &SyntheticRecordOffer {
                key: wrong.key,
                fields: &fields
            },
            || Ok(())
        ),
        Err(Error::Unsupported)
    ));
    let mut changed_wire = wire.clone();
    changed_wire.push(b' ');
    let wrong = FormatCapture {
        key: visit.key,
        workflow: &changed_wire,
    };
    assert!(matches!(
        admit_synthetic_format_input(
            &wrong,
            &SyntheticRecordOffer {
                key: wrong.key,
                fields: &fields
            },
            || Ok(())
        ),
        Err(Error::StaleRevision)
    ));
}
#[test]
fn strict_record_payload_duplicate_non_text_and_canceled_evaluation_fail_closed() {
    let draft = fixture();
    let wire = draft.to_bytes().unwrap();
    let node = id("format_b");
    let source = id("record");
    let visit = capture(&draft, &wire, &node, &source, 7);
    let text = Value::Text("é".into());
    // The canonical coordinator currently exposes Text and Boolean only.
    // Exercise its sole non-Text variant without importing another Value ABI.
    let boolean = Value::Boolean(false);
    {
        let value = &boolean;
        let fields = [SyntheticField { key: "x", value }];
        assert!(matches!(
            admit_synthetic_format_input(
                &visit,
                &SyntheticRecordOffer {
                    key: visit.key,
                    fields: &fields
                },
                || Ok(())
            ),
            Err(Error::InvalidBinding)
        ));
    }
    let duplicates = [
        SyntheticField {
            key: "x",
            value: &text,
        },
        SyntheticField {
            key: "x",
            value: &text,
        },
    ];
    assert!(matches!(
        admit_synthetic_format_input(
            &visit,
            &SyntheticRecordOffer {
                key: visit.key,
                fields: &duplicates
            },
            || Ok(())
        ),
        Err(Error::InvalidBinding)
    ));
    let over = Value::Text("x".repeat(MAX_TEXT_BYTES));
    let fields = [SyntheticField {
        key: "x",
        value: &over,
    }];
    assert!(matches!(
        admit_synthetic_format_input(
            &visit,
            &SyntheticRecordOffer {
                key: visit.key,
                fields: &fields
            },
            || Ok(())
        ),
        Err(Error::TooLarge)
    ));
    let full = Value::Text("x".repeat(MAX_TEXT_BYTES - 1));
    let exact = [SyntheticField {
        key: "x",
        value: &full,
    }];
    let proof = admit_synthetic_format_input(
        &visit,
        &SyntheticRecordOffer {
            key: visit.key,
            fields: &exact,
        },
        || Ok(()),
    )
    .unwrap();
    assert_eq!(proof.payload_bytes(), MAX_TEXT_BYTES);
    assert!(matches!(
        proof.evaluate(&visit, |_| Ok("{x}{x}"), || Ok(())),
        Err(Error::TooLarge)
    ));
    let proof = admit_synthetic_format_input(
        &visit,
        &SyntheticRecordOffer {
            key: visit.key,
            fields: &exact,
        },
        || Ok(()),
    )
    .unwrap();
    assert!(matches!(
        proof.evaluate(
            &visit,
            |_| panic!("cancel before template"),
            || Err(Error::Wait(WaitError::Stopped))
        ),
        Err(Error::Wait(WaitError::Stopped))
    ));
    assert!(matches!(
        admit_synthetic_format_input(
            &visit,
            &SyntheticRecordOffer {
                key: visit.key,
                fields: &exact
            },
            || Err(Error::Wait(WaitError::TimedOut))
        ),
        Err(Error::Wait(WaitError::TimedOut))
    ));
}
#[test]
fn generic_coordinator_has_no_record_ingress_added_by_scoped_synthetic_provider() {
    let draft = fixture();
    let wire = draft.to_bytes().unwrap();
    let control = StopSignal::default().control();
    let inputs = HashMap::from([(id("record"), Value::Text("not a Record".into()))]);
    let report = run(Request {
        workflow: &wire,
        workflow_id: draft.editor().document().id(),
        revision: draft.editor().document().revision(),
        revision_hash: Sha256::digest(&wire).into(),
        generation: 7,
        inputs: &inputs,
        control: &control,
        deadline: Deadline::after(Duration::from_secs(1)).unwrap(),
    });
    assert_eq!(report.terminal, Terminal::Rejected(Failure::InvalidBinding));
    assert!(report.outputs.is_empty());
}

#[test]
fn canonical_legacy_if_structure_resolves_exact_consumer_but_never_another_visit() {
    use lensweft_editor::{Branch, BranchStep};
    let mut draft = WorkflowDraft::new(
        "Legacy If Format shape only",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("legacy_if_format"),
                1,
                vec![],
                vec![
                    var("record", Scalar::Record, Scope::Input),
                    var("yes", Scalar::Text, Scope::Output),
                    var("no", Scalar::Text, Scope::Output),
                ],
            )
            .unwrap(),
        ),
    );
    let slot = |d: &WorkflowDraft, scope| InsertionSlot {
        workflow: d.editor().document().id().clone(),
        revision: d.editor().document().revision(),
        scope,
        left: None,
        right: None,
    };
    let root = slot(&draft, vec![]);
    draft
        .dispatch(Command::InsertIf {
            slot: root,
            node_id: id("condition"),
            condition: true,
        })
        .unwrap();
    for (branch, consumer, dest) in [
        (Branch::Then, "yes_node", "yes"),
        (Branch::Else, "no_node", "no"),
    ] {
        let target = slot(
            &draft,
            vec![BranchStep {
                parent: id("condition"),
                branch,
            }],
        );
        draft
            .dispatch(Command::InsertAction {
                slot: target,
                node_id: id(consumer),
                action: format(Input::Text("{key}".into()), "record", dest),
            })
            .unwrap();
    }
    let wire = draft.to_bytes().unwrap();
    let undo = draft.editor().undo_depth();
    let source = id("record");
    let yes = id("yes_node");
    let no = id("no_node");
    let first = capture(&draft, &wire, &yes, &source, 9);
    let other = capture(&draft, &wire, &no, &source, 9);
    let text = Value::Text("sample".into());
    let fields = [SyntheticField {
        key: "key",
        value: &text,
    }];
    let offer = SyntheticRecordOffer {
        key: first.key,
        fields: &fields,
    };
    let shape = admit_synthetic_format_input(&first, &offer, || Ok(())).unwrap();
    // This is shape correlation only. The real owning coordinator still
    // authorizes active control flow and cannot reuse this token for another arm.
    assert!(matches!(
        shape.evaluate(&other, |_| panic!("wrong visit"), || Ok(())),
        Err(Error::StaleRevision)
    ));
    let result = admit_synthetic_format_input(&first, &offer, || Ok(()))
        .unwrap()
        .evaluate(&first, |_| panic!("literal"), || Ok(()))
        .unwrap();
    assert_eq!(result.destination, id("yes"));
    assert_eq!(result.text, "sample");
    assert_eq!(draft.to_bytes().unwrap(), wire);
    assert_eq!(draft.editor().undo_depth(), undo);
}

#[test]
fn runtime_v1_admits_regex_but_refuses_a_host_record_binding() {
    use lensweft_runtime::runtime_v1::run_observed;
    use std::sync::mpsc::{sync_channel, TryRecvError};

    let regex = Action::catalog(
        "text.regex",
        1,
        Bindings {
            inputs: [
                ("text".into(), Input::Text(" abc ".into())),
                ("pattern".into(), Input::Text("abc".into())),
            ]
            .into(),
            outputs: [("matches".into(), id("result"))].into(),
        },
    )
    .unwrap();
    for (action, output_type, input) in [
        (
            format(Input::Text("{key}".into()), "record", "result"),
            Scalar::Text,
            Some(var("record", Scalar::Record, Scope::Input)),
        ),
        (regex, Scalar::List, None),
    ] {
        let mut vars = vec![
            var("warm", Scalar::Text, Scope::Output),
            var("result", output_type, Scope::Output),
        ];
        vars.extend(input);
        let document =
            WorkflowDocument::with_variables(id("pure_profiles"), 7, vec![], vars).unwrap();
        let mut draft = WorkflowDraft::new("Pure profiles", EditorSession::new(document));
        let earlier = Action::catalog(
            "text.trim",
            1,
            Bindings {
                inputs: [("text".into(), Input::Text(" earlier ".into()))].into(),
                outputs: [("text".into(), id("warm"))].into(),
            },
        )
        .unwrap();
        for (node, left, action) in [
            ("earlier", None, earlier),
            ("candidate", Some("earlier"), action),
        ] {
            let document = draft.editor().document();
            draft
                .dispatch(Command::InsertAction {
                    slot: InsertionSlot {
                        workflow: document.id().clone(),
                        revision: document.revision(),
                        scope: vec![],
                        left: left.map(id),
                        right: None,
                    },
                    node_id: id(node),
                    action,
                })
                .unwrap();
        }

        let wire = draft.to_bytes().unwrap();
        let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
            panic!("expected valid authored workflow, not a decode refusal");
        };
        assert_eq!(reopened.to_bytes().unwrap(), wire);
        let undo = draft.editor().undo_depth();
        let document = draft.editor().document();
        let control = StopSignal::default().control();
        let (tx, rx) = sync_channel(8);
        let report = run_observed(
            Request {
                workflow: &wire,
                workflow_id: document.id(),
                revision: document.revision(),
                revision_hash: Sha256::digest(&wire).into(),
                generation: 9,
                inputs: &HashMap::new(),
                control: &control,
                deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
            },
            &tx,
        );

        if output_type == Scalar::List {
            assert_eq!(report.terminal, Terminal::Succeeded);
            assert_eq!(report.rejected_node, None);
            assert_eq!(report.events.len(), 4);
            assert_eq!(rx.try_iter().count(), 4);
            assert!(
                matches!(report.outputs.as_slice(),[(warm,Value::Text(t)),(result,Value::ListText(parts))] if warm==&id("warm") && t=="earlier" && result==&id("result") && parts==&["abc"])
            );
        } else {
            assert_eq!(report.terminal, Terminal::Rejected(Failure::InvalidBinding));
            assert_eq!(report.rejected_node, Some(id("candidate")));
            let lensweft_editor::Node::Action { action, .. } = &document.body()[1] else {
                panic!("expected the Format step");
            };
            assert_eq!(
                lensweft_runtime::runtime_v1::refused_option(document, action),
                Some("values")
            );
            assert!(report.events.is_empty());
            assert!(report.outputs.is_empty());
            assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty)));
        }
        assert_eq!(draft.to_bytes().unwrap(), wire);
        assert_eq!(draft.editor().undo_depth(), undo);
    }
}
