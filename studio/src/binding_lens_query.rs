//! On-demand authored variable references. Only supported form fields can
//! open Properties; a declared JSON destination is a read-only hint.
//! Both arms of an If are visited. No runtime values are inspected.

use super::portable_json_draft::declares_output;
use crate::catalog::{Entry, Locale, binding_entry, binding_label, fold_search};
use crate::model::Draft;
use lensweft_catalog::{Field, Role};
use lensweft_editor::{Action, Bindings, Id, Input, Node, Variable};
use std::collections::HashMap;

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
    Body,
    Then,
    Else,
    Try,
    Catch,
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
    pub(super) field_total: usize,
    pub(super) fields_before_page: usize,
    pub(super) typed_if_conditions: usize,
    /// Loops that repeat over this list, or declare it as their item.
    pub(super) loops: usize,
    /// Steps that give this to a subflow, or get it from one.
    pub(super) calls: usize,
    /// Steps that use it in a way that has no row above, such as the two tables
    /// of a Join. The declaration page's rows, or the first few for a field visit.
    pub(super) steps: Vec<StepUse>,
    pub(super) more_steps: usize,
    pub(super) json_declared_target: bool,
    pub(super) extract_json_declared_target: bool,
    origin_branch: Option<BranchKey>,
    branch_only: bool,
    page: usize,
}

impl Lens {
    pub(super) fn shown_count(&self) -> usize {
        self.uses.len()
            + if matches!(&self.origin, Origin::Variables) {
                self.steps.len()
            } else {
                0
            }
    }

    pub(super) fn page(&self) -> usize {
        self.page
    }

    pub(super) fn pages(&self) -> usize {
        self.total.div_ceil(ROW_LIMIT).max(1)
    }

    pub(super) fn shown_range(&self) -> (usize, usize) {
        let start = self.page * ROW_LIMIT;
        (
            start + usize::from(self.shown_count() != 0),
            start + self.shown_count(),
        )
    }

    pub(super) fn adjacent_page(&self, next: bool) -> Option<usize> {
        if next {
            self.page.checked_add(1).filter(|&page| page < self.pages())
        } else {
            self.page.checked_sub(1)
        }
    }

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

/// A step that reads or fills the variable, whatever its form looks like.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct StepUse {
    pub(super) node: Id,
    pub(super) ordinal: usize,
    pub(super) reads: bool,
    pub(super) writes: bool,
}

// Retain only stable identity and catalog metadata, never an action payload.
#[derive(Clone)]
pub(super) struct Usage {
    pub(super) node: Id,
    /// One-based position among all steps in authored order.
    pub(super) ordinal: usize,
    pub(super) entry: &'static Entry,
    pub(super) field_index: usize,
    pub(super) branch: Option<BranchLocation>,
}

/// One authored occurrence in the same Field Lens origin and explicit scope.
/// The UI owns this receipt only while its live DraftPin and visit survive.
#[derive(Clone)]
pub(super) struct FieldOccurrenceBookmark {
    workflow: Id,
    revision: u64,
    field_node: Id,
    field_index: usize,
    entry: &'static Entry,
    declaration: Id,
    origin_branch: Option<BranchKey>,
    branch_only: bool,
    page: usize,
    usage: Usage,
}

impl FieldOccurrenceBookmark {
    pub(super) fn restore(&self, draft: &Draft, lens: &Lens) -> Option<(Lens, usize)> {
        let Origin::Field { node, index, entry } = &lens.origin else {
            return None;
        };
        if self.workflow != lens.workflow
            || self.revision != lens.revision
            || &self.field_node != node
            || self.field_index != *index
            || !std::ptr::eq(self.entry, *entry)
            || self.declaration != lens.variable.id
            || self.origin_branch != lens.origin_branch
            || self.branch_only != lens.branch_only
        {
            return None;
        }
        let page = inspect_lens_page(draft, lens, self.page)?;
        let use_at = page.uses.iter().position(|usage| {
            usage.node == self.usage.node
                && usage.ordinal == self.usage.ordinal
                && std::ptr::eq(usage.entry, self.usage.entry)
                && usage.field_index == self.usage.field_index
        })?;
        Some((page, use_at))
    }
}

impl Lens {
    pub(super) fn bookmark_field_use(&self, selected: usize) -> Option<FieldOccurrenceBookmark> {
        let Origin::Field { node, index, entry } = &self.origin else {
            return None;
        };
        Some(FieldOccurrenceBookmark {
            workflow: self.workflow.clone(),
            revision: self.revision,
            field_node: node.clone(),
            field_index: *index,
            entry,
            declaration: self.variable.id.clone(),
            origin_branch: self.origin_branch.clone(),
            branch_only: self.branch_only,
            page: self.page,
            usage: self.uses.get(selected)?.clone(),
        })
    }
}

/// An opposite directed field on the same selected action, not a new
/// reference candidate. Ambiguous multi-binding actions get no pair.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct PairedField {
    index: usize,
    declaration: Id,
}

pub(super) fn paired_field(draft: &Draft, lens: &Lens) -> Option<PairedField> {
    let Origin::Field { index, entry, node } = &lens.origin else {
        return None;
    };
    if !lens.is_current(draft) {
        return None;
    }
    let Node::Action { action, .. } = draft.selected_node()? else {
        return None;
    };
    let (current_entry, bindings) = form(action)?;
    if !std::ptr::eq(current_entry, *entry) {
        return None;
    }
    let opposite = match entry.fields().nth(*index)?.role {
        Role::Input => Role::Output,
        Role::Output => Role::Input,
        _ => return None,
    };
    let mut other = None;
    for (i, field) in entry.fields().enumerate() {
        if i == *index {
            continue;
        }
        let Some(id) = reference(bindings, field) else {
            continue;
        };
        let Some(variable) = draft
            .document()
            .variables()
            .iter()
            .find(|var| &var.id == id)
        else {
            continue;
        };
        if !authored_reference(draft, node, entry, field, variable) {
            continue;
        }
        if other.is_some() || field.role != opposite || variable.id == lens.variable.id {
            return None;
        }
        other = Some(PairedField {
            index: i,
            declaration: variable.id.clone(),
        });
    }
    other
}

pub(super) fn inspect_paired_field(
    draft: &Draft,
    lens: &Lens,
    offered: &PairedField,
) -> Option<Lens> {
    if paired_field(draft, lens).as_ref()? != offered {
        return None;
    }
    let Origin::Field { node, entry, .. } = &lens.origin else {
        return None;
    };
    let variable = inspectable_variable(draft, offered.index)?;
    if variable.id != offered.declaration {
        return None;
    }
    let branch = if lens.branch_only {
        Some(lens.origin_branch.as_ref()?)
    } else {
        None
    };
    let paired = collect(
        draft,
        variable,
        Origin::Field {
            node: node.clone(),
            index: offered.index,
            entry,
        },
        branch,
        0,
    );
    (paired.origin_branch == lens.origin_branch && !paired.uses.is_empty()).then_some(paired)
}

pub(super) struct FoundUsage {
    pub(super) node: Id,
    pub(super) ordinal: usize,
    pub(super) entry: &'static Entry,
    pub(super) field_index: usize,
    pub(super) page: usize,
    pub(super) row: usize,
}

impl FoundUsage {
    pub(super) fn matches(&self, usage: &Usage) -> bool {
        self.node == usage.node
            && self.ordinal == usage.ordinal
            && self.field_index == usage.field_index
            && std::ptr::eq(self.entry, usage.entry)
    }
}

#[derive(Default)]
pub(super) struct FoundUses {
    pub(super) rows: Vec<FoundUsage>,
    pub(super) total: usize,
}

struct FindProjection<'a> {
    needle: &'a str,
    locale: Locale,
    found: FoundUses,
    matching_fields: HashMap<(&'static str, u32, usize), bool>,
}

impl FindProjection<'_> {
    fn record(
        &mut self,
        node: &Id,
        ordinal: usize,
        entry: &'static Entry,
        field_index: usize,
        field: &Field,
        occurrence: usize,
    ) {
        let matches = self
            .matching_fields
            .entry((entry.id, entry.version, field_index))
            .or_insert_with(|| {
                let action = self.locale.label(entry.title);
                binding_label(entry.id, field).is_some_and(|label| {
                    fold_search(action).contains(self.needle)
                        || fold_search(self.locale.label(label)).contains(self.needle)
                })
            });
        if !*matches {
            return;
        }
        self.found.total += 1;
        if self.found.rows.len() < ROW_LIMIT {
            self.found.rows.push(FoundUsage {
                node: node.clone(),
                ordinal,
                entry,
                field_index,
                page: occurrence / ROW_LIMIT,
                row: occurrence % ROW_LIMIT,
            });
        }
    }
}

/// Search the same bounded authored projection, not just the visible page.
/// Never index binding values, literal text, variable names or node payloads.
pub(super) fn find_lens_uses(
    draft: &Draft,
    lens: &Lens,
    needle: &str,
    locale: Locale,
) -> Option<FoundUses> {
    if !matches!(&lens.origin, Origin::Field { .. }) || needle.is_empty() {
        return None;
    }
    let mut projection = FindProjection {
        needle,
        locale,
        found: FoundUses::default(),
        matching_fields: HashMap::new(),
    };
    inspect_page_with_find(draft, lens, 0, Some(&mut projection))?;
    Some(projection.found)
}

fn form(action: &Action) -> Option<(&'static Entry, &Bindings)> {
    let Action::Catalog(node) = action else {
        return None;
    };
    Some((binding_entry(action)?, node.bindings()))
}

/// Whether the step reads the variable, also inside its settings, and whether
/// it fills it.
fn touches(action: &Action, id: &Id) -> (bool, bool) {
    let Action::Catalog(node) = action else {
        return (false, false);
    };
    let bindings = node.bindings();
    let mut inputs = bindings.inputs.values();
    let reads = inputs.any(|input| matches!(input, Input::Variable(one) if one == id))
        || node.rule_variables().iter().any(|(one, _)| one == id);
    (reads, bindings.outputs.values().any(|one| one == id))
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

// A saved Text source can depend on a previous producer. The generic
// field check only admits workflow inputs, so ask Editor at this exact node.
fn authored_reference(
    draft: &Draft,
    node: &Id,
    entry: &Entry,
    field: &Field,
    variable: &Variable,
) -> bool {
    if variable.validate_reference(field).is_ok() {
        return true;
    }
    if field.role != Role::Input
        || field.key != "text"
        || variable.ty != lensweft_editor::Scalar::Text
    {
        return false;
    }
    let doc = draft.document();
    let target = lensweft_editor::PriorTextTarget::Saved {
        workflow: doc.id(),
        revision: doc.revision(),
        node,
    };
    draft
        .editor()
        .prior_produced_text_sources(target, entry.id, entry.version, field, None)
        .is_ok_and(|ids| ids.contains(&&variable.id))
}

pub(super) fn inspectable_variable(draft: &Draft, field_index: usize) -> Option<&Variable> {
    let Node::Action { action, .. } = draft.selected_node()? else {
        return None;
    };
    let (entry, bindings) = form(action)?;
    let field = entry.fields().nth(field_index)?;
    let id = reference(bindings, field)?;
    let variable = draft.document().variables().iter().find(|v| &v.id == id)?;
    authored_reference(draft, draft.selected.as_ref()?, entry, field, variable).then_some(variable)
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
    Some(collect(draft, variable, origin, None, 0))
}

/// Re-resolve a bounded authoring context, never filter the already truncated
/// list. Global step ordinals stay comparable in both scope modes.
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
        0,
    );
    (current.origin_branch.as_ref() == Some(branch)).then_some(current)
}

// Opening from Variables requires no selected step. An empty result means
// only that no supported field refers to this declaration, not that removal is safe.
pub(super) fn inspect_declaration(draft: &Draft, id: &Id) -> Option<Lens> {
    let variable = draft.document().variables().iter().find(|v| &v.id == id)?;
    Some(collect(draft, variable, Origin::Variables, None, 0))
}

/// Resolve one bounded window of the same validated declaration and scope.
/// Never activate an index against a different page or a changed draft.
pub(super) fn inspect_lens_page(draft: &Draft, lens: &Lens, page: usize) -> Option<Lens> {
    inspect_page_with_find(draft, lens, page, None)
}

fn inspect_page_with_find(
    draft: &Draft,
    lens: &Lens,
    page: usize,
    search: Option<&mut FindProjection<'_>>,
) -> Option<Lens> {
    if page >= lens.pages() || !lens.is_current(draft) {
        return None;
    }
    let origin = match &lens.origin {
        Origin::Variables => Origin::Variables,
        Origin::Field { node, index, entry } => Origin::Field {
            node: node.clone(),
            index: *index,
            entry,
        },
    };
    let variable = draft
        .document()
        .variables()
        .iter()
        .find(|variable| variable.id == lens.variable.id)?;
    let branch = if lens.branch_only {
        Some(lens.origin_branch.as_ref()?)
    } else {
        None
    };
    let next = collect_with_find(draft, variable, origin, branch, page, search);
    (next.total == lens.total
        && next.field_total == lens.field_total
        && next.typed_if_conditions == lens.typed_if_conditions
        && next.loops == lens.loops
        && next.calls == lens.calls
        && (matches!(&lens.origin, Origin::Variables) || next.steps == lens.steps)
        && next.origin_branch == lens.origin_branch
        && page < next.pages())
    .then_some(next)
}

fn collect(
    draft: &Draft,
    variable: &Variable,
    origin: Origin,
    branch: Option<&BranchKey>,
    page: usize,
) -> Lens {
    collect_with_find(draft, variable, origin, branch, page, None)
}

fn record_step_use(
    steps: &mut Vec<StepUse>,
    more_steps: &mut usize,
    total: &mut usize,
    skip: usize,
    declaration: bool,
    step: StepUse,
) {
    if declaration {
        *total += 1;
        if *total > skip && *total - skip <= ROW_LIMIT {
            steps.push(step);
        }
    } else if steps.len() < ROW_LIMIT {
        steps.push(step);
    } else {
        *more_steps += 1;
    }
}

fn collect_with_find(
    draft: &Draft,
    variable: &Variable,
    origin: Origin,
    branch: Option<&BranchKey>,
    page: usize,
    mut search: Option<&mut FindProjection<'_>>,
) -> Lens {
    enum Walk<'a> {
        Nodes(&'a [Node]),
        Enter(&'a [Node], &'a Id, BranchArm),
        Leave,
    }

    let document = draft.document();
    let mut uses = Vec::new();
    let skip = page.saturating_mul(ROW_LIMIT);
    let mut total = 0;
    let mut field_total = 0;
    let mut fields_before_page = 0;
    let declaration = matches!(&origin, Origin::Variables);
    let mut typed_if_conditions = 0;
    let mut loops = 0;
    let mut calls = 0;
    let mut steps = Vec::new();
    let mut more_steps = 0;
    let mut json_declared_target = false;
    let mut extract_json_declared_target = false;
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
        ordinal += 1;
        // A structural step has no editable field. Count it once per
        // declaration, even if several arguments refer to the same ID.
        let mut record_declaration = |reads, writes| {
            if declaration {
                record_step_use(
                    &mut steps,
                    &mut more_steps,
                    &mut total,
                    skip,
                    declaration,
                    StepUse {
                        node: node.id().clone(),
                        ordinal,
                        reads,
                        writes,
                    },
                );
            }
        };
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
            Node::Try {
                id,
                body,
                catch_body,
                ..
            } => {
                pending.push(Walk::Enter(catch_body, id, BranchArm::Catch));
                pending.push(Walk::Enter(body, id, BranchArm::Try));
            }
            Node::ForEach {
                id, items, body, ..
            } => {
                if (branch.is_none() || arms.last().is_some_and(|(_, _, active)| *active))
                    && std::iter::once(items)
                        .chain(node.loop_locals())
                        .any(|id| *id == variable.id)
                {
                    loops += 1;
                    if *items == variable.id {
                        record_declaration(true, false);
                    }
                }
                pending.push(Walk::Enter(body, id, BranchArm::Body));
            }
            Node::IfV2 {
                id,
                condition,
                then_body,
                else_body,
            } => {
                if (branch.is_none() || arms.last().is_some_and(|(_, _, active)| *active))
                    && condition.variables().contains(&&variable.id)
                {
                    // Count a real conditioned read without adding an editable Catalog row.
                    typed_if_conditions += 1;
                    record_declaration(true, false);
                }
                pending.push(Walk::Enter(else_body, id, BranchArm::Else));
                pending.push(Walk::Enter(then_body, id, BranchArm::Then));
            }
            Node::Control { .. } => {}
            Node::Call {
                inputs, outputs, ..
            } => {
                if branch.is_some() && !arms.last().is_some_and(|(_, _, active)| *active) {
                    continue;
                }
                let reads = inputs
                    .values()
                    .flat_map(Input::call_sources)
                    .any(|id| *id == variable.id);
                let writes = outputs.values().any(|id| *id == variable.id);
                if reads || writes {
                    calls += 1;
                    record_declaration(reads, writes);
                }
            }
            Node::Action { id, action } => {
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
                let json = declares_output(node, variable);
                json_declared_target |= json;
                // Reuse the exact typed Extract shape, but retain only a bit.
                // No value, path, row, ordinal or activation belongs to this hint.
                let extract =
                    super::typed_json_binding::selected(node, std::slice::from_ref(variable))
                        .is_some();
                extract_json_declared_target |= extract;
                let (mut reads, mut writes) = touches(action, &variable.id);
                writes &= !json && !extract;
                let shown = form(action);
                let rows = shown.iter().flat_map(|(entry, bindings)| {
                    entry
                        .fields()
                        .filter(|field| reference(bindings, field) == Some(&variable.id))
                        .filter(|field| authored_reference(draft, id, entry, field, variable))
                });
                for field in rows {
                    reads &= field.role != Role::Input;
                    writes &= field.role != Role::Output;
                }
                if reads || writes {
                    record_step_use(
                        &mut steps,
                        &mut more_steps,
                        &mut total,
                        skip,
                        declaration,
                        StepUse {
                            node: id.clone(),
                            ordinal,
                            reads,
                            writes,
                        },
                    );
                }
                let Some((entry, bindings)) = shown else {
                    continue;
                };
                for (field_index, field) in entry.fields().enumerate() {
                    if reference(bindings, field) == Some(&variable.id)
                        && authored_reference(draft, id, entry, field, variable)
                    {
                        if let Some(search) = search.as_deref_mut() {
                            search.record(id, ordinal, entry, field_index, field, total);
                        }
                        total += 1;
                        field_total += 1;
                        if total <= skip {
                            fields_before_page += 1;
                        }
                        if total > skip && total - skip <= ROW_LIMIT {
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
        field_total,
        fields_before_page,
        typed_if_conditions,
        loops,
        calls,
        steps,
        more_steps,
        json_declared_target,
        extract_json_declared_target,
        origin_branch,
        branch_only: branch.is_some(),
        page,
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
    fn declaration_pages_count_read_only_uses_and_keep_real_zero() {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        let OpenedWorkflow::Editable(example) =
            decode(include_bytes!("../samples/start-list.lwflow")).unwrap()
        else {
            panic!("list example must be editable");
        };
        let source = example.editor().document();
        let mut nodes = source.body().to_vec();
        let Node::ForEach { body, .. } = &mut nodes[1] else {
            panic!("list example must have a loop");
        };
        let Node::Action { action, .. } = &body[0] else {
            panic!("loop must log its item");
        };
        let action = action.clone();
        *body = (0..=ROW_LIMIT)
            .map(|i| Node::Action {
                id: id(&format!("log_{i}")),
                action: action.clone(),
            })
            .collect();
        let document = WorkflowDocument::with_variables(
            source.id().clone(),
            source.revision(),
            nodes,
            source.variables().to_vec(),
        )
        .unwrap();
        let example = Draft::new(WorkflowDraft::new("List", EditorSession::new(document)));
        let first = inspect_declaration(&example, &id("name")).unwrap();
        assert_eq!((first.total, first.shown_range()), (65, (1, 64)));
        assert!(first.uses.is_empty());
        assert_eq!(first.steps[0].ordinal, 3);
        let second = inspect_lens_page(&example, &first, 1).unwrap();
        assert_eq!((second.total, second.shown_range()), (65, (65, 65)));
        assert!(second.uses.is_empty());
        assert_eq!(second.steps[0].node, id("log_64"));
        assert_eq!(second.steps[0].ordinal, 67);
        assert!(inspect_lens_page(&example, &second, 2).is_none());
        let empty = inspect_declaration(&draft(vec![]), &id("temp")).unwrap();
        assert_eq!((empty.total, empty.shown_range()), (0, (0, 0)));
    }

    #[test]
    fn declaration_pages_count_if_and_call_once_per_step_and_exact_id() {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::json;

        let flag = json!({"kind":"variable","id":"flag"});
        let mut body: Vec<_> = (0..ROW_LIMIT)
            .map(|i| {
                json!({"kind":"if","version":2,"id":format!("if_{i}"),
                "condition":flag,"then":[],"else":[]})
            })
            .collect();
        body.push(
            json!({"kind":"call","version":1,"id":"call","subflow":"sub",
            "inputs":{"given":flag,"again":flag,"note":{"kind":"text_parts","parts":[
                {"kind":"text","id":"team"},{"kind":"literal","value":"{other}"},
                {"kind":"text","id":"team"}]}},"outputs":{"made":"result"}}),
        );
        let wire = json!({
            "schema_version":1,"workflow_id":"main","name":"Main","revision":0,
            "variables":[
                {"id":"flag","name":"Flag","type":"Boolean","scope":"input"},
                {"id":"other","name":"Flag","type":"Boolean","scope":"input"},
                {"id":"team","name":"Team","type":"Text","scope":"input"},
                {"id":"result","name":"Result","type":"Text","scope":"output"}],
            "resources":[],"layout":{"positions":{}},"body":body,
            "subflows":[{"id":"sub","name":"Sub","layout":{"positions":{}},
                "variables":[
                    {"id":"given","name":"Given","type":"Boolean","scope":"input"},
                    {"id":"again","name":"Again","type":"Boolean","scope":"input"},
                    {"id":"note","name":"Note","type":"Text","scope":"input"},
                    {"id":"made","name":"Made","type":"Text","scope":"output"}],
                "body":[{"kind":"action","id":"inside","action":"text.trim","version":1,
                    "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":" x "}}},
                    "outputs":{"text":"made"}}]}]
        });
        let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("editable subflow fixture");
        };
        let document = flow.editor().document();
        let used = super::super::data_page::uses(document);
        assert_eq!(used[&id("team")].readers.len(), 1);
        assert_eq!(used[&id("team")].readers[0].id(), &id("call"));
        assert!(!used.contains_key(&id("other")));
        let references = super::super::in_memory_run::referenced(document.body());
        assert_eq!(references, [id("flag"), id("team")].into());
        let draft = Draft::new(flow);
        let team = inspect_declaration(&draft, &id("team")).unwrap();
        assert_eq!((team.total, team.calls), (1, 1));
        let first = inspect_declaration(&draft, &id("flag")).unwrap();
        assert_eq!((first.typed_if_conditions, first.calls), (64, 1));
        assert_eq!((first.total, first.shown_range()), (65, (1, 64)));
        assert_eq!(first.field_total, 0);
        assert_eq!(first.steps[63].node, id("if_63"));
        assert!(first.steps.iter().all(|step| step.reads && !step.writes));
        let last = inspect_lens_page(&draft, &first, 1).unwrap();
        assert_eq!(last.shown_range(), (65, 65));
        let output = inspect_declaration(&draft, &id("result")).unwrap();
        assert_eq!(output.total, 1);
        for (lens, reads) in [(&last, true), (&output, false)] {
            assert!(lens.uses.is_empty());
            assert_eq!(
                lens.steps,
                [StepUse {
                    node: id("call"),
                    ordinal: 65,
                    reads,
                    writes: !reads,
                }]
            );
        }
        assert_eq!(inspect_declaration(&draft, &id("other")).unwrap().total, 0);
    }

    #[test]
    fn text_input_reading_an_earlier_step_result_is_one_exact_use() {
        // First step writes `dest`; the second reads it and writes `temp`.
        let Node::Action { id: second, .. } = trim("second") else {
            unreachable!()
        };
        let reader = Node::Action {
            id: second,
            action: Action::catalog(
                "text.trim",
                1,
                Bindings {
                    inputs: [("text".into(), Input::Variable(id("dest")))].into(),
                    outputs: [("text".into(), id("temp"))].into(),
                },
            )
            .unwrap(),
        };
        let mut draft = draft(vec![trim("first"), reader]);
        draft.selected = Some(id("second"));
        let lens = inspect(&draft, 0).expect("the earlier result is inspectable");
        assert_eq!(lens.variable.id, id("dest"));
        assert_eq!(
            lens.uses
                .iter()
                .map(|usage| usage.node.as_str())
                .collect::<Vec<_>>(),
            ["first", "second"]
        );
        // Local and Output pair on the same step, so the lens can switch side.
        let paired = paired_field(&draft, &lens).expect("own destination");
        assert_eq!(
            inspect_paired_field(&draft, &lens, &paired)
                .unwrap()
                .variable
                .id,
            id("temp")
        );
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
                (2, "first", "text.trim", 0),
                (5, "replace", "text.replace", 0),
                (5, "replace", "text.replace", 1),
                (6, "last", "text.trim", 0),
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
