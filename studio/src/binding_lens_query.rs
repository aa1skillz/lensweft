//! On-demand authored variable references. Only supported form fields get
//! navigable rows; a declared JSON destination is a read-only hint.
//! Both arms of an If are visited. No runtime values are inspected.

use super::portable_json_draft::declares_output;
use crate::catalog::{Entry, binding_entry};
use crate::model::Draft;
use lensweft_catalog::{Field, Role};
use lensweft_editor::{Action, Bindings, Id, Input, Node, Variable};

const ROW_LIMIT: usize = 64;

pub(super) enum Origin {
    Field {
        node: Id,
        index: usize,
        entry: &'static Entry,
    },
    Variables,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BranchArm {
    Then,
    Else,
}

#[derive(Clone, PartialEq, Eq)]
struct BranchKey {
    owner: Id,
    arm: BranchArm,
}

#[derive(Clone, Copy)]
pub(super) struct BranchLocation {
    pub(super) nearest: BranchArm,
    pub(super) enclosing: Option<BranchArm>,
    pub(super) depth: usize,
}

pub(super) struct Lens {
    pub(super) workflow: Id,
    pub(super) revision: u64,
    pub(super) origin: Origin,
    pub(super) variable: Variable,
    pub(super) uses: Vec<Usage>,
    pub(super) total: usize,
    pub(super) json_declared_target: bool,
    origin_branch: Option<BranchKey>,
    branch_only: bool,
}

impl Lens {
    pub(super) fn can_limit_to_branch(&self) -> bool {
        self.origin_branch.is_some()
    }

    pub(super) fn branch_only(&self) -> bool {
        self.branch_only
    }

    pub(super) fn is_current(&self, draft: &Draft) -> bool {
        draft.document().id() == &self.workflow
            && draft.document().revision() == self.revision
            && match &self.origin {
                Origin::Field { node, index, entry } => {
                    draft.selected.as_ref() == Some(node)
                        && matches!(draft.selected_node(), Some(Node::Action { action, .. })
                            if action.id() == entry.id && action.version() == entry.version)
                        && inspectable_variable(draft, *index) == Some(&self.variable)
                }
                Origin::Variables => draft.document().variables().contains(&self.variable),
            }
    }
}

// Retain only stable identity and catalog metadata, never an action payload.
pub(super) struct Usage {
    pub(super) node: Id,
    /// One-based position among all Action nodes in document order.
    pub(super) ordinal: usize,
    pub(super) entry: &'static Entry,
    pub(super) field_index: usize,
    pub(super) branch: Option<BranchLocation>,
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
    let Node::Action { action, id } = draft.selected_node()? else {
        return None;
    };
    let origin = Origin::Field {
        node: id.clone(),
        index: field_index,
        entry: binding_entry(action)?,
    };
    Some(collect(draft, variable, origin, None))
}

/// Re-resolve a bounded authoring context, never filter the already truncated
/// list. Global action ordinals stay comparable in both scope modes.
pub(super) fn inspect_in_origin_branch(draft: &Draft, lens: &Lens, enabled: bool) -> Option<Lens> {
    if !lens.is_current(draft) {
        return None;
    }
    let Origin::Field { node, index, entry } = &lens.origin else {
        return None;
    };
    let branch = lens.origin_branch.as_ref()?;
    let current = collect(
        draft,
        inspectable_variable(draft, *index)?,
        Origin::Field {
            node: node.clone(),
            index: *index,
            entry,
        },
        enabled.then_some(branch),
    );
    (current.origin_branch.as_ref() == Some(branch)).then_some(current)
}

// Opening from Variables requires no selected step. An empty result means
// only that no supported field refers to this declaration, not that removal is safe.
pub(super) fn inspect_declaration(draft: &Draft, id: &Id) -> Option<Lens> {
    let variable = draft.document().variables().iter().find(|v| &v.id == id)?;
    Some(collect(draft, variable, Origin::Variables, None))
}

fn collect(draft: &Draft, variable: &Variable, origin: Origin, branch: Option<&BranchKey>) -> Lens {
    enum Walk<'a> {
        Nodes(&'a [Node]),
        Enter(&'a [Node], &'a Id, BranchArm),
        Leave,
    }

    let document = draft.document();
    let mut uses = Vec::new();
    let mut total = 0;
    let mut json_declared_target = false;
    let mut ordinal = 0;
    let mut origin_branch = None;
    // Pending slices + open arms take space proportional to nesting depth.
    // Keep the inherited scope match with the stack; do not clone branch paths
    // into every retained row or traverse the same ancestry for each action.
    let mut arms: Vec<(&Id, BranchArm, bool)> = Vec::new();
    let mut pending = vec![Walk::Nodes(document.body())];
    while let Some(work) = pending.pop() {
        let nodes = match work {
            Walk::Enter(nodes, owner, arm) => {
                let within = branch
                    .is_none_or(|wanted| wanted.owner == *owner && wanted.arm == arm)
                    || arms.last().is_some_and(|(_, _, active)| *active);
                arms.push((owner, arm, within));
                pending.push(Walk::Leave);
                pending.push(Walk::Nodes(nodes));
                continue;
            }
            Walk::Leave => {
                arms.pop();
                continue;
            }
            Walk::Nodes(nodes) => nodes,
        };
        let Some((node, rest)) = nodes.split_first() else {
            continue;
        };
        if !rest.is_empty() {
            pending.push(Walk::Nodes(rest));
        }
        match node {
            Node::If {
                id,
                then_body,
                else_body,
                ..
            } => {
                pending.push(Walk::Enter(else_body, id, BranchArm::Else));
                pending.push(Walk::Enter(then_body, id, BranchArm::Then));
            }
            Node::Action { id, action } => {
                ordinal += 1;
                if matches!(&origin, Origin::Field { node, .. } if node == id) {
                    origin_branch = arms.last().map(|(owner, arm, _)| BranchKey {
                        owner: (*owner).clone(),
                        arm: *arm,
                    });
                }
                if branch.is_some() && !arms.last().is_some_and(|(_, _, active)| *active) {
                    continue;
                }
                // JSON binding metadata is not an editable form row, a run
                // result, or a claim that the branch can execute.
                json_declared_target |= declares_output(node, variable);
                let Some((entry, bindings)) = form(action) else {
                    continue;
                };
                for (field_index, field) in entry.fields().enumerate() {
                    if reference(bindings, field) == Some(&variable.id)
                        && variable.validate_reference(field).is_ok()
                    {
                        total += 1;
                        if uses.len() < ROW_LIMIT {
                            let location = arms.last().map(|(_, nearest, _)| BranchLocation {
                                nearest: *nearest,
                                enclosing: arms.iter().rev().nth(1).map(|(_, arm, _)| *arm),
                                depth: arms.len(),
                            });
                            uses.push(Usage {
                                node: id.clone(),
                                ordinal,
                                entry,
                                field_index,
                                branch: location,
                            });
                        }
                    }
                }
            }
        }
    }
    Lens {
        workflow: document.id().clone(),
        revision: document.revision(),
        origin,
        variable: variable.clone(),
        uses,
        total,
        json_declared_target,
        origin_branch,
        branch_only: branch.is_some(),
    }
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
    fn declaration_lens_needs_no_selection_and_never_resolves_a_display_name() {
        let mut d = draft(vec![trim("step")]);
        d.selected = None;
        let lens = inspect_declaration(&d, &id("src")).unwrap();
        assert!(lens.is_current(&d));
        assert!(matches!(lens.origin, Origin::Variables));
        assert_eq!(lens.total, 1);
        assert_eq!(lens.uses[0].field_index, 0);
        assert!(inspect_declaration(&d, &id("Result")).is_none());
        let empty = inspect_declaration(&d, &id("temp")).unwrap();
        assert_eq!(empty.total, 0);
        assert!(empty.uses.is_empty());
        d.insert(&d.target_after_selection(), &crate::catalog::LOG, "label")
            .unwrap();
        d.undo().unwrap();
        assert!(!lens.is_current(&d));
        assert!(!empty.is_current(&d));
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

    #[test]
    fn imported_json_destination_suppresses_no_writer_for_that_id_only() {
        let destination = Variable {
            id: id("known_json"),
            name: "Same name".into(),
            ty: Scalar::Json,
            scope: Scope::Local,
        };
        let other = Variable {
            id: id("other_json"),
            ..destination.clone()
        };
        let parse = Action::catalog(
            "data.parse_json",
            1,
            Bindings {
                inputs: [("text".into(), Input::Text(r#"{"private":}"#.into()))].into(),
                outputs: [("value".into(), destination.id.clone())].into(),
            },
        )
        .unwrap();
        let document = WorkflowDocument::with_variables(
            id("workflow"),
            9,
            vec![Node::If {
                id: id("choice"),
                condition: false,
                then_body: vec![Node::Action {
                    id: id("imported_parse"),
                    action: parse,
                }],
                else_body: vec![],
            }],
            vec![destination.clone(), other.clone()],
        )
        .unwrap();
        let draft = Draft::new(WorkflowDraft::new(
            "JSON declaration",
            EditorSession::new(document),
        ));
        let lens = inspect_declaration(&draft, &destination.id).unwrap();
        assert!(lens.is_current(&draft) && lens.json_declared_target);
        assert!(lens.uses.is_empty());
        assert_eq!(lens.total, 0);
        let untouched = inspect_declaration(&draft, &other.id).unwrap();
        assert!(!untouched.json_declared_target && untouched.uses.is_empty());
        assert_eq!(draft.document().revision(), 9);
    }
}
