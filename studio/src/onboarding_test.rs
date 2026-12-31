use super::*;
use crate::studio::portable_draft::{PreviewError, test_literal_draft};
use lensweft_editor::{
    Action, Binding, Change, Command, EditError, Input, InsertionSlot, workflow::open,
};
use lensweft_runtime::simulation::{Outcome, Plan, Problem, Status};
use lensweft_wait::StopSignal;

fn first_change(example: Example, doc: &WorkflowDocument) -> Command {
    let workflow = doc.id().clone();
    let revision = doc.revision();
    let (node, binding) = match example {
        Example::Blank => {
            return Command::InsertAction {
                slot: InsertionSlot {
                    workflow,
                    revision,
                    scope: vec![],
                    left: None,
                    right: None,
                },
                node_id: Id::new("request").unwrap(),
                action: Action::Log {
                    message: "Request received".into(),
                },
            };
        }
        Example::Review => ("has_attachment", Binding::Condition(true)),
        Example::OrderCode => ("remove_separators", replace("to", "/")),
        Example::Trace => ("review", Binding::Condition(false)),
        Example::CleanCode => ("remove_dashes", replace("to", "/")),
        Example::DueDate => (
            "add_days",
            input("date.add", 1, "amount", Input::Integer(14)),
        ),
        Example::EachItem => {
            let mark = Input::Text(";".into());
            ("split_names", input("text.split", 1, "delimiter", mark))
        }
        Example::Bill => (
            "add_delivery",
            input("number.add", 1, "right", Input::Integer(9)),
        ),
        Example::ReadJson => {
            let path = Input::Text("/order".into());
            ("take_customer", input("data.extract_json", 2, "path", path))
        }
    };
    Command::SetBinding {
        workflow,
        revision,
        node_id: Id::new(node).unwrap(),
        binding,
    }
}

/// The templates of Home.
const HOME: [Example; 5] = [
    Example::CleanCode,
    Example::DueDate,
    Example::EachItem,
    Example::Bill,
    Example::ReadJson,
];

fn replace(key: &str, literal: &str) -> Binding {
    input("text.replace", 1, key, Input::Text(literal.into()))
}

fn input(action: &str, version: u32, key: &str, value: Input) -> Binding {
    Binding::Field {
        action: action.into(),
        version,
        change: Change::Input {
            key: key.into(),
            value: Some(value),
        },
    }
}

#[test]
fn each_start_is_a_fresh_editable_copy_with_a_real_save_and_undo_boundary() {
    let dir = tempfile::tempdir().unwrap();
    let every = std::iter::once(Example::Blank)
        .chain(Example::ALL.iter().copied())
        .chain(HOME);
    for example in every {
        let mut draft = example.draft().unwrap();
        let before = draft.editor().document().clone();
        assert!(draft.path().is_none() && !draft.editor().can_undo());
        assert!(matches!(draft.save(), Err(WorkflowError::NeedsPath)));
        draft.dispatch(first_change(example, &before)).unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        let path = dir.path().join(format!("{}.lwflow", before.id().as_str()));
        draft.save_as(&path).unwrap();
        let saved = draft.to_bytes().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), saved);
        let OpenedWorkflow::Editable(mut reopened) = open(&path).unwrap() else {
            panic!("saved template became read-only");
        };
        assert_eq!(reopened.editor().document(), draft.editor().document());
        assert_eq!(reopened.to_bytes().unwrap(), saved);
        assert_eq!(
            reopened.dispatch(Command::Undo),
            Err(EditError::NothingToUndo)
        );
        draft.dispatch(Command::Undo).unwrap();
        let undone = draft.editor().document();
        assert_eq!(undone.revision(), before.revision() + 2);
        assert_eq!(undone.body(), before.body());
        assert_eq!(undone.variables(), before.variables());
        assert_eq!(std::fs::read(&path).unwrap(), saved);
        let mut fresh = example.draft().unwrap();
        let again = fresh.editor().document();
        assert_eq!(again.revision(), before.revision());
        assert_eq!(again.body(), before.body());
        assert_eq!(again.variables(), before.variables());
        assert_eq!(again.subflows(), before.subflows());
        // Only a workflow from nothing gets an ID that no other one has.
        assert_eq!(again.id() == before.id(), example != Example::Blank);
        assert!(matches!(
            fresh.save_as(&path),
            Err(WorkflowError::DestinationExists)
        ));
        assert!(fresh.path().is_none());
        assert_eq!(std::fs::read(&path).unwrap(), saved);
    }
}

#[test]
fn checklist_simulates_both_choices_without_publishing_log_text() {
    let mut draft = Example::Review.draft().unwrap();
    let check = |draft: &WorkflowDraft, condition, selected| {
        let plan = Plan::diagnose(draft.editor().document(), &[]).unwrap();
        let mut test = plan.start(&StopSignal::default());
        assert_eq!(test.advance(), Status::Running);
        assert_eq!(test.advance(), Status::Complete);
        assert_eq!(test.results()[0].outcome, Outcome::Branch(condition));
        assert_eq!(test.results()[1].id.as_str(), selected);
        assert_eq!(test.results()[1].outcome, Outcome::Message(None));
    };
    check(&draft, false, "missing_attachment");
    let change = first_change(Example::Review, draft.editor().document());
    draft.dispatch(change).unwrap();
    check(&draft, true, "ready_for_review");
    draft.dispatch(Command::Undo).unwrap();
    check(&draft, false, "missing_attachment");
}

#[test]
fn text_examples_distinguish_editor_validation_simulation_and_local_testing() {
    let mut code = Example::OrderCode.draft().unwrap();
    let before = code.to_bytes().unwrap();
    let doc = code.editor().document();
    assert!(matches!(
        Plan::validate(doc, &[]),
        Err(Problem::Unsupported(..))
    ));
    let invalid = Command::SetBinding {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        node_id: Id::new("remove_separators").unwrap(),
        binding: replace("from", ""),
    };
    assert_eq!(code.dispatch(invalid), Err(EditError::InvalidBinding));
    assert_eq!(code.to_bytes().unwrap(), before);
    assert_eq!(test_literal_draft(&before), Ok(11));
    assert!(!code.editor().can_undo());
    let trace = Example::Trace.draft().unwrap();
    assert!(matches!(
        Plan::validate(trace.editor().document(), &[]),
        Err(Problem::Unsupported(..))
    ));
    assert_eq!(
        test_literal_draft(&trace.to_bytes().unwrap()),
        Err(PreviewError::Unsupported)
    );
}

#[test]
fn shipped_workflows_pass_run_preflight_with_their_documented_inputs() {
    use lensweft_runtime::{
        ReadError,
        runtime_v1::{
            self, Access, FileClaim, FileHost, FileRead, Host, ReadCheck, Request, RunKey,
            Terminal, Value,
        },
    };
    use lensweft_wait::Deadline;
    use sha2::{Digest, Sha256};
    use std::{collections::HashMap, path::Path, time::Duration};

    const CSV_PATH: &str = "C:\\Samples\\synthetic.csv";
    struct SampleCsv;
    impl FileHost for SampleCsv {
        fn grants(&self, _: &RunKey, claim: FileClaim<'_>) -> bool {
            claim.node.as_str() == "read"
                && matches!(claim.access, Access::Content { .. })
                && claim.path == Some(CSV_PATH)
        }
        fn content(
            &self,
            read: FileRead<'_>,
            limit: usize,
            check: &ReadCheck<'_>,
        ) -> Result<Vec<u8>, ReadError> {
            check()?;
            let bytes = include_bytes!("../samples/synthetic.csv");
            assert_eq!((read.node.as_str(), read.path), ("read", CSV_PATH));
            assert!(bytes.len() <= limit);
            Ok(bytes.to_vec())
        }
    }
    let run = |wire: &[u8], document: &WorkflowDocument| {
        let inputs: HashMap<_, _> = document
            .variables()
            .iter()
            .filter(|v| v.scope == Scope::Input)
            .map(|v| {
                let value = match (v.id.as_str(), v.ty) {
                    ("src", lensweft_editor::Scalar::Text) => Value::Text(" xA-07 ".into()),
                    ("source", lensweft_editor::Scalar::FilePath) => {
                        Value::FilePath(CSV_PATH.into())
                    }
                    _ => panic!("Supply synthetic Run input for {}", v.id.as_str()),
                };
                (v.id.clone(), value)
            })
            .collect();
        runtime_v1::run_with(
            Request {
                workflow: wire,
                workflow_id: document.id(),
                revision: document.revision(),
                revision_hash: Sha256::digest(wire).into(),
                generation: 1,
                inputs: &inputs,
                control: &StopSignal::default().control(),
                deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
            },
            Host {
                columns: &[],
                files: &SampleCsv,
                ..Host::default()
            },
            &|_| {},
        )
    };

    let intake = crate::model::Draft::sample();
    let report = run(&intake.workflow_bytes(), intake.document());
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(report.log.entries.len(), 2);

    for example in Example::ALL {
        let draft = example.draft().unwrap();
        let report = run(&draft.to_bytes().unwrap(), draft.editor().document());
        assert_eq!(
            report.terminal,
            Terminal::Succeeded,
            "{example:?}: {:?}",
            report.rejected_node
        );
    }

    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples");
    let mut count = 0;
    for entry in std::fs::read_dir(samples).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("lwflow") {
            continue;
        }
        // Its steps name columns, so it opens and runs as the program does it.
        // The tests of Home prove what it gives.
        if path.ends_with("start-orders.lwflow") {
            continue;
        }
        count += 1;
        let original = std::fs::read(&path).unwrap();
        let mut draft = match decode(&original).unwrap() {
            OpenedWorkflow::Editable(draft) => draft,
            OpenedWorkflow::ReadOnly(copy) => {
                panic!("sample became read-only: {path:?} {:?}", copy.reason())
            }
        };
        if path.file_name().and_then(|name| name.to_str()) == Some("repair-text.lwflow") {
            // This walkthrough ships with an intentional invalid Find. Prove the
            // sample refuses before running and that the documented repair works.
            let doc = draft.editor().document();
            let refused = run(&original, doc);
            assert_eq!(
                refused.terminal,
                Terminal::Rejected(runtime_v1::Failure::EmptyPattern)
            );
            assert!(refused.events.is_empty());
            let workflow = doc.id().clone();
            for (key, value) in [("from", "-"), ("text", "A-07")] {
                draft
                    .dispatch(Command::SetBinding {
                        workflow: workflow.clone(),
                        revision: draft.editor().document().revision(),
                        node_id: Id::new("clean_label").unwrap(),
                        binding: replace(key, value),
                    })
                    .unwrap();
            }
        }
        let report = run(&draft.to_bytes().unwrap(), draft.editor().document());
        assert_eq!(
            report.terminal,
            Terminal::Succeeded,
            "{path:?}: {:?}",
            report.rejected_node
        );
    }
    assert!(count >= 7);
}
