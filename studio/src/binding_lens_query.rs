//! On-demand variable references in Studio-supported Action fields only.
//! Both arms of an If contribute authored bindings; conditions, opaque
//! actions and runtime values are outside this projection.

use crate::catalog::{Entry, binding_entry};
use crate::model::Draft;
use lensweft_catalog::{Field, Role};
use lensweft_editor::{Action, Bindings, Id, Input, Node, Variable};

const ROW_LIMIT: usize = 64;

pub(super) struct Lens {
    pub(super) workflow: Id,
    pub(super) revision: u64,
    pub(super) source: Id,
    pub(super) field_index: usize,
    pub(super) variable: Variable,
    pub(super) uses: Vec<Usage>,
    pub(super) total: usize,
}

impl Lens {
    pub(super) fn is_current(&self, draft: &Draft) -> bool {
        draft.document().id() == &self.workflow
            && draft.document().revision() == self.revision
            && draft.selected.as_ref() == Some(&self.source)
            && inspectable_variable(draft, self.field_index) == Some(&self.variable)
    }
}

// Retain only stable identity and catalog metadata, never an action payload.
pub(super) struct Usage {
    pub(super) node: Id,
    /// One-based position among all Action nodes in document order.
    pub(super) ordinal: usize,
    pub(super) entry: &'static Entry,
    pub(super) field_index: usize,
}

fn form(action: &Action) -> Option<(&'static Entry, &Bindings)> {
    let Action::Catalog(node) = action else {
        return None;
    };
    Some((binding_entry(action)?, node.bindings()))
}

// Inputs and outputs may share the same key (e.g. text.trim).
fn reference<'a>(bindings: &'a Bindings, field: &Field) -> Option<&'a Id> {
    match field.role {
        Role::Input => match bindings.inputs.get(field.key)? {
            Input::Variable(id) => Some(id),
            _ => None,
        },
        Role::Output => bindings.outputs.get(field.key),
        _ => None,
    }
}

pub(super) fn inspectable_variable(draft: &Draft, field_index: usize) -> Option<&Variable> {
    let Node::Action { action, .. } = draft.selected_node()? else {
        return None;
    };
    let (entry, bindings) = form(action)?;
    let field = entry.fields().nth(field_index)?;
    let id = reference(bindings, field)?;
    let variable = draft.document().variables().iter().find(|v| &v.id == id)?;
    variable.validate_reference(field).ok()?;
    Some(variable)
}

pub(super) fn inspect(draft: &Draft, field_index: usize) -> Option<Lens> {
    let variable = inspectable_variable(draft, field_index)?;
    let document = draft.document();
    let mut uses = Vec::new();
    let mut total = 0;
    let mut ordinal = 0;
    // Keep only pending slices (space proportional to nesting depth), and
    // count past the display limit so a truncated list is never called complete.
    let mut pending = vec![document.body()];
    while let Some(nodes) = pending.pop() {
        let Some((node, rest)) = nodes.split_first() else {
            continue;
        };
        if !rest.is_empty() {
            pending.push(rest);
        }
        match node {
            Node::If {
                then_body,
                else_body,
                ..
            } => {
                pending.push(else_body);
                pending.push(then_body);
            }
            Node::Action { id, action } => {
                ordinal += 1;
                let Some((entry, bindings)) = form(action) else {
                    continue;
                };
                for (field_index, field) in entry.fields().enumerate() {
                    if reference(bindings, field) == Some(&variable.id)
                        && variable.validate_reference(field).is_ok()
                    {
                        total += 1;
                        if uses.len() < ROW_LIMIT {
                            uses.push(Usage {
                                node: id.clone(),
                                ordinal,
                                entry,
                                field_index,
                            });
                        }
                    }
                }
            }
        }
    }
    Some(Lens {
        workflow: document.id().clone(),
        revision: document.revision(),
        source: draft.selected.clone()?,
        field_index,
        variable: variable.clone(),
        uses,
        total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_editor::workflow::WorkflowDraft;
    use lensweft_editor::{EditorSession, Scalar, Scope, WorkflowDocument};

    fn id(s: &str) -> Id {
        Id::new(s).unwrap()
    }

    fn trim(node: &str) -> Node {
        let bindings = Bindings {
            inputs: [("text".into(), Input::Variable(id("src")))].into(),
            outputs: [("text".into(), id("dest"))].into(),
        };
        Node::Action {
            id: id(node),
            action: Action::catalog("text.trim", 1, bindings).unwrap(),
        }
    }

    fn draft(body: Vec<Node>) -> Draft {
        let vars = [
            ("src", Scope::Input),
            ("dest", Scope::Output),
            ("temp", Scope::Local),
        ]
        .map(|(key, scope)| Variable {
            id: id(key),
            name: "Result".into(),
            ty: Scalar::Text,
            scope,
        });
        let doc = WorkflowDocument::with_variables(id("flow"), 7, body, vars.into()).unwrap();
        Draft::new(WorkflowDraft::new("Test", EditorSession::new(doc)))
    }

    #[test]
    fn follows_ids_not_names_or_literal_text_across_both_arms() {
        let replace = Node::Action {
            id: id("replace"),
            action: Action::catalog(
                "text.replace",
                1,
                Bindings {
                    inputs: [
                        ("text".into(), Input::Variable(id("src"))),
                        ("from".into(), Input::Variable(id("src"))),
                        ("to".into(), Input::Text("src".into())),
                    ]
                    .into(),
                    outputs: [("text".into(), id("temp"))].into(),
                },
            )
            .unwrap(),
        };
        let mut d = draft(vec![
            Node::If {
                id: id("test"),
                condition: true,
                then_body: vec![trim("first")],
                else_body: vec![Node::If {
                    id: id("nested"),
                    condition: false,
                    then_body: vec![Node::Action {
                        id: id("note"),
                        action: Action::Log {
                            message: "src".into(),
                        },
                    }],
                    else_body: vec![replace],
                }],
            },
            trim("last"),
        ]);
        d.selected = Some(id("replace"));
        let lens = inspect(&d, 0).unwrap();
        assert_eq!(lens.variable.id, id("src"));
        assert_eq!(lens.total, 4);
        let rows: Vec<_> = lens
            .uses
            .iter()
            .map(|u| (u.ordinal, u.node.as_str(), u.entry.id, u.field_index))
            .collect();
        assert_eq!(
            rows,
            [
                (1, "first", "text.trim", 0),
                (3, "replace", "text.replace", 0),
                (3, "replace", "text.replace", 1),
                (4, "last", "text.trim", 0),
            ]
        );
        assert!(inspect(&d, 2).is_none());
        let local = inspect(&d, 3).unwrap();
        assert_eq!(local.variable.scope, Scope::Local);
        assert_eq!(local.total, 1);
        assert_eq!(local.uses[0].field_index, 3);
        d.selected = Some(id("first"));
        let output = inspect(&d, 1).unwrap();
        assert_eq!(output.variable.id, id("dest"));
        assert_eq!(output.total, 2);
        assert!(output.uses.iter().all(|u| u.field_index == 1));
        assert_eq!(d.editor().undo_depth(), 0);
    }

    #[test]
    fn rejects_missing_fields_and_stale_selection_or_revision() {
        let mut d = draft(vec![trim("start")]);
        assert!(inspect(&d, 0).is_none());
        d.selected = Some(id("start"));
        assert!(inspect(&d, usize::MAX).is_none());
        let lens = inspect(&d, 0).unwrap();
        assert!(lens.is_current(&d));
        let mut replacement = draft(vec![Node::Action {
            id: id("start"),
            action: Action::Log {
                message: "changed".into(),
            },
        }]);
        replacement.selected = d.selected.clone();
        assert!(!lens.is_current(&replacement));
        d.selected = None;
        assert!(!lens.is_current(&d));
        d.selected = Some(id("start"));
        d.insert(
            &d.target_after_selection(),
            &crate::catalog::LOG,
            "temporary",
        )
        .unwrap();
        assert!(inspect(&d, 0).is_none());
        d.undo().unwrap();
        d.selected = Some(id("start"));
        assert!(!lens.is_current(&d));
    }

    #[test]
    fn row_limit_never_hides_the_total_or_changes_document_order() {
        let mut d = draft((0..65).map(|i| trim(&format!("step{i}"))).collect());
        d.selected = Some(id("step64"));
        let lens = inspect(&d, 0).unwrap();
        assert_eq!(lens.total, 65);
        assert_eq!(lens.uses.len(), 64);
        assert_eq!(lens.uses[0].node, id("step0"));
        assert_eq!(lens.uses[63].node, id("step63"));
    }
}
