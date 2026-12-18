//! These are the persisted authoring paths for existing opaque Text bindings,
//! not Regex evaluation or a new Text Format runtime contract.
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft, WorkflowError, MAX_WORKFLOW_BYTES},
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, Node, Scalar,
    Scope, Variable, WorkflowDocument,
};

const REV: u64 = 11;

#[derive(Clone, Copy)]
enum Family {
    Format,
    Regex,
}

impl Family {
    fn action(self) -> &'static str {
        match self {
            Self::Format => "text.format",
            Self::Regex => "text.regex",
        }
    }

    fn primary(self) -> &'static str {
        match self {
            Self::Format => "template",
            Self::Regex => "pattern",
        }
    }

    fn bindings(self) -> Bindings {
        let opaque = Input::Text("  original 0007 \t Đơn  ".into());
        match self {
            Self::Format => Bindings {
                inputs: [
                    ("template".into(), opaque),
                    ("values".into(), Input::Variable(id("record"))),
                ]
                .into(),
                outputs: [("text".into(), id("text_out"))].into(),
            },
            Self::Regex => Bindings {
                inputs: [("text".into(), opaque.clone()), ("pattern".into(), opaque)].into(),
                outputs: [("matches".into(), id("list_out"))].into(),
            },
        }
    }

    fn editor(self) -> EditorSession {
        let declarations = [
            ("first", Scope::Input, Scalar::Text),
            ("second", Scope::Input, Scalar::Text),
            ("local_text", Scope::Local, Scalar::Text),
            ("record", Scope::Input, Scalar::Record),
            ("text_out", Scope::Output, Scalar::Text),
            ("list_out", Scope::Local, Scalar::List),
        ]
        .map(|(key, scope, ty)| Variable {
            id: id(key),
            name: "Duplicate name".into(),
            scope,
            ty,
        });
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("flow"),
                REV,
                vec![Node::Action {
                    id: id("step"),
                    action: Action::catalog(self.action(), 1, self.bindings()).unwrap(),
                }],
                declarations.into(),
            )
            .unwrap(),
        )
    }

    fn imported(self) -> WorkflowDraft {
        let bytes = WorkflowDraft::new("Exact existing scalar synthetic", self.editor())
            .to_bytes()
            .unwrap();
        reopen(&bytes)
    }

    fn field(self, revision: u64, key: &str, value: Input) -> Command {
        set(
            revision,
            Binding::Field {
                action: self.action().into(),
                version: 1,
                change: Change::Input {
                    key: key.into(),
                    value: Some(value),
                },
            },
        )
    }
}

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn set(revision: u64, binding: Binding) -> Command {
    Command::SetBinding {
        workflow: id("flow"),
        revision,
        node_id: id("step"),
        binding,
    }
}

fn reopen(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("existing typed draft must reopen")
    };
    draft
}

fn escaped() -> Input {
    // A bounded synthetic scalar less than the limit before JSON escaping.
    Input::Text(String::from(char::from(34)).repeat(MAX_WORKFLOW_BYTES / 2))
}

fn assert_refused(mut draft: WorkflowDraft, command: Command) {
    let saved = draft.to_bytes().unwrap();
    let old_doc = draft.editor().document().clone();
    let old_state = draft.editor().history_state();
    let old_undo = draft.editor().undo_depth();
    let result = draft.dispatch(command);
    if result.is_ok() {
        assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooLarge)));
        eprintln!("unguarded persisted opaque Text edit succeeded but exact wire is TooLarge");
    }
    assert_eq!(result, Err(EditError::InvalidBinding));
    assert_eq!(draft.editor().document(), &old_doc);
    assert_eq!(draft.editor().history_state(), old_state);
    assert_eq!(draft.editor().undo_depth(), old_undo);
    assert_eq!(draft.to_bytes().unwrap(), saved);
}

#[test]
fn text_format_saved_template_refuses_oversized_escaped_wire() {
    let format = Family::Format;
    assert_refused(format.imported(), format.field(REV, "template", escaped()));
}

#[test]
fn text_regex_saved_pattern_refuses_oversized_escaped_wire() {
    let regex = Family::Regex;
    assert_refused(regex.imported(), regex.field(REV, "pattern", escaped()));
}

#[test]
fn text_regex_saved_source_refuses_oversized_escaped_wire() {
    let regex = Family::Regex;
    assert_refused(regex.imported(), regex.field(REV, "text", escaped()));
}

#[test]
fn text_format_complete_edit_refuses_invalid_wire_without_losing_prior_undo() {
    let format = Family::Format;
    let mut draft = format.imported();
    draft
        .dispatch(format.field(REV, "template", Input::Variable(id("second"))))
        .unwrap();
    assert_eq!(draft.editor().undo_depth(), 1);
    let mut proposed = format.bindings();
    proposed.inputs.insert("template".into(), escaped());
    let Action::Catalog(bound) = Action::catalog(format.action(), 1, proposed).unwrap() else {
        panic!("expected Format")
    };
    assert_refused(draft, set(REV + 1, Binding::Catalog(bound)));
}

#[test]
fn bounded_opaque_literals_and_declared_references_remain_atomic_and_exact() {
    for family in [Family::Format, Family::Regex] {
        let mut draft = family.imported();
        let original = draft.to_bytes().unwrap();
        let history = draft.editor().history_state();
        draft
            .dispatch(family.field(
                REV,
                family.primary(),
                family.bindings().inputs[family.primary()].clone(),
            ))
            .unwrap();
        assert_eq!(draft.to_bytes().unwrap(), original);
        assert_eq!(draft.editor().undo_depth(), 0);
        assert!(draft
            .dispatch(family.field(REV, family.primary(), Input::Variable(id("local_text"))))
            .is_err());
        assert_eq!(draft.to_bytes().unwrap(), original);
        for (i, value) in [
            Input::Text("  Đơn 0007 [\t\r\n  ".into()),
            Input::Variable(id("second")),
        ]
        .into_iter()
        .enumerate()
        {
            let revision = REV + i as u64;
            let command = family.field(revision, family.primary(), value.clone());
            draft.dispatch(command.clone()).unwrap();
            assert_eq!(draft.editor().undo_depth(), i + 1);
            let wire = draft.to_bytes().unwrap();
            assert_eq!(
                draft.dispatch(command),
                Err(EditError::StaleRevision {
                    expected: revision,
                    actual: revision + 1
                })
            );
            assert_eq!(draft.to_bytes().unwrap(), wire);
            let reopened = reopen(&wire);
            let [Node::Action {
                action: Action::Catalog(step),
                ..
            }] = reopened.editor().document().body()
            else {
                panic!("expected one typed action")
            };
            let mut expected = family.bindings();
            expected.inputs.insert(family.primary().into(), value);
            assert_eq!(step.bindings(), &expected);
            assert_eq!(reopened.to_bytes().unwrap(), wire);
        }
        for _ in 0..2 {
            draft.dispatch(Command::Undo).unwrap();
        }
        assert_eq!(
            draft.editor().document().body(),
            reopen(&original).editor().document().body()
        );
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), 0);
    }
}

#[test]
fn bare_editor_does_not_acquire_a_new_persistence_contract() {
    for family in [Family::Format, Family::Regex] {
        let mut editor = family.editor();
        editor
            .dispatch(family.field(REV, family.primary(), escaped()))
            .unwrap();
        assert_eq!(editor.document().revision(), REV + 1);
        assert_eq!(editor.undo_depth(), 1);
    }
}
