//! Edit-time syntax/type assessment only. No runtime result or action call.
//! Inspect exactly the selected, already authored literal. Never resolve
//! variables, resources or paths, and never retain its contents or shape tree.

use crate::catalog::Msg;
use crate::code_editor::{self, Problem};
use lensweft_editor::{
    Action, Bindings, CatalogAction, EditError, Id, Input, Node, Scalar, Scope, Variable,
    workflow::{JsonError, JsonValue, JsonValueIssue},
};

use unicode_segmentation::UnicodeSegmentation;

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
    DuplicateObjectKey,
    TooDeep,
    NotCheckedLarge,
    NotCheckedVariable,
    NotCheckedOutput,
}

impl Assessment {
    pub(super) fn message(self) -> Msg {
        match self {
            Self::Valid(Root::Array) => Msg::JsonLiteralArray,
            Self::Valid(Root::Boolean) => Msg::JsonLiteralBoolean,
            Self::Valid(Root::Null) => Msg::JsonLiteralNull,
            Self::Valid(Root::Number) => Msg::JsonLiteralNumber,
            Self::Valid(Root::Object) => Msg::JsonLiteralObject,
            Self::Valid(Root::Text) => Msg::JsonLiteralText,
            Self::Invalid => Msg::JsonLiteralInvalid,
            Self::DuplicateObjectKey => Msg::Source(
                "A JSON object has a repeated key. Rename or remove one occurrence.",
                "Một đối tượng JSON có khóa bị trùng. Hãy đổi tên hoặc xóa một khóa.",
            ),
            Self::TooDeep => Msg::JsonLiteralTooDeep,
            Self::NotCheckedLarge => Msg::JsonLiteralNotCheckedLarge,
            Self::NotCheckedOutput => Msg::JsonLiteralNotCheckedOutput,
            Self::NotCheckedVariable => Msg::JsonLiteralNotCheckedVariable,
        }
    }
}

use crate::catalog::action_factory::{ActionIdentity, CatalogAuthoring, present};
use lensweft_catalog::Field;

const PARSE_JSON: (&str, u32) = ("data.parse_json", 1);

pub(super) fn parse_json_fields() -> Option<(&'static Field, &'static Field)> {
    let action = ActionIdentity {
        id: PARSE_JSON.0,
        version: PARSE_JSON.1,
    };
    let form = present(action).ok()?;
    if form.identity != action || form.authoring != CatalogAuthoring::BindingFormInsertOnly {
        return None;
    }
    // The Insert-only Entry policy has already checked the complete, ordered
    // v1 schema. Use the exact directed pointers projected by Action Factory.
    let [source, destination] = form.fields() else {
        return None;
    };
    Some((source.descriptor, destination.descriptor))
}

/// Offer the existing atomic Local declaration route only for this exact
/// destination and only when no eligible writable JSON declaration exists.
pub(super) fn offers_factory_local_output(field: &Field, variables: &[Variable]) -> bool {
    parse_json_fields().is_some_and(|(_, output)| {
        std::ptr::eq(field, output)
            && !variables
                .iter()
                .any(|var| var.validate_reference(output).is_ok())
    })
}

/// Prepare the literal-only Parse JSON Factory Insert candidate. The caller
/// must first obtain the exact projected rows and the unique selected
/// declaration from the existing Factory, and recheck its own insertion pin.
/// The source is opaque Text: JSON syntax remains the passive advisory's job.
pub(super) fn prepare_factory_literal(
    rows: &[&Field],
    literal: &str,
    selected: &Id,
    declaration: &Variable,
) -> Result<Action, EditError> {
    let (input, output) = parse_json_fields().ok_or(EditError::InvalidBinding)?;
    let [source_row, destination_row] = rows else {
        return Err(EditError::InvalidBinding);
    };
    if !std::ptr::eq(*source_row, input) || !std::ptr::eq(*destination_row, output) {
        return Err(EditError::InvalidBinding);
    }
    if &declaration.id != selected {
        return Err(EditError::InvalidBinding);
    }
    declaration.validate_reference(output)?;
    Action::catalog(
        PARSE_JSON.0,
        PARSE_JSON.1,
        Bindings {
            inputs: [(input.key.into(), Input::Text(literal.to_owned()))].into(),
            outputs: [(output.key.into(), selected.clone())].into(),
        },
    )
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

/// Exact author-time declarations for output rebinding. An imported Text
/// reference is a retained binding, never a value to read or an editable mode.
pub(super) fn saved_destination<'a>(
    node: &Node,
    variables: &'a [Variable],
) -> Option<&'a Variable> {
    let step = parse_step(node)?;
    let (input, output) = parse_json_fields()?;
    let bindings = step.bindings();
    match bindings.inputs.get(input.key)? {
        Input::Text(_) => {}
        Input::Variable(source) => {
            let mut references = variables.iter().filter(|variable| &variable.id == source);
            let exact = references.next()?;
            if references.next().is_some() || exact.validate_reference(input).is_err() {
                return None;
            }
        }
        _ => return None,
    }
    let factory = present(ActionIdentity {
        id: PARSE_JSON.0,
        version: PARSE_JSON.1,
    })
    .ok()?;
    factory.selected_writable_destination(output, variables, bindings.outputs.get(output.key)?)
}

pub(super) struct SyntaxLocation {
    pub(super) problem: Problem,
    pub(super) byte_offset: usize,
}

/// Refine a canonical Invalid result only for the already-admitted bounded
/// literal. A strict duplicate-key refusal may not be a syntax error in the
/// presentation parser; keep the original generic refusal in that case.
pub(super) fn syntax_location(
    node: &Node,
    variables: &[Variable],
    assessment: Assessment,
) -> Option<SyntaxLocation> {
    if assessment != Assessment::Invalid {
        return None;
    }
    let (text, _) = editable_text(node, variables)?;
    literal_syntax_location(text, assessment)
}

pub(super) fn literal_syntax_location(
    text: &str,
    assessment: Assessment,
) -> Option<SyntaxLocation> {
    if assessment != Assessment::Invalid || text.len() > MAX_INSPECTOR_LITERAL_BYTES {
        return None;
    }
    let error = serde_json::from_str::<serde_json::Value>(text).err()?;
    let problem @ Problem::Json { line, column } = code_editor::json_problem(text, &error) else {
        return None;
    };
    let start: usize = text
        .split_inclusive('\n')
        .take(line - 1)
        .map(str::len)
        .sum();
    let row = text.get(start..)?.split('\n').next()?;
    let column_start = row
        .grapheme_indices(true)
        .nth(column - 1)
        .map_or(row.len(), |(index, _)| index);
    Some(SyntaxLocation {
        problem,
        byte_offset: start + column_start,
    })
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
    Some(assess_literal(input))
}

// Shared by committed literal presentation and a current, explicitly opened
// editor. This is bounded syntax only, not an Apply policy or a run.
pub(super) fn assess_literal(input: &str) -> Assessment {
    if input.len() > MAX_INSPECTOR_LITERAL_BYTES {
        return Assessment::NotCheckedLarge;
    }
    match JsonValue::parse_for_authoring(input) {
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
        Err(JsonValueIssue::DuplicateObjectKey) => Assessment::DuplicateObjectKey,
        Err(JsonValueIssue::Other(JsonError::TooDeep)) => Assessment::TooDeep,
        Err(JsonValueIssue::Other(JsonError::TooLarge)) => Assessment::NotCheckedLarge,
        Err(JsonValueIssue::Other(JsonError::Invalid)) => Assessment::Invalid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_catalog::{Choices, FieldType, Role};
    use lensweft_editor::{
        Binding, Change, Command, EditorSession, InsertionSlot, WorkflowDocument,
        workflow::{MAX_JSON_DEPTH, OpenedWorkflow, WorkflowDraft, decode, open},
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
    fn factory_parse_json_literal_inserts_exact_bytes_and_undoes_once() {
        let (source, output_field) = parse_json_fields().unwrap();
        let rows = [source, output_field];
        let local = output();
        let outward = Variable {
            id: id("workflow_out"),
            scope: Scope::Output,
            ..local.clone()
        };
        for (text, selected, assessment) in [
            ("  { not JSON }  ", &local, Assessment::Invalid),
            ("  null  ", &outward, Assessment::Valid(Root::Null)),
            ("", &local, Assessment::Invalid),
        ] {
            let action = prepare_factory_literal(&rows, text, &selected.id, selected).unwrap();
            let both = vec![local.clone(), outward.clone()];
            let workflow = id("factory_parse");
            let document =
                WorkflowDocument::with_variables(workflow.clone(), 7, vec![], both.clone())
                    .unwrap();
            let mut draft = WorkflowDraft::new(
                "Synthetic Parse JSON authoring",
                EditorSession::new(document),
            );
            let command = |revision| Command::InsertAction {
                slot: InsertionSlot {
                    workflow: workflow.clone(),
                    revision,
                    scope: vec![],
                    left: None,
                    right: None,
                },
                node_id: id("parse_factory"),
                action: action.clone(),
            };
            let before = draft.to_bytes().unwrap();
            assert_eq!(
                draft.dispatch(command(6)),
                Err(EditError::StaleRevision {
                    expected: 6,
                    actual: 7
                })
            );
            assert_eq!(draft.to_bytes().unwrap(), before);
            assert_eq!(draft.editor().undo_depth(), 0);
            draft.dispatch(command(7)).unwrap();
            assert_eq!(draft.editor().undo_depth(), 1);
            let wire = draft.to_bytes().unwrap();
            let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
                panic!("the authored Parse JSON must reopen as editable");
            };
            assert_eq!(reopened.to_bytes().unwrap(), wire);
            let document = reopened.editor().document();
            let node = &document.body()[0];
            let Some((saved_text, saved_output)) = editable_text(node, document.variables()) else {
                panic!("saved literal and canonical writable output");
            };
            assert_eq!(saved_text.as_bytes(), text.as_bytes());
            assert_eq!(saved_output, &selected.id);
            assert_eq!(assess(node, document.variables()), Some(assessment));
            draft.dispatch(Command::Undo).unwrap();
            let restored = draft.editor().document();
            assert!(restored.body().is_empty());
            assert_eq!(restored.variables(), both);
            assert_eq!(draft.editor().undo_depth(), 0);
        }
    }

    #[test]
    fn factory_parse_json_never_accepts_forged_rows_or_a_different_declaration() {
        let (source, output_field) = parse_json_fields().unwrap();
        let target = output();
        let rows = [source, output_field];
        let copied_output = Field {
            role: Role::Output,
            key: "value",
            ty: FieldType::JSON,
            required: true,
            choices: Choices::Unspecified,
        };
        for wrong in [
            [source, &copied_output],
            [output_field, source],
            [source, source],
        ] {
            assert_eq!(
                prepare_factory_literal(&wrong, "null", &target.id, &target),
                Err(EditError::InvalidBinding)
            );
        }
        assert_eq!(
            prepare_factory_literal(&rows[..1], "null", &target.id, &target),
            Err(EditError::InvalidBinding)
        );
        let other = Variable {
            id: id("different_same_label"),
            ..target.clone()
        };
        assert_eq!(
            prepare_factory_literal(&rows, "null", &target.id, &other),
            Err(EditError::InvalidBinding)
        );
        let wrong_scope = Variable {
            scope: Scope::Input,
            ..target.clone()
        };
        assert_eq!(
            prepare_factory_literal(&rows, "null", &target.id, &wrong_scope),
            Err(EditError::InvalidScope)
        );
        let wrong_type = Variable {
            ty: Scalar::Record,
            ..target.clone()
        };
        assert_eq!(
            prepare_factory_literal(&rows, "null", &target.id, &wrong_type),
            Err(EditError::InvalidBinding)
        );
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
            Some(Assessment::DuplicateObjectKey)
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

    #[test]
    fn duplicate_object_keys_use_only_the_existing_exact_authoring_parser() {
        // Escape spelling differs but the canonical decoder sees the same key.
        let repeated = r#"{"nested":[{"fixture_name":1,"fixture_\u006eame":2}]}"#;
        assert_eq!(assess_literal(repeated), Assessment::DuplicateObjectKey);
        assert_eq!(
            JsonValue::parse_for_authoring(repeated).err(),
            Some(JsonValueIssue::DuplicateObjectKey)
        );
        assert_eq!(JsonValue::parse(repeated).err(), Some(JsonError::Invalid));
        assert_eq!(
            lensweft_editor::workflow::JsonLiteral::parse(repeated).err(),
            Some(JsonError::Invalid)
        );
        assert!(literal_syntax_location(repeated, Assessment::DuplicateObjectKey).is_none());
        assert_eq!(
            assess_literal(r#"{"fixture_name":1,"nested":{"fixture_name":2}}"#),
            Assessment::Valid(Root::Object)
        );
        assert_eq!(assess_literal(r#"{"bad": @}"#), Assessment::Invalid);
        let beyond = format!("{}{}", " ".repeat(MAX_INSPECTOR_LITERAL_BYTES), repeated);
        assert_eq!(assess_literal(&beyond), Assessment::NotCheckedLarge);
        let large = " ".repeat(JsonValue::MAX_BYTES + 1);
        assert_eq!(
            JsonValue::parse_for_authoring(&large).err(),
            Some(JsonValueIssue::Other(JsonError::TooLarge))
        );
    }
}
