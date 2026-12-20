//! The existing Extract JSON v1 literal, not a catalog expansion or runtime.
use crate::catalog::Msg;
use lensweft_editor::{
    Action, Binding, Change, Id, Input, Node, Scalar, Scope, Variable,
    workflow::{JsonError, JsonLiteral, JsonLiteralIssue},
};

const ACTION: &str = "data.extract_json";
const VERSION: u32 = 1;
const VALUE: &str = "value";

pub(super) struct Selected<'a> {
    pub(super) literal: &'a JsonLiteral,
    pub(super) path: &'a str,
    pub(super) output: &'a Id,
}

pub(super) fn selected<'a>(node: &'a Node, variables: &[Variable]) -> Option<Selected<'a>> {
    let Node::Action {
        action: action @ Action::Catalog(catalog),
        ..
    } = node
    else {
        return None;
    };
    if (action.id(), action.version()) != (ACTION, VERSION) {
        return None;
    }
    let bindings = catalog.bindings();
    let Input::Json(literal) = bindings.inputs.get(VALUE)? else {
        return None;
    };
    let Input::Text(path) = bindings.inputs.get("path")? else {
        return None;
    };
    let output = bindings.outputs.get(VALUE)?;
    variables
        .iter()
        .any(|var| {
            &var.id == output
                && var.ty == Scalar::Json
                && matches!(var.scope, Scope::Local | Scope::Output)
        })
        .then_some(Selected {
            literal,
            path,
            output,
        })
}

pub(super) enum LiteralSurface {
    Factory,
    Saved,
}

/// Sterile presentation for the same canonical Extract literal in both controls.
/// Preserve independent size/depth notices for the two editor surfaces.
pub(super) fn literal_message(issue: JsonLiteralIssue, surface: LiteralSurface) -> Msg {
    match (issue, surface) {
        (JsonLiteralIssue::DuplicateObjectKey, _) => Msg::Source(
            "Use valid JSON with unique object keys.",
            "Dùng JSON hợp lệ với các khóa không trùng lặp.",
        ),
        (JsonLiteralIssue::InexactNumberSpelling, _) => Msg::Source(
            "A number cannot be saved with its exact spelling. Review it before applying.",
            "Không thể lưu nguyên cách viết của một số. Hãy kiểm tra lại số trước khi áp dụng.",
        ),
        (JsonLiteralIssue::Validation(JsonError::Invalid), _) => {
            Msg::Source("Enter a valid JSON value", "Nhập giá trị JSON hợp lệ")
        }
        (JsonLiteralIssue::Validation(JsonError::TooDeep), LiteralSurface::Factory) => {
            Msg::Source("JSON is nested too deeply", "JSON lồng quá sâu")
        }
        (JsonLiteralIssue::Validation(JsonError::TooDeep), LiteralSurface::Saved) => Msg::Source(
            "JSON exceeds the allowed nesting depth.",
            "JSON vượt quá độ sâu lồng nhau cho phép.",
        ),
        (JsonLiteralIssue::Validation(JsonError::TooLarge), LiteralSurface::Factory) => {
            Msg::Source("JSON is too large", "JSON quá lớn")
        }
        (JsonLiteralIssue::Validation(JsonError::TooLarge), LiteralSurface::Saved) => {
            Msg::CodeLimit
        }
    }
}

pub(super) fn literal_input(text: &str) -> Result<Input, JsonLiteralIssue> {
    JsonLiteral::parse_with_issue(text).map(Input::Json)
}

pub(super) fn change(text: &str) -> Result<Binding, JsonLiteralIssue> {
    Ok(Binding::Field {
        action: ACTION.into(),
        version: VERSION,
        change: Change::Input {
            key: VALUE.into(),
            value: Some(literal_input(text)?),
        },
    })
}

/// Edit only the existing required opaque Text input, never a reference or a
/// filesystem path. The caller still owns the target and the Editor transaction.
pub(super) fn path_change(path: &str) -> Binding {
    Binding::Field {
        action: ACTION.into(),
        version: VERSION,
        change: Change::Input {
            key: "path".into(),
            value: Some(Input::Text(path.into())),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_editor::{
        Command, EditorSession, WorkflowDocument,
        workflow::{MAX_JSON_DEPTH, MAX_WORKFLOW_BYTES, OpenedWorkflow, WorkflowDraft, decode},
    };

    fn id(key: &str) -> Id {
        Id::new(key).unwrap()
    }

    const ORIGINAL: &str = r#"{"n":9007199254740993.0100,"x":null}"#;
    const REPLACE: &str = r#" { "n": 9007199254740993123456789, "d":9007199254740993.0100 } "#;
    const PATH: &str = " opaque [route] · đường ";

    fn fixture() -> WorkflowDraft {
        let action = Action::catalog(
            ACTION,
            VERSION,
            lensweft_editor::Bindings {
                inputs: [
                    (
                        "value".into(),
                        Input::Json(JsonLiteral::parse(ORIGINAL).unwrap()),
                    ),
                    ("path".into(), Input::Text(PATH.into())),
                ]
                .into(),
                outputs: [("value".into(), id("destination"))].into(),
            },
        )
        .unwrap();
        let body = vec![Node::Action {
            id: id("extract"),
            action,
        }];
        WorkflowDraft::new(
            "Existing literal",
            EditorSession::new(
                WorkflowDocument::with_variables(
                    id("work"),
                    7,
                    body,
                    vec![
                        Variable {
                            id: id("destination"),
                            name: String::from("Same caption"),
                            ty: Scalar::Json,
                            scope: Scope::Local,
                        },
                        Variable {
                            id: id("other"),
                            name: String::from("Same caption"),
                            ty: Scalar::Text,
                            scope: Scope::Input,
                        },
                    ],
                )
                .unwrap(),
            ),
        )
    }

    fn dispatch(
        draft: &mut WorkflowDraft,
        source: &str,
        revision: u64,
    ) -> Result<(), lensweft_editor::EditError> {
        draft.dispatch(Command::SetBinding {
            workflow: id("work"),
            revision,
            node_id: id("extract"),
            binding: change(source).unwrap(),
        })
    }

    #[test]
    fn exact_typed_projection_and_edit_keep_roles_numbers_and_single_undo() {
        let mut draft = fixture();
        let before = draft.editor().document().body().to_vec();
        let fields = selected(&before[0], draft.editor().document().variables()).unwrap();
        assert_eq!(fields.output, &id("destination"));
        assert_eq!(
            fields.literal.as_value()["n"].to_string(),
            "9007199254740993.0100"
        );
        dispatch(&mut draft, REPLACE, 7).unwrap();
        let encoded = draft.to_bytes().unwrap();
        let raw = std::str::from_utf8(&encoded).unwrap();
        assert!(raw.contains("9007199254740993123456789") && raw.contains("9007199254740993.0100"));
        let persisted: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        let action = &persisted["body"][0];
        assert_eq!(action["id"], "extract");
        assert_eq!(action["action"], ACTION);
        assert_eq!(action["version"], VERSION);
        assert_eq!(action["inputs"]["path"]["value"]["value"], PATH);
        assert_eq!(action["outputs"]["value"], "destination");
        let OpenedWorkflow::Editable(reopened) = decode(&encoded).unwrap() else {
            panic!("canonical exact encoded authoring reopen");
        };
        assert_eq!(
            reopened.editor().document().body(),
            draft.editor().document().body()
        );
        assert_eq!(draft.editor().undo_depth(), 1);
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().document().body(), &before);
        assert_eq!(draft.editor().undo_depth(), 0);
    }

    #[test]
    fn exact_saved_path_changes_only_opaque_text_with_one_undo() {
        let mut draft = fixture();
        let original = draft.editor().document().body().to_vec();
        let original_wire = draft.to_bytes().unwrap();
        let path = "  unsupported-looking [ opaque ] / đường  ";
        let edit = |text| Command::SetBinding {
            workflow: id("work"),
            revision: 7,
            node_id: id("extract"),
            binding: path_change(text),
        };
        draft.dispatch(edit(PATH)).unwrap();
        assert_eq!(draft.to_bytes().unwrap(), original_wire);
        assert_eq!(draft.editor().undo_depth(), 0);
        draft.dispatch(edit(path)).unwrap();
        let encoded = draft.to_bytes().unwrap();
        let original_value: serde_json::Value = serde_json::from_slice(&original_wire).unwrap();
        let mut expected = original_value.clone();
        expected["revision"] = 8.into();
        expected["body"][0]["inputs"]["path"]["value"]["value"] = path.into();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&encoded).unwrap(),
            expected
        );
        let raw = std::str::from_utf8(&encoded).unwrap();
        assert!(raw.contains("9007199254740993.0100"));
        let OpenedWorkflow::Editable(reopened) = decode(&encoded).unwrap() else {
            panic!("canonical exact in-memory reopen");
        };
        assert_eq!(reopened.to_bytes().unwrap(), encoded);
        assert_eq!(draft.editor().undo_depth(), 1);
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(draft.editor().document().body(), original.as_slice());
        assert_eq!(draft.editor().undo_depth(), 0);
    }

    #[test]
    fn rejects_other_shapes_and_unknown_or_readonly_destination() {
        let draft = fixture();
        let model = draft.editor().document();
        let step = &model.body()[0];
        let input_only = [Variable {
            id: id("destination"),
            name: "same".into(),
            ty: Scalar::Json,
            scope: Scope::Input,
        }];
        let log = Node::Action {
            id: id("log"),
            action: Action::Log {
                message: "{}".into(),
            },
        };
        assert!(selected(step, &input_only).is_none());
        assert!(selected(step, &[]).is_none());
        assert!(selected(&log, model.variables()).is_none());
    }

    #[test]
    fn exact_gate_refuses_duplicate_malformed_deep_or_large_values() {
        assert!(matches!(
            change(r#"{"duplicate":1,"duplicate":2}"#),
            Err(JsonLiteralIssue::DuplicateObjectKey)
        ));
        assert!(matches!(
            change(" 0007 "),
            Err(JsonLiteralIssue::Validation(JsonError::Invalid))
        ));
        let deep = format!(
            "{}null{}",
            "[".repeat(MAX_JSON_DEPTH),
            "]".repeat(MAX_JSON_DEPTH)
        );
        assert!(matches!(
            change(&deep),
            Err(JsonLiteralIssue::Validation(JsonError::TooDeep))
        ));
        let large = " ".repeat(MAX_WORKFLOW_BYTES + 1);
        assert!(matches!(
            change(&large),
            Err(JsonLiteralIssue::Validation(JsonError::TooLarge))
        ));
    }

    #[test]
    fn stale_or_format_only_apply_does_not_create_undo() {
        let mut draft = fixture();
        let before = draft.to_bytes().unwrap();
        assert!(matches!(
            dispatch(&mut draft, REPLACE, 6),
            Err(lensweft_editor::EditError::StaleRevision { .. })
        ));
        dispatch(&mut draft, &format!("  {ORIGINAL}  "), 7).unwrap();
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().undo_depth(), 0);
    }
}
