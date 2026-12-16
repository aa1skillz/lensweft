//! Edit-time syntax/type assessment only. No runtime result or action call.
//! Inspect exactly the selected, already authored literal. Never resolve
//! variables, resources or paths, and never retain its contents or shape tree.

use lensweft_editor::{
    Action, CatalogAction, Id, Input, Node, Scalar, Scope, Variable,
    workflow::{JsonError, JsonValue},
};

/// Limit repeated passive Inspector work, independently of runtime limits.
/// Exceeding this presentation budget is not invalid JSON.
const MAX_INSPECTOR_LITERAL_BYTES: usize = 2_048;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Root {
    Null,
    Boolean,
    Number,
    Text,
    Array,
    Object,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Assessment {
    Valid(Root),
    Invalid,
    TooDeep,
    NotCheckedLarge,
    NotCheckedVariable,
    NotCheckedOutput,
}

fn parse_step(node: &Node) -> Option<&CatalogAction> {
    let Node::Action {
        action: action @ Action::Catalog(step),
        ..
    } = node
    else {
        return None;
    };
    ((action.id(), action.version()) == ("data.parse_json", 1)).then_some(step)
}

fn is_writable_output(step: &CatalogAction, variable: &Variable) -> bool {
    variable.ty == Scalar::Json
        && matches!(variable.scope, Scope::Local | Scope::Output)
        && step.bindings().outputs.get("value") == Some(&variable.id)
}

/// An authored declaration only. Never read the source, check a value, or
/// infer that this step runs or has produced an output.
pub(super) fn declares_output(node: &Node, variable: &Variable) -> bool {
    parse_step(node).is_some_and(|step| is_writable_output(step, variable))
}

/// Source text and exact output ID for an explicitly opened Parse JSON literal.
/// This checks binding shape only and never parses or executes the Text.
pub(super) fn editable_text<'a>(
    node: &'a Node,
    variables: &[Variable],
) -> Option<(&'a str, &'a Id)> {
    let step = parse_step(node)?;
    if !variables.iter().any(|v| is_writable_output(step, v)) {
        return None;
    }
    let output = step.bindings().outputs.get("value")?;
    match step.bindings().inputs.get("text")? {
        Input::Text(text) => Some((text, output)),
        _ => None,
    }
}

pub(super) fn assess(node: &Node, variables: &[Variable]) -> Option<Assessment> {
    let step = parse_step(node)?;
    let bindings = step.bindings();
    let writable = variables.iter().any(|v| is_writable_output(step, v));
    if !writable {
        return Some(Assessment::NotCheckedOutput);
    }
    let input = match bindings.inputs.get("text") {
        Some(Input::Text(text)) => text,
        Some(Input::Variable(_)) => return Some(Assessment::NotCheckedVariable),
        _ => return Some(Assessment::Invalid),
    };
    if input.len() > MAX_INSPECTOR_LITERAL_BYTES {
        return Some(Assessment::NotCheckedLarge);
    }
    Some(match JsonValue::parse(input) {
        Ok(json) => {
            let value = json.as_value();
            let root = if value.is_null() {
                Root::Null
            } else if value.is_boolean() {
                Root::Boolean
            } else if value.is_number() {
                Root::Number
            } else if value.is_string() {
                Root::Text
            } else if value.is_array() {
                Root::Array
            } else {
                Root::Object
            };
            Assessment::Valid(root)
        }
        Err(JsonError::TooDeep) => Assessment::TooDeep,
        Err(JsonError::TooLarge) => Assessment::NotCheckedLarge,
        Err(JsonError::Invalid) => Assessment::Invalid,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_editor::{
        Binding, Bindings, Change, Command, EditorSession, WorkflowDocument,
        workflow::{MAX_JSON_DEPTH, OpenedWorkflow, WorkflowDraft, open},
    };

    fn id(name: &str) -> Id {
        Id::new(name).unwrap()
    }

    fn parse_step(input: Input) -> Node {
        Node::Action {
            id: id("parse_invoice"),
            action: Action::catalog(
                "data.parse_json",
                1,
                Bindings {
                    inputs: [("text".into(), input)].into(),
                    outputs: [("value".into(), id("invoice_json"))].into(),
                },
            )
            .unwrap(),
        }
    }

    fn output() -> Variable {
        Variable {
            id: id("invoice_json"),
            name: "Invoice JSON".into(),
            ty: Scalar::Json,
            scope: Scope::Local,
        }
    }

    fn literal(text: &str) -> Node {
        parse_step(Input::Text(text.into()))
    }

    #[test]
    fn text_editor_intake_requires_exact_literal_and_writable_output_id() {
        let original = r#" {"code":"0007","approved":false,"amount":"9007199254740992.01"} "#;
        let literal = literal(original);
        let same_display_other_id = Variable {
            id: id("another_json_id"),
            ..output()
        };
        let same_id_read_only = Variable {
            scope: Scope::Input,
            ..output()
        };
        let same_id_wrong_type = Variable {
            ty: Scalar::Text,
            ..output()
        };
        assert_eq!(editable_text(&literal, &[same_display_other_id]), None);
        assert_eq!(editable_text(&literal, &[same_id_read_only]), None);
        assert_eq!(editable_text(&literal, &[same_id_wrong_type]), None);
        assert_eq!(
            editable_text(&literal, &[output()]),
            Some((original, &id("invoice_json")))
        );
        assert_eq!(
            editable_text(&parse_step(Input::Variable(id("source"))), &[output()]),
            None,
        );
        let not_parse = Node::Action {
            id: id("other"),
            action: Action::Log {
                message: original.into(),
            },
        };
        assert_eq!(editable_text(&not_parse, &[output()]), None);
    }

    #[test]
    fn only_root_kind_is_kept_from_exact_json_and_no_values_appear_in_debug() {
        for (text, kind) in [
            ("null", Root::Null),
            ("true", Root::Boolean),
            ("false", Root::Boolean),
            ("9007199254740993.0100", Root::Number),
            (r#""Đã đối chiếu""#, Root::Text),
            (r#"[{"private":1200.00}]"#, Root::Array),
            (r#"{"secret":null}"#, Root::Object),
        ] {
            let node = literal(text);
            assert_eq!(assess(&node, &[output()]), Some(Assessment::Valid(kind)));
            let Node::Action {
                action: Action::Catalog(action),
                ..
            } = node
            else {
                panic!("missing canonical action");
            };
            assert_eq!(action.bindings().inputs["text"], Input::Text(text.into()));
        }
        let hidden = assess(&literal(r#"{"secret":"memo"}"#), &[output()]);
        assert_eq!(format!("{hidden:?}"), "Some(Valid(Object))");
    }

    #[test]
    fn declaration_matches_the_writable_json_id_without_reading_or_validating_any_value() {
        let input = parse_step(Input::Variable(id("not_resolved")));
        let malformed = literal(r#"{"private":}"#);
        let target = output();
        assert!(declares_output(&input, &target));
        assert!(declares_output(&malformed, &target));
        assert_eq!(
            assess(&input, std::slice::from_ref(&target)),
            Some(Assessment::NotCheckedVariable)
        );
        assert_eq!(
            assess(&malformed, std::slice::from_ref(&target)),
            Some(Assessment::Invalid)
        );

        let duplicate_label = Variable {
            id: id("other_json"),
            ..target.clone()
        };
        let read_only = Variable {
            scope: Scope::Input,
            ..target.clone()
        };
        let wrong_type = Variable {
            ty: Scalar::Text,
            ..target.clone()
        };
        for denied in [duplicate_label, read_only, wrong_type] {
            assert!(!declares_output(&input, &denied));
        }
        let outward = Variable {
            scope: Scope::Output,
            ..target
        };
        assert!(declares_output(&input, &outward));
        let unrelated = Node::Action {
            id: id("not_json"),
            action: Action::Log {
                message: "private".into(),
            },
        };
        assert!(!declares_output(&unrelated, &outward));
    }

    #[test]
    fn variable_wrong_output_and_other_actions_never_report_a_valid_literal() {
        let variable = parse_step(Input::Variable(id("unread_source")));
        assert_eq!(
            assess(&variable, &[output()]),
            Some(Assessment::NotCheckedVariable)
        );
        let node = literal("null");
        assert_eq!(assess(&node, &[]), Some(Assessment::NotCheckedOutput));
        let mut wrong_output = output();
        wrong_output.scope = Scope::Input;
        assert_eq!(
            assess(&node, &[wrong_output]),
            Some(Assessment::NotCheckedOutput)
        );
        let mut wrong_output = output();
        wrong_output.ty = Scalar::Text;
        assert_eq!(
            assess(&node, &[wrong_output]),
            Some(Assessment::NotCheckedOutput)
        );
        let log = Node::Action {
            id: id("unrelated"),
            action: Action::Log {
                message: "null".into(),
            },
        };
        assert_eq!(assess(&log, &[output()]), None);
    }

    #[test]
    fn inspect_budget_is_utf8_and_over_limit_is_not_an_invalid_json_claim() {
        let exact = format!("\"{}\"", "ê".repeat((MAX_INSPECTOR_LITERAL_BYTES - 2) / 2));
        assert_eq!(exact.len(), MAX_INSPECTOR_LITERAL_BYTES);
        assert_eq!(
            assess(&literal(&exact), &[output()]),
            Some(Assessment::Valid(Root::Text))
        );
        let over = format!(" {exact}");
        assert!(JsonValue::parse(&over).is_ok());
        assert_eq!(
            assess(&literal(&over), &[output()]),
            Some(Assessment::NotCheckedLarge)
        );
        let deep = format!(
            "{}null{}",
            "[".repeat(MAX_JSON_DEPTH + 1),
            "]".repeat(MAX_JSON_DEPTH + 1)
        );
        assert_eq!(
            assess(&literal(&deep), &[output()]),
            Some(Assessment::TooDeep)
        );
        assert_eq!(
            assess(&literal(r#"{"duplicate":1,"duplicate":2}"#), &[output()]),
            Some(Assessment::Invalid)
        );
    }

    #[test]
    fn malformed_literal_stays_saveable_and_edit_undo_and_reopen_keep_real_diagnostics() {
        let doc = WorkflowDocument::with_variables(
            id("invoice"),
            7,
            vec![literal(r#"{"private":}"#)],
            vec![output()],
        )
        .unwrap();
        let mut draft = WorkflowDraft::new("Synthetic invoice", EditorSession::new(doc));
        let current = |draft: &WorkflowDraft| {
            let doc = draft.editor().document();
            assess(&doc.body()[0], doc.variables())
        };
        assert_eq!(current(&draft), Some(Assessment::Invalid));

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("malformed-draft.lwflow");
        draft.save_as(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        draft
            .dispatch(Command::SetBinding {
                workflow: id("invoice"),
                revision: 7,
                node_id: id("parse_invoice"),
                binding: Binding::Field {
                    action: "data.parse_json".into(),
                    version: 1,
                    change: Change::Input {
                        key: "text".into(),
                        value: Some(Input::Text(r#"{"net":9007199254740993.0100}"#.into())),
                    },
                },
            })
            .unwrap();
        assert_eq!(current(&draft), Some(Assessment::Valid(Root::Object)));
        assert_eq!(draft.editor().undo_depth(), 1);
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(current(&draft), Some(Assessment::Invalid));
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let OpenedWorkflow::Editable(reopened) = open(&path).unwrap() else {
            panic!("syntax hint cannot change draft admission");
        };
        assert_eq!(reopened.editor().document().revision(), 7);
        assert_eq!(current(&reopened), Some(Assessment::Invalid));
        assert_eq!(std::fs::read(path).unwrap(), original);
    }
}
