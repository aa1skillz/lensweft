//! Evidence for this workspace only; never an availability registry or a grant.
//! Run with --example action_matrix. See ACTION_MATRIX.md for the probe limits.
use lensweft_catalog::{self as catalog, Field, FieldType, Kind, Locale, Role, ENTRIES};
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, InsertionSlot,
    Scalar, Scope, Variable, WorkflowDocument,
};
use lensweft_runtime::{portable_text, simulation::Plan};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::time::Duration;

fn id(value: &str) -> Id {
    Id::new(value).expect("fixed probe ID")
}

// A minimal required-field witness, not defaults for new workflows.
fn input(action: &str, field: &Field, edited: bool) -> Option<Input> {
    Some(match field.ty {
        FieldType::Boolean => Input::Boolean(edited),
        FieldType::FilePath => Input::FilePath(if edited { "b.csv" } else { "a.csv" }.into()),
        FieldType::Text => Input::Text(
            match (edited, field.key) {
                (false, "text") if action == "data.parse_json" => r#"{"code":"0007"}"#,
                (true, "text") if action == "data.parse_json" => "[null]",
                (true, _) => "edited",
                (_, "from" | "delimiter") => "/",
                (_, "to") => "-",
                _ => " A/B ",
            }
            .into(),
        ),
        _ => return None,
    })
}

fn author(key: &str, descriptor: &catalog::Action) -> Option<(WorkflowDraft, Vec<u8>)> {
    let mut bindings = Bindings::default();
    let mut variables = vec![];
    for field in descriptor.fields.iter().filter(|f| f.required) {
        if field.role == Role::Output {
            // This witness covers at most one required output.
            if !variables.is_empty() {
                return None;
            }
            let ty = match field.ty {
                FieldType::Text => Scalar::Text,
                FieldType::Boolean => Scalar::Boolean,
                FieldType::DataTable => Scalar::DataTable,
                FieldType::JSON => Scalar::Json,
                FieldType::List => Scalar::List,
                _ => return None,
            };
            let wrong = if ty == Scalar::Text {
                Scalar::Boolean
            } else {
                Scalar::Text
            };
            for (name, ty) in [("out", ty), ("other", ty), ("wrong", wrong)] {
                variables.push(Variable {
                    id: id(name),
                    name: name.into(),
                    scope: Scope::Output,
                    ty,
                });
            }
            bindings.outputs.insert(field.key.into(), id("out"));
        } else {
            bindings
                .inputs
                .insert(field.key.into(), input(key, field, false)?);
        }
    }
    let action = Action::catalog(key, descriptor.version, bindings).ok()?;
    let document = WorkflowDocument::with_variables(id("flow"), 1, vec![], variables).ok()?;
    let mut draft = WorkflowDraft::new("Probe", EditorSession::new(document));
    draft
        .dispatch(Command::InsertAction {
            slot: InsertionSlot {
                workflow: id("flow"),
                revision: 1,
                scope: vec![],
                left: None,
                right: None,
            },
            node_id: id("step"),
            action,
        })
        .ok()?;
    let wire = round_trip(&draft)?;
    Some((draft, wire))
}

fn round_trip(draft: &WorkflowDraft) -> Option<Vec<u8>> {
    let bytes = draft.to_bytes().ok()?;
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).ok()? else {
        return None;
    };
    (draft.editor().document() == reopened.editor().document()).then_some(bytes)
}

fn check_fields(
    key: &str,
    descriptor: &catalog::Action,
    draft: &mut WorkflowDraft,
) -> (bool, bool) {
    let mut required = descriptor.fields.iter().filter(|f| f.required);
    if required.clone().next().is_none() {
        return (false, false);
    }
    let original = draft.editor().document().clone();
    enum Case {
        Missing,
        WrongType,
        Edit,
    }
    let set = |field: &Field, case, revision| Command::SetBinding {
        workflow: original.id().clone(),
        revision,
        node_id: id("step"),
        binding: Binding::Field {
            action: key.into(),
            version: descriptor.version,
            change: if field.role == Role::Output {
                Change::Output {
                    key: field.key.into(),
                    value: match case {
                        Case::Missing => None,
                        Case::WrongType => Some(id("wrong")),
                        Case::Edit => Some(id("other")),
                    },
                }
            } else {
                Change::Input {
                    key: field.key.into(),
                    value: match case {
                        Case::Missing => None,
                        Case::WrongType if field.ty == FieldType::Boolean => {
                            Some(Input::Text("true".into()))
                        }
                        Case::WrongType => Some(Input::Boolean(true)),
                        Case::Edit => input(key, field, true),
                    },
                }
            },
        },
    };
    let guarded = required.clone().all(|field| {
        [Case::Missing, Case::WrongType].into_iter().all(|case| {
            draft.dispatch(set(field, case, original.revision())) == Err(EditError::InvalidBinding)
                && draft.editor().document() == &original
                && draft.editor().undo_depth() == 1
        })
    });
    let configured = required.all(|field| {
        let revision = draft.editor().document().revision();
        draft.dispatch(set(field, Case::Edit, revision)).is_ok()
            && draft.editor().document().body() != original.body()
            && draft.editor().undo_depth() == 2
            && round_trip(draft).is_some()
            && draft.dispatch(Command::Undo).is_ok()
            && draft.editor().document().body() == original.body()
            && draft.editor().undo_depth() == 1
    });
    (configured, guarded)
}

fn probe_text(key: &str, version: u32, wire: &[u8]) -> &'static str {
    let mut slot = None;
    let result = portable_text::execute(
        portable_text::Request {
            workflow: wire,
            revision_hash: Sha256::digest(wire).into(),
            inputs: &Default::default(),
            control: &StopSignal::default().control(),
            deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
        },
        &mut slot,
    );
    match (result, slot) {
        (Ok(()), Some(step)) => {
            let expected = match (key, version) {
                ("text.trim", 1) => "A/B",
                ("text.replace", 1) => " A-B ",
                ("text.sanitize_filename", 1) => " A_B",
                _ => panic!("no independent result oracle for {key}@{version}"),
            };
            assert_eq!(step.node_id, id("step"));
            assert_eq!(step.destination, id("out"));
            assert_eq!(step.value, expected);
            "pass"
        }
        (Err(portable_text::Error::Unsupported), None) => "refused",
        (error, _) => panic!("unexpected Text outcome for {key}@{version}: {error:?}"),
    }
}

fn probe_json(key: &str, version: u32, wire: &[u8]) -> &'static str {
    let mut slot = None;
    let result = portable_text::execute_json(
        portable_text::Request {
            workflow: wire,
            revision_hash: Sha256::digest(wire).into(),
            inputs: &Default::default(),
            control: &StopSignal::default().control(),
            deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
        },
        &mut slot,
    );
    match (result, slot) {
        (Ok(()), Some(step)) => {
            assert_eq!((key, version), ("data.parse_json", 1));
            assert_eq!(step.node_id, id("step"));
            assert_eq!(step.destination, id("out"));
            assert_eq!(step.value.as_value(), &serde_json::json!({"code": "0007"}));
            "pass"
        }
        (Err(portable_text::Error::Unsupported), None) => "refused",
        (error, _) => panic!("unexpected JSON outcome for {key}@{version}: {error:?}"),
    }
}

fn probe_split(key: &str, version: u32, wire: &[u8]) -> &'static str {
    let mut slot = None;
    let result = portable_text::execute_split(
        portable_text::Request {
            workflow: wire,
            revision_hash: Sha256::digest(wire).into(),
            inputs: &Default::default(),
            control: &StopSignal::default().control(),
            deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
        },
        &mut slot,
    );
    match (result, slot) {
        (Ok(()), Some(step)) => {
            assert_eq!((key, version), ("text.split", 1));
            assert_eq!(step.node_id, id("step"));
            assert_eq!(step.destination, id("out"));
            assert_eq!(step.value, [" A", "B "]);
            "pass"
        }
        (Err(portable_text::Error::Unsupported), None) => "refused",
        (error, _) => panic!("unexpected split outcome for {key}@{version}: {error:?}"),
    }
}

fn flag(value: bool) -> &'static str {
    if value {
        "pass"
    } else {
        "fail"
    }
}

fn main() {
    println!(concat!(
        "id\tversion\teffect\tdefined\tdiscoverable_en_vi\teditor_authorable\t",
        "editor_configurable\trequired_fields_validated\tportable_text\t",
        "scoped_read_source\tsimulation_plan\tnative_executable\tproduction_accepted\tportable_json\tportable_text_list"
    ));
    for entry in ENTRIES {
        let Kind::Action(action) = &entry.kind else {
            continue;
        };
        let (key, version) = (entry.id, action.version);
        let defined = flag(catalog::resolve(key, Some(version)).is_ok());
        let discoverable = flag([Locale::En, Locale::Vi].into_iter().all(|locale| {
            catalog::search(key, locale)
                .iter()
                .any(|found| found.id == key)
        }));
        let scoped = match (key, version) {
            ("csv.read" | "file.read_text" | "file.checksum", 1) => "source_only",
            _ => "not_probed",
        };
        let (authorable, configurable, guarded, text, simulation, json, split) =
            if let Some((mut draft, wire)) = author(key, action) {
                let text = probe_text(key, version, &wire);
                let simulation = if Plan::validate(draft.editor().document(), &[]).is_ok() {
                    "admitted"
                } else {
                    "refused"
                };
                let (configured, guarded) = check_fields(key, action, &mut draft);
                (
                    "pass",
                    flag(configured),
                    flag(guarded),
                    text,
                    simulation,
                    probe_json(key, version, &wire),
                    probe_split(key, version, &wire),
                )
            } else {
                (
                    "no_witness",
                    "not_probed",
                    "not_probed",
                    "not_probed",
                    "not_probed",
                    "not_probed",
                    "not_probed",
                )
            };
        println!(
            "{key}\t{version}\t{:?}\t{defined}\t{discoverable}\t{authorable}\t{configurable}\t\
            {guarded}\t{text}\t{scoped}\t{simulation}\tunverified\tunverified\t{json}\t{split}",
            action.effect
        );
    }
}

#[test]
fn editor_and_text_witnesses_cannot_silently_disappear() {
    let mut editable = vec![];
    let mut portable = vec![];
    let mut json = vec![];
    let mut split = vec![];
    let mut simulation = vec![];
    for entry in ENTRIES {
        let Kind::Action(action) = &entry.kind else {
            continue;
        };
        if let Some((mut draft, wire)) = author(entry.id, action) {
            if Plan::validate(draft.editor().document(), &[]).is_ok() {
                simulation.push(entry.id);
            }
            assert_eq!(
                check_fields(entry.id, action, &mut draft),
                (true, true),
                "{}",
                entry.id
            );
            editable.push(entry.id);
            if probe_split(entry.id, action.version, &wire) == "pass" {
                split.push(entry.id);
            }
            if probe_json(entry.id, action.version, &wire) == "pass" {
                json.push(entry.id);
            }
            if probe_text(entry.id, action.version, &wire) == "pass" {
                portable.push(entry.id);
            }
        }
    }
    assert_eq!(json, ["data.parse_json"]);
    assert_eq!(split, ["text.split"]);
    assert_eq!(simulation, ["system.log"]);
    assert_eq!(
        portable,
        ["text.replace", "text.sanitize_filename", "text.trim"]
    );
    for key in [
        "clipboard.read",
        "clipboard.write",
        "csv.read",
        "file.checksum",
        "file.exists",
        "file.read_text",
        "queue.raise_business",
        "system.environment",
        "system.log",
        "system.notify",
    ] {
        assert!(editable.contains(&key), "{key}");
    }
}
