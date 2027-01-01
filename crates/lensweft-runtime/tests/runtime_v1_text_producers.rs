//! Text made by any step the Runtime supports can be read by a later Text step.
//! The list comes from the Catalog and the Runtime registry, not from this file.
use lensweft_catalog::{resolve, Choices, Field, FieldType, Kind, Role, ENTRIES};
use lensweft_editor::{
    recipe::{Piece, Pieces},
    workflow::WorkflowDraft,
    Action, Bindings, Date, EditorSession, Id, Input, Node, Scalar, Scope, Variable,
    WorkflowDocument,
};
use lensweft_runtime::{
    runtime_v1::{
        is_supported, needs_host, run_with, Access, FileClaim, FileHost, FileInfo, FileRead, Host,
        ReadCheck, Request, RunKey, Terminal, Value,
    },
    ReadError,
};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn var(s: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(s),
        name: s.into(),
        ty,
        scope,
    }
}

fn step(
    name: &str,
    action: &str,
    version: u32,
    inputs: Vec<(&str, Input)>,
    out: (&str, &str),
) -> Node {
    let bindings = Bindings {
        inputs: inputs.into_iter().map(|(k, v)| (k.into(), v)).collect(),
        outputs: [(out.0.into(), id(out.1))].into(),
    };
    Node::Action {
        id: id(name),
        action: Action::catalog(action, version, bindings)
            .unwrap_or_else(|error| panic!("{action}@{version}: {error:?}")),
    }
}

fn text(s: &str) -> Input {
    Input::Text(s.into())
}

/// Supply the structured sources, let the step write `label`, then Trim reads it.
fn chain(action: &str, version: u32) -> (Vec<Node>, Vec<Variable>) {
    let Kind::Action(descriptor) = &resolve(action, Some(version)).unwrap().kind else {
        panic!("{action}: not an action")
    };
    let mut inputs = Vec::new();
    let mut output = None;
    for Field {
        key: name,
        role,
        ty,
        required,
        choices,
    } in descriptor.fields
    {
        if *role == Role::Output {
            assert_eq!(output.replace(*name), None, "{action}: one output");
        } else if *required {
            let input = match (ty, choices) {
                (FieldType::Any, _) if action == "date.format" => {
                    Input::Date(Date::from_wire("2024-02-29").unwrap())
                }
                (FieldType::Text, _) if (action, *name) == ("date.format", "format") => {
                    text("yyyy-MM-dd")
                }
                (FieldType::Text, Choices::Known(choices)) => text(choices[0]),
                (FieldType::Text, _) if *name == "text" => text("abcdef"),
                (FieldType::Text, _) if *name == "template" => text("{name}"),
                (FieldType::Text | FieldType::Any, _) => text("a"),
                (FieldType::Integer, _) => Input::Integer(1),
                (FieldType::List, _) => Input::Variable(id("parts")),
                (FieldType::Record, _) => Input::Variable(id("record")),
                (FieldType::JSON, _) if action == "text.format" => {
                    let pieces = Pieces::new(vec![Piece::Typed("a".into())]).unwrap();
                    Input::Json(pieces.setting().unwrap())
                }
                _ => panic!("{action}@{version}: give this test a value for {name}"),
            };
            inputs.push((*name, input));
        }
    }
    let mut body = vec![step(
        "split",
        "text.split",
        1,
        vec![("text", text("a,b")), ("delimiter", text(","))],
        ("parts", "parts"),
    )];
    if (action, version) == ("text.format", 1) {
        body.push(step(
            "info",
            "file.info",
            1,
            vec![("path", Input::FilePath("example.txt".into()))],
            ("info", "record"),
        ));
    }
    body.extend([
        step("make", action, version, inputs, (output.unwrap(), "label")),
        step(
            "read",
            "text.trim",
            1,
            vec![("text", Input::Variable(id("label")))],
            ("text", "out"),
        ),
    ]);
    let variables = vec![
        var("record", Scalar::Record, Scope::Local),
        var("parts", Scalar::List, Scope::Local),
        var("label", Scalar::Text, Scope::Local),
        var("out", Scalar::Text, Scope::Output),
    ];
    (body, variables)
}

/// An in-memory File Info fixture lets the pure Format profile use an actual
/// run-local Record in the same catalog sweep as the other Text producers.
struct Facts;

impl FileHost for Facts {
    fn grants(&self, _: &RunKey, claim: FileClaim<'_>) -> bool {
        claim.access == Access::Facts && claim.path == Some("example.txt")
    }

    fn content(&self, _: FileRead<'_>, _: usize, _: &ReadCheck<'_>) -> Result<Vec<u8>, ReadError> {
        panic!("the fixture grants only metadata")
    }

    fn info(&self, read: FileRead<'_>, check: &ReadCheck<'_>) -> Result<FileInfo, ReadError> {
        check()?;
        Ok(FileInfo {
            path: read.path.into(),
            size: 4,
            modified: std::time::UNIX_EPOCH,
        })
    }
}

fn makes_text(id: &str, version: u32) -> bool {
    let Ok(entry) = resolve(id, Some(version)) else {
        return false;
    };
    let Kind::Action(action) = &entry.kind else {
        return false;
    };
    // Set Variable declares Any and takes the type of its value.
    id == "var.set"
        || action
            .fields
            .iter()
            .any(|Field { role, ty, .. }| *role == Role::Output && *ty == FieldType::Text)
}

#[test]
fn text_from_every_supported_step_feeds_a_later_text_step() {
    let mut covered = Vec::new();
    for entry in ENTRIES {
        for version in 1..=3 {
            // A read step needs a host and has its own tests with one.
            if !is_supported(entry.id, version)
                || needs_host(entry.id, version)
                || !makes_text(entry.id, version)
            {
                continue;
            }
            let label = format!("{}@{version}", entry.id);
            let (body, variables) = chain(entry.id, version);
            let doc = WorkflowDocument::with_variables(id("flow"), 1, body, variables)
                .unwrap_or_else(|error| panic!("{label}: {error:?}"));
            let wire = WorkflowDraft::new("Flow", EditorSession::new(doc))
                .to_bytes()
                .unwrap();
            let report = run_with(
                Request {
                    workflow: &wire,
                    workflow_id: &id("flow"),
                    revision: 1,
                    revision_hash: Sha256::digest(&wire).into(),
                    generation: 1,
                    inputs: &HashMap::new(),
                    control: &StopSignal::default().control(),
                    deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
                },
                Host {
                    files: &Facts,
                    ..Host::default()
                },
                &|_| {},
            );
            assert_eq!(report.terminal, Terminal::Succeeded, "{label}");
            let [(_, Value::Text(out))] = report.outputs.as_slice() else {
                panic!("{label}: one Text output")
            };
            assert!(!out.is_empty(), "{label}");
            covered.push(label);
        }
    }
    // The known set today. A new supported Text producer must pass the loop above.
    for known in [
        "date.format@1",
        "list.get@1",
        "text.case@1",
        "text.format@1",
        "text.format@2",
        "text.join@1",
        "text.pad@1",
        "text.repeat@1",
        "text.replace@1",
        "text.sanitize_filename@1",
        "text.substring@1",
        "text.trim@1",
        "var.set@1",
        "var.set@2",
    ] {
        assert!(covered.iter().any(|label| label == known), "{known}");
    }
}

#[test]
fn text_from_an_unsupported_clipboard_read_is_not_a_source() {
    let (body, variables) = chain("clipboard.read", 1);
    assert!(!is_supported("clipboard.read", 1));
    assert!(
        WorkflowDocument::with_variables(id("flow"), 1, body.clone(), variables.clone()).is_err()
    );
    // The step itself is fine; only reading its Text is refused.
    let alone = body[..2].to_vec();
    assert!(WorkflowDocument::with_variables(id("flow"), 1, alone, variables).is_ok());
}
