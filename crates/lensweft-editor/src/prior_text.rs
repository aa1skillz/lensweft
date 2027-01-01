//! Definite-assignment admission for prior-produced values in the Editor.
//! Runtime V1 checks execution eligibility separately.
use super::subflow::{publish_call, Walk};
use super::workflow::browser;
use super::{
    all_nodes, Action, Binding, Branch, BranchStep, Change, Command, EditError, EditorSession, Id,
    IfV2Condition, IfV2Target, Input, InsertionSlot, Node, RowCell, Scalar, Scope, Variable,
    WorkflowDocument, MAX_ROW_CELLS,
};
use lensweft_catalog::{
    self as catalog, Effect, Field, FieldType, Kind, Role, TYPED_JOIN_VERSION, TYPED_TABLE_VERSION,
};
use std::collections::HashSet;

const LOG_SOURCE_TYPES: &[Scalar] = &[
    Scalar::Text,
    Scalar::Integer,
    Scalar::Boolean,
    Scalar::Date,
    Scalar::DataTable,
];

/// Exact editor coordinate for the prior-produced Text source Picker.
/// Studio must also keep its current document-instance and form-visit pin.
#[derive(Clone, Copy, Debug)]
pub enum PriorTextTarget<'a> {
    Insert(&'a InsertionSlot),
    Saved {
        workflow: &'a Id,
        revision: u64,
        node: &'a Id,
    },
}

/// Read-only authoring availability of a declared variable at one exact
/// supported prior-Text coordinate. Never a selection permit or mutation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PriorSourceAvailability {
    AvailablePrior,
    WrongType {
        expected: Scalar,
        actual: Scalar,
    },
    OwnDestination,
    /// Input authoring is a separate existing route; that route decides
    /// whether the current field can offer this variable.
    WorkflowInputSeparate,
    NoDeclaredWriter,
    /// Existing definite-assignment proof is absent; do not infer whether
    /// a later, one-branch or unsupported writer caused that absence.
    NotProvenBefore,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PriorSourceAdvisory<'a> {
    pub variable: &'a super::Variable,
    pub availability: PriorSourceAvailability,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Sequence<'a> {
    Root,
    Branch { parent: &'a Id, branch: Branch },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Cursor<'a> {
    Before(&'a Id),
    End(Sequence<'a>),
}

impl EditorSession {
    /// Prior-produced Local/Output Text IDs available at the exact coordinate,
    /// in declaration order. An exact file-read path also offers FilePath IDs.
    /// Workflow Inputs are a different, existing mode.
    /// Neither a selection permit nor an edit; Apply revalidates the command.
    pub fn prior_produced_text_sources(
        &self,
        target: PriorTextTarget<'_>,
        action: &str,
        version: u32,
        field: &Field,
        staged_destination: Option<&Id>,
    ) -> Result<Vec<&Id>, EditError> {
        self.prior_produced_sources(
            target,
            action,
            version,
            field,
            staged_destination,
            Scalar::Text,
        )
    }

    /// Structured sources for exact directed inputs, from earlier steps only.
    pub fn prior_produced_structured_sources(
        &self,
        target: PriorTextTarget<'_>,
        action: &str,
        version: u32,
        field: &Field,
        staged_destination: Option<&Id>,
    ) -> Result<Vec<&Id>, EditError> {
        let ty = flow_consumer_type(action, version, field.key)
            .filter(|ty| {
                matches!(
                    ty,
                    Scalar::Json | Scalar::List | Scalar::DataTable | Scalar::Record
                )
            })
            .ok_or(EditError::InvalidBinding)?;
        self.prior_produced_sources(target, action, version, field, staged_destination, ty)
    }

    /// Exact Integer/Boolean source candidates for the approved
    /// fixed-type scalar profiles. Reuses the authoritative prior traversal;
    /// Workflow Inputs remain a separate existing mode. A staged result, if
    /// present, must be a declared writable variable of this operation's
    /// output type. No generic type inference or permission to Apply.
    pub fn prior_produced_fixed_scalar_sources(
        &self,
        target: PriorTextTarget<'_>,
        action: &str,
        version: u32,
        field: &Field,
        staged_destination: Option<&Id>,
    ) -> Result<Vec<&Id>, EditError> {
        let output_ty = if let Some(operation) =
            crate::scalar_ops::ScalarOperation::from_identity(action, version)
        {
            if operation.output_integer() {
                Scalar::Integer
            } else {
                Scalar::Boolean
            }
        } else if let Some(recipe) = crate::recipe::find(action, version) {
            recipe.output().ok_or(EditError::InvalidBinding)?.1
        } else {
            return Err(EditError::InvalidBinding);
        };
        let ty = flow_consumer_type(action, version, field.key)
            .filter(|ty| matches!(ty, Scalar::Integer | Scalar::Boolean))
            .ok_or(EditError::InvalidBinding)?;
        if field.role != Role::Input
            || !field.required
            || field.choices != catalog::Choices::Unspecified
        {
            return Err(EditError::InvalidBinding);
        }
        if let Some(destination) = staged_destination {
            let valid = self.document().variables().iter().any(|variable| {
                &variable.id == destination
                    && variable.ty == output_ty
                    && matches!(variable.scope, Scope::Local | Scope::Output)
            });
            if !valid {
                return Err(EditError::InvalidScope);
            }
        }
        self.prior_produced_sources(target, action, version, field, staged_destination, ty)
    }

    /// Exact V37 Date source candidates for the canonical directed field.
    /// Workflow Inputs are separate; this returns earlier actual producers only.
    pub fn prior_produced_date_sources(
        &self,
        target: PriorTextTarget<'_>,
        action: &str,
        version: u32,
        field: &Field,
        staged_destination: Option<&Id>,
    ) -> Result<Vec<&Id>, EditError> {
        let operation = crate::date_ops::DateOperation::from_identity(action, version)
            .ok_or(EditError::InvalidBinding)?;
        if !operation.is_date_input(field.key) {
            return Err(EditError::InvalidBinding);
        }
        self.prior_produced_sources(
            target,
            action,
            version,
            field,
            staged_destination,
            Scalar::Date,
        )
    }

    /// Existing exact prior traversal for a List profile's scalar controls;
    /// a generic List host input or literal is never offered.
    pub fn prior_produced_list_scalar_sources(
        &self,
        target: PriorTextTarget<'_>,
        action: &str,
        version: u32,
        field: &Field,
        staged_destination: Option<&Id>,
    ) -> Result<Vec<&Id>, EditError> {
        let operation = crate::list_text::ListTextOperation::from_identity(action, version)
            .ok_or(EditError::InvalidBinding)?;
        let ty = operation
            .input_type(field.key)
            .filter(|ty| matches!(ty, Scalar::Integer | Scalar::Text))
            .ok_or(EditError::InvalidBinding)?;
        if let Some(destination) = staged_destination {
            if !self.document().variables().iter().any(|variable| {
                &variable.id == destination
                    && variable.ty == operation.output().1
                    && matches!(variable.scope, Scope::Local | Scope::Output)
            }) {
                return Err(EditError::InvalidScope);
            }
        }
        self.prior_produced_sources(target, action, version, field, staged_destination, ty)
    }

    fn prior_produced_sources(
        &self,
        target: PriorTextTarget<'_>,
        action: &str,
        version: u32,
        field: &Field,
        staged_destination: Option<&Id>,
        ty: Scalar,
    ) -> Result<Vec<&Id>, EditError> {
        let document = self.document();
        let (cursor, saved_bindings) = match target {
            PriorTextTarget::Insert(slot) => {
                self.check_target(&slot.workflow, slot.revision)?;
                (slot_cursor(document, slot)?, None)
            }
            PriorTextTarget::Saved {
                workflow,
                revision,
                node,
            } => {
                self.check_target(workflow, revision)?;
                let Some(Node::Action { id, action: saved }) =
                    all_nodes(document.body()).find(|candidate| candidate.id() == node)
                else {
                    return Err(EditError::InvalidScope);
                };
                if (saved.id(), saved.version()) != (action, version) {
                    return Err(EditError::InvalidBinding);
                }
                let bindings = match saved {
                    Action::Catalog(saved) => Some(saved.bindings()),
                    Action::Log { .. } => None,
                };
                (Cursor::Before(id), bindings)
            }
        };
        let entry =
            catalog::resolve(action, Some(version)).map_err(|_| EditError::InvalidBinding)?;
        let Kind::Action(descriptor) = &entry.kind else {
            return Err(EditError::InvalidBinding);
        };
        if flow_consumer_type(entry.id, descriptor.version, field.key) != Some(ty)
            || !matches!(field.role, Role::Input | Role::VariableInput)
            || !matches!(
                (ty, &field.ty),
                (Scalar::Text, FieldType::Text | FieldType::FilePath)
                    | (Scalar::Json, FieldType::JSON)
                    | (Scalar::List, FieldType::List)
                    | (Scalar::DataTable, FieldType::DataTable)
                    | (Scalar::Record, FieldType::Record)
                    | (Scalar::Integer, FieldType::Integer)
                    | (Scalar::Boolean, FieldType::Boolean)
                    | (Scalar::Date, FieldType::Date)
            )
            || !descriptor.fields.iter().any(|row| std::ptr::eq(row, field))
        {
            return Err(EditError::InvalidBinding);
        }

        let accepts_file_path =
            ty == Scalar::Text && file_read_path(entry.id, descriptor.version, field.key);
        let mut captured = None;
        validate_sequence(
            document,
            document.body(),
            &mut HashSet::new(),
            Sequence::Root,
            0,
            &mut |here, available| {
                if here == cursor {
                    captured = Some(available.clone());
                }
            },
        )?;
        let available = captured.ok_or(EditError::InvalidScope)?;
        Ok(document
            .variables()
            .iter()
            .filter(|variable| {
                (variable.ty == ty || accepts_file_path && variable.ty == Scalar::FilePath)
                    && matches!(variable.scope, Scope::Local | Scope::Output)
                    && available.contains(&variable.id)
                    && staged_destination != Some(&variable.id)
                    && saved_bindings.is_none_or(|bindings| {
                        !bindings
                            .outputs
                            .values()
                            .any(|destination| destination == &variable.id)
                    })
            })
            .map(|variable| &variable.id)
            .collect())
    }
    /// Exact current Set v2 destination and previous typed producer IDs.
    /// No selection authority: actual Apply always revalidates the transaction.
    pub fn prior_produced_scalar_sources(
        &self,
        target: PriorTextTarget<'_>,
        kind: Scalar,
        staged_destination: &Id,
    ) -> Result<Vec<&Id>, EditError> {
        if !matches!(kind, Scalar::Text | Scalar::Boolean | Scalar::Integer)
            || crate::set_variable_scalar_fields().is_none()
        {
            return Err(EditError::InvalidBinding);
        }
        let document = self.document();
        let target_variable = document
            .variables()
            .iter()
            .find(|var| &var.id == staged_destination)
            .ok_or(EditError::InvalidScope)?;
        if target_variable.ty != kind
            || !matches!(target_variable.scope, Scope::Local | Scope::Output)
        {
            return Err(EditError::InvalidScope);
        }
        self.prior_produced_dynamic_sources(
            target,
            crate::SET_VARIABLE_ID,
            crate::SET_VARIABLE_SCALAR_VERSION,
            kind,
            Some(staged_destination),
        )
    }

    fn prior_produced_dynamic_sources(
        &self,
        target: PriorTextTarget<'_>,
        action: &str,
        version: u32,
        kind: Scalar,
        excluded: Option<&Id>,
    ) -> Result<Vec<&Id>, EditError> {
        let document = self.document();
        let cursor = match target {
            PriorTextTarget::Insert(slot) => {
                self.check_target(&slot.workflow, slot.revision)?;
                slot_cursor(document, slot)?
            }
            PriorTextTarget::Saved {
                workflow,
                revision,
                node,
            } => {
                self.check_target(workflow, revision)?;
                let Some(Node::Action {
                    id,
                    action: Action::Catalog(saved),
                }) = all_nodes(document.body()).find(|candidate| candidate.id() == node)
                else {
                    return Err(EditError::InvalidScope);
                };
                if (saved.id, saved.version) != (action, version) {
                    return Err(EditError::InvalidBinding);
                }
                Cursor::Before(id)
            }
        };
        self.available_sources(cursor, kind, excluded)
    }

    /// Proven List<Text> inputs for a loop at this exact insertion gap.
    /// Dispatch rechecks both the slot and provenance before publishing.
    pub fn for_each_sources(&self, slot: &InsertionSlot) -> Result<Vec<&Id>, EditError> {
        self.check_target(&slot.workflow, slot.revision)?;
        self.available_sources(slot_cursor(self.document(), slot)?, Scalar::List, None)
    }

    /// Tables that an earlier step has certainly written at this exact gap,
    /// the closest step first. Inserting a table step rechecks the slot.
    pub fn prior_tables(&self, slot: &InsertionSlot) -> Result<Vec<&Id>, EditError> {
        self.check_target(&slot.workflow, slot.revision)?;
        let document = self.document();
        let mut tables =
            self.available_sources(slot_cursor(document, slot)?, Scalar::DataTable, None)?;
        let mut body = document.body();
        let mut before = Vec::new();
        for step in &slot.scope {
            let parent = body
                .iter()
                .position(|node| node.id() == &step.parent)
                .ok_or(EditError::InvalidScope)?;
            before.extend(&body[..parent]);
            body = body[parent]
                .branch(step.branch)
                .ok_or(EditError::InvalidScope)?;
        }
        before.extend(&body[..slot.index_in(body)?]);
        let distance = |table: &Id| {
            before.iter().rev().position(|node| {
                all_nodes(std::slice::from_ref(*node)).any(|node| {
                    matches!(node, Node::Action { action: Action::Catalog(action), .. }
                        if action.bindings.outputs.values().any(|id| id == table))
                })
            })
        };
        tables.sort_by_key(|table| distance(table).unwrap_or(usize::MAX));
        Ok(tables)
    }

    /// The same tables for a saved step: those written before it runs.
    pub fn tables_before(&self, node: &Id) -> Result<Vec<&Id>, EditError> {
        fn gap(body: &[Node], node: &Id, scope: &mut Vec<BranchStep>) -> Option<Option<Id>> {
            let mut left = None;
            for one in body {
                if one.id() == node {
                    return Some(left);
                }
                for (branch, inside) in one.arms() {
                    scope.push(BranchStep {
                        parent: one.id().clone(),
                        branch,
                    });
                    if let Some(left) = gap(inside, node, scope) {
                        return Some(left);
                    }
                    scope.pop();
                }
                left = Some(one.id().clone());
            }
            None
        }

        let document = self.document();
        let mut scope = Vec::new();
        let left = gap(document.body(), node, &mut scope).ok_or(EditError::InvalidScope)?;
        self.prior_tables(&InsertionSlot {
            workflow: document.id().clone(),
            revision: document.revision(),
            scope,
            left,
            right: Some(node.clone()),
        })
    }

    /// The same choice for a saved loop: lists proven before it runs.
    pub fn saved_for_each_sources(
        &self,
        workflow: &Id,
        revision: u64,
        node: &Id,
    ) -> Result<Vec<&Id>, EditError> {
        self.check_target(workflow, revision)?;
        let Some(Node::ForEach { id, .. }) =
            all_nodes(self.document().body()).find(|candidate| candidate.id() == node)
        else {
            return Err(EditError::InvalidScope);
        };
        self.available_sources(Cursor::Before(id), Scalar::List, None)
    }

    /// The variables that a rule of an If can read at this place: the inputs of
    /// the workflow, and what earlier steps certainly made. In the order of the
    /// declarations. Dispatch checks the rules again.
    pub fn if_rule_sources(&self, target: IfV2Target<'_>) -> Result<Vec<&Id>, EditError> {
        let document = self.document();
        // This proves the place and that the step is such an If.
        self.if_v2_sources(target)?;
        let cursor = match target {
            IfV2Target::Insert(slot) => slot_cursor(document, slot)?,
            IfV2Target::Saved { node, .. } => all_nodes(document.body())
                .find(|candidate| candidate.id() == node)
                .map(|node| Cursor::Before(node.id()))
                .ok_or(EditError::InvalidScope)?,
        };
        self.values_before(cursor)
    }

    /// Typed values proven at this saved Log. Dispatch checks the binding again.
    pub fn log_sources(&self, node: &Id) -> Result<Vec<&Id>, EditError> {
        let Some(Node::Action { id, action }) =
            all_nodes(self.document().body()).find(|candidate| candidate.id() == node)
        else {
            return Err(EditError::InvalidScope);
        };
        if (action.id(), action.version()) != ("system.log", 1) {
            return Err(EditError::InvalidBinding);
        }
        self.known_before(Cursor::Before(id), LOG_SOURCE_TYPES)
    }

    /// Typed values proven at a Log's insertion slot. Dispatch checks the binding again.
    pub fn log_insert_sources(&self, slot: &InsertionSlot) -> Result<Vec<&Id>, EditError> {
        self.check_target(&slot.workflow, slot.revision)?;
        self.known_before(slot_cursor(self.document(), slot)?, LOG_SOURCE_TYPES)
    }

    /// The variables that a text put together from pieces can hold at this
    /// place: the inputs of the workflow, and what earlier steps certainly
    /// made. In the order of the declarations. Dispatch checks them again.
    pub fn text_piece_sources(&self, target: PriorTextTarget<'_>) -> Result<Vec<&Id>, EditError> {
        let document = self.document();
        let cursor = match target {
            PriorTextTarget::Insert(slot) => {
                self.check_target(&slot.workflow, slot.revision)?;
                slot_cursor(document, slot)?
            }
            PriorTextTarget::Saved {
                workflow,
                revision,
                node,
            } => {
                self.check_target(workflow, revision)?;
                let is_this = |action: &Action| {
                    (action.id(), action.version())
                        == (
                            lensweft_catalog::TEXT_FORMAT_ID,
                            lensweft_catalog::TEXT_FORMAT_PIECES_VERSION,
                        )
                };
                match all_nodes(document.body()).find(|candidate| candidate.id() == node) {
                    Some(Node::Action { id, action }) if is_this(action) => Cursor::Before(id),
                    _ => return Err(EditError::InvalidScope),
                }
            }
        };
        self.values_before(cursor)
    }

    /// Declared values available immediately before this saved Call, in
    /// declaration order, for whole-argument bindings of its input types.
    pub fn saved_call_sources(
        &self,
        workflow: &Id,
        revision: u64,
        node: &Id,
    ) -> Result<Vec<&Variable>, EditError> {
        self.check_target(workflow, revision)?;
        let document = self.document();
        let Some(Node::Call {
            id,
            subflow,
            outputs,
            ..
        }) = all_nodes(document.body()).find(|candidate| candidate.id() == node)
        else {
            return Err(EditError::InvalidScope);
        };
        let signature = document
            .signature(subflow)
            .ok_or(EditError::InvalidBinding)?;
        let available = self.available_at(Cursor::Before(id))?;
        let mut input_types = Vec::new();
        for port in signature.inputs() {
            if !input_types.contains(&port.ty) {
                input_types.push(port.ty);
            }
        }
        let destinations: HashSet<_> = outputs.values().collect();
        Ok(document
            .variables()
            .iter()
            .filter(|variable| {
                !matches!(variable.ty, Scalar::ExcelSession | Scalar::WordSession)
                    && input_types.contains(&variable.ty)
                    && !destinations.contains(&variable.id)
                    && (variable.scope == Scope::Input || available.contains(&variable.id))
            })
            .collect())
    }

    /// Log-compatible pieces for a saved Call with a Text input. A piece may
    /// use a type absent from the signature. The Call's destinations are excluded.
    pub fn saved_call_text_piece_sources(
        &self,
        workflow: &Id,
        revision: u64,
        node: &Id,
    ) -> Result<Vec<&Variable>, EditError> {
        self.check_target(workflow, revision)?;
        let document = self.document();
        let Some(Node::Call {
            id,
            subflow,
            outputs,
            ..
        }) = all_nodes(document.body()).find(|candidate| candidate.id() == node)
        else {
            return Err(EditError::InvalidScope);
        };
        let signature = document
            .signature(subflow)
            .ok_or(EditError::InvalidBinding)?;
        if !signature
            .inputs()
            .iter()
            .any(|port| port.ty == Scalar::Text)
        {
            return Err(EditError::InvalidBinding);
        }
        let destinations: HashSet<_> = outputs.values().collect();
        Ok(self
            .known_variables_before(Cursor::Before(id), LOG_SOURCE_TYPES)?
            .into_iter()
            .filter(|variable| !destinations.contains(&variable.id))
            .collect())
    }

    /// The variables that a script or a formula, `step`, can get at this place:
    /// the inputs of the workflow, and what earlier steps certainly made. In the
    /// order of the declarations. Dispatch checks them again.
    pub fn sources_of_step(
        &self,
        step: (&str, u32),
        target: PriorTextTarget<'_>,
    ) -> Result<Vec<&Id>, EditError> {
        let types = crate::types_of_written_step(step).ok_or(EditError::InvalidBinding)?;
        let document = self.document();
        let cursor = match target {
            PriorTextTarget::Insert(slot) => {
                self.check_target(&slot.workflow, slot.revision)?;
                slot_cursor(document, slot)?
            }
            PriorTextTarget::Saved {
                workflow,
                revision,
                node,
            } => {
                self.check_target(workflow, revision)?;
                match all_nodes(document.body()).find(|candidate| candidate.id() == node) {
                    Some(Node::Action { id, action })
                        if (action.id(), action.version()) == step =>
                    {
                        Cursor::Before(id)
                    }
                    _ => return Err(EditError::InvalidScope),
                }
            }
        };
        self.known_before(cursor, &types)
    }

    /// Text, whole numbers and dates that are there for certain at this place.
    fn values_before(&self, cursor: Cursor<'_>) -> Result<Vec<&Id>, EditError> {
        self.known_before(cursor, &[Scalar::Text, Scalar::Integer, Scalar::Date])
    }

    fn known_before(&self, cursor: Cursor<'_>, kinds: &[Scalar]) -> Result<Vec<&Id>, EditError> {
        Ok(self
            .known_variables_before(cursor, kinds)?
            .into_iter()
            .map(|variable| &variable.id)
            .collect())
    }

    fn known_variables_before(
        &self,
        cursor: Cursor<'_>,
        kinds: &[Scalar],
    ) -> Result<Vec<&Variable>, EditError> {
        let available = self.available_at(cursor)?;
        Ok(self
            .document()
            .variables()
            .iter()
            .filter(|variable| {
                kinds.contains(&variable.ty)
                    && (variable.scope == Scope::Input || available.contains(&variable.id))
            })
            .collect())
    }

    fn available_sources(
        &self,
        cursor: Cursor<'_>,
        kind: Scalar,
        excluded: Option<&Id>,
    ) -> Result<Vec<&Id>, EditError> {
        let available = self.available_at(cursor)?;
        Ok(self
            .document()
            .variables()
            .iter()
            .filter(|variable| {
                variable.ty == kind
                    && matches!(variable.scope, Scope::Local | Scope::Output)
                    && excluded != Some(&variable.id)
                    && available.contains(&variable.id)
            })
            .map(|variable| &variable.id)
            .collect())
    }

    fn available_at(&self, cursor: Cursor<'_>) -> Result<HashSet<&Id>, EditError> {
        let document = self.document();
        let mut captured = None;
        validate_sequence(
            document,
            document.body(),
            &mut HashSet::new(),
            Sequence::Root,
            0,
            &mut |here, available| {
                if here == cursor {
                    captured = Some(available.clone());
                }
            },
        )?;
        captured.ok_or(EditError::InvalidScope)
    }

    /// Explain the exact existing prior-Text source query. The original query
    /// authenticates the field and live insertion/saved coordinate first.
    /// This projection adds reasons using the same accepted source types.
    pub fn prior_source_advisories(
        &self,
        target: PriorTextTarget<'_>,
        action: &str,
        version: u32,
        field: &Field,
        staged_destination: Option<&Id>,
    ) -> Result<Vec<PriorSourceAdvisory<'_>>, EditError> {
        use PriorSourceAvailability as A;
        let available: HashSet<_> = self
            .prior_produced_text_sources(target, action, version, field, staged_destination)?
            .into_iter()
            .collect();
        let document = self.document();
        let saved_outputs = match target {
            PriorTextTarget::Insert(_) => None,
            PriorTextTarget::Saved { node, .. } => {
                match all_nodes(document.body()).find(|candidate| candidate.id() == node) {
                    Some(Node::Action {
                        action: Action::Catalog(saved),
                        ..
                    }) => Some(&saved.bindings().outputs),
                    _ => return Err(EditError::InvalidScope),
                }
            }
        };
        // A declared output is not a proof of a usable writer. This scan
        // exists solely to justify the negative no-declared-writer reason.
        let mut declared_writers = HashSet::new();
        for node in all_nodes(document.body()) {
            match node {
                Node::Action {
                    action: Action::Catalog(action),
                    ..
                } => declared_writers.extend(action.bindings().outputs.values()),
                Node::ForEach { .. } => declared_writers.extend(node.loop_locals()),
                Node::Call { outputs, .. } => declared_writers.extend(outputs.values()),
                _ => {}
            }
        }
        let accepts_file_path = file_read_path(action, version, field.key);
        Ok(document
            .variables()
            .iter()
            .map(|variable| {
                let availability = if variable.ty != Scalar::Text
                    && !(accepts_file_path && variable.ty == Scalar::FilePath)
                {
                    A::WrongType {
                        expected: Scalar::Text,
                        actual: variable.ty,
                    }
                } else if staged_destination == Some(&variable.id)
                    || saved_outputs
                        .is_some_and(|outputs| outputs.values().any(|id| id == &variable.id))
                {
                    A::OwnDestination
                } else if variable.scope == Scope::Input {
                    A::WorkflowInputSeparate
                } else if available.contains(&variable.id) {
                    A::AvailablePrior
                } else if !declared_writers.contains(&variable.id) {
                    A::NoDeclaredWriter
                } else {
                    A::NotProvenBefore
                };
                PriorSourceAdvisory {
                    variable,
                    availability,
                }
            })
            .collect())
    }
}

pub(super) fn slot_cursor<'a>(
    document: &'a WorkflowDocument,
    slot: &InsertionSlot,
) -> Result<Cursor<'a>, EditError> {
    if slot.scope.len() > crate::workflow::MAX_JSON_DEPTH {
        return Err(EditError::InvalidScope);
    }
    let mut body = document.body();
    let mut location = Sequence::Root;
    for step in &slot.scope {
        let parent = body
            .iter()
            .find(|node| node.id() == &step.parent)
            .ok_or(EditError::InvalidScope)?;

        location = Sequence::Branch {
            parent: parent.id(),
            branch: step.branch,
        };
        body = parent.branch(step.branch).ok_or(EditError::InvalidScope)?;
    }
    let index = slot.index_in(body)?;
    Ok(body
        .get(index)
        .map_or(Cursor::End(location), |node| Cursor::Before(node.id())))
}

/// Exact directed Text consumers. A structured output is not a Text producer
/// merely because its input accepts a prior-produced Text reference.
pub(super) fn consumer_field(action: &str, version: u32, key: &str) -> bool {
    matches!(
        (action, version, key),
        (
            "text.trim" | "text.sanitize_filename" | "data.parse_json",
            1,
            "text"
        ) | ("text.replace", 1, "text" | "from" | "to")
            | ("text.split", 1, "text" | "delimiter")
            | (catalog::TEXT_COMPARE_ID, 1, "left" | "right")
            | ("text.join", 1, "delimiter")
            | ("text.regex", 1, "text" | "pattern")
            | ("text.length" | "text.case", 1, "text")
    )
}

/// Shared definite-assignment types. Text remains exact and structured
/// values can only be consumed by the specifically approved directed fields.
pub(super) fn flow_consumer_type(action: &str, version: u32, key: &str) -> Option<Scalar> {
    if let Some(recipe) = crate::recipe::find(action, version) {
        return recipe.input_type(key);
    }
    if consumer_field(action, version, key) {
        return Some(Scalar::Text);
    }
    if let Some(operation) = crate::date_ops::DateOperation::from_identity(action, version) {
        return operation.is_date_input(key).then_some(Scalar::Date);
    }
    if let Some(operation) = crate::list_text::ListTextOperation::from_identity(action, version) {
        return operation.input_type(key);
    }
    if file_read_path(action, version, key) {
        return Some(Scalar::Text);
    }
    match (action, version, key) {
        ("data.extract_json", 2, "value") => Some(Scalar::Json),
        ("text.join", 1, "parts") => Some(Scalar::List),
        (catalog::SYSTEM_CONFIRM_ID, catalog::SYSTEM_CONFIRM_AUTHORING_VERSION, "message")
        | (
            catalog::HTTP_REQUEST_ID,
            catalog::HTTP_GET_VERSION | catalog::HTTP_TABLE_VERSION,
            "path",
        )
        | ("system.log", 1, "message")
        | ("queue.raise_business", 1, "code" | "message") => Some(Scalar::Text),
        (
            "data.filter" | "data.validate" | "data.sort" | "data.group" | "data.deduplicate"
            | "csv.write" | "excel.create_file" | "data.map_columns" | "data.lookup",
            1,
            "table",
        )
        | (
            "data.filter" | "data.sort" | "data.group" | "data.map_columns" | "data.lookup",
            TYPED_TABLE_VERSION,
            "table",
        )
        | ("data.join", 1 | TYPED_JOIN_VERSION | catalog::COMPARE_VERSION, "left" | "right") => {
            Some(Scalar::DataTable)
        }
        ("data.map_columns", 1, "mapping")
        | ("data.lookup", 1, "key")
        | ("text.format", 1, "values") => Some(Scalar::Record),
        _ => crate::scalar_ops::ScalarOperation::from_identity(action, version).and_then(
            |operation| {
                if operation.integer_input(key) {
                    Some(Scalar::Integer)
                } else if operation.boolean_input(key) {
                    Some(Scalar::Boolean)
                } else {
                    None
                }
            },
        ),
    }
}

/// A read can interpret earlier Text or FilePath as a computed path. The
/// runtime requires the same folder grant for either type.
pub(super) fn file_read_path(action: &str, version: u32, key: &str) -> bool {
    matches!(
        (action, version, key),
        (
            "csv.read"
                | "excel.read_file"
                | "file.read_text"
                | "file.exists"
                | "file.info"
                | "file.checksum",
            1,
            "path"
        )
    )
}

pub(super) fn structured_producer_type(
    action: &str,
    version: u32,
    output_key: &str,
) -> Option<Scalar> {
    if let Some(operation) = crate::date_ops::DateOperation::from_identity(action, version) {
        return operation
            .output_fields()
            .iter()
            .find_map(|(key, ty)| (*key == output_key).then_some(*ty));
    }
    if let Some(recipe) = crate::recipe::find(action, version) {
        let (key, ty) = recipe.output()?;
        return (key == output_key).then_some(ty);
    }
    if let Some(operation) = crate::list_text::ListTextOperation::from_identity(action, version) {
        let (key, ty) = operation.output();
        return (output_key == key).then_some(ty);
    }
    match (action, version, output_key) {
        ("data.parse_json", 1, "value") | ("data.extract_json", 2, "value") => Some(Scalar::Json),
        ("date.add" | "date.boundary" | "date.parse", 1, "date") => Some(Scalar::Date),
        ("text.split", 1, "parts") | ("text.regex", 1, "matches") | ("file.list", 1, "files") => {
            Some(Scalar::List)
        }
        (catalog::SYSTEM_CONFIRM_ID, catalog::SYSTEM_CONFIRM_AUTHORING_VERSION, "approved")
        | ("file.exists", 1, "exists") => Some(Scalar::Boolean),
        (catalog::TEXT_COMPARE_ID, 1, "result") => Some(Scalar::Boolean),
        ("text.length", 1, "length") => Some(Scalar::Integer),
        ("file.info", 1, "info")
        | ("data.lookup", 1, "record")
        | ("system.session", 1, "state")
        | ("system.request_input", 2, "values") => Some(Scalar::Record),
        (
            "csv.write" | "excel.create_file" | "file.copy" | "file.move" | "file.write_text"
            | "file.zip" | "pdf.extract_pages" | "pdf.merge" | "system.choose_file",
            1,
            "file",
        )
        | ("file.rename", 2, "file") => Some(Scalar::FilePath),
        (
            "csv.read" | "excel.read_file" | "excel.read_range" | "data.filter" | "data.sort"
            | "data.group" | "data.map_columns",
            1,
            "table",
        )
        | (
            "data.filter" | "data.sort" | "data.group" | "data.map_columns",
            TYPED_TABLE_VERSION,
            "table",
        )
        | ("data.validate", 1, "valid" | "errors")
        | ("data.deduplicate", 1, "table" | "duplicates")
        | ("data.join", catalog::COMPARE_VERSION, "table")
        | ("data.join", 1 | TYPED_JOIN_VERSION, "table" | "unmatched") => Some(Scalar::DataTable),
        _ if output_key == "result" => {
            crate::scalar_ops::ScalarOperation::from_identity(action, version).map(|operation| {
                if operation.output_integer() {
                    Scalar::Integer
                } else {
                    Scalar::Boolean
                }
            })
        }
        _ => None,
    }
}

/// The Catalog decides which pure steps produce Text. Read steps are exact
/// exceptions, since the run also needs a grant to obtain their Text.
fn text_producer(action: &str, version: u32, output_key: &str) -> bool {
    if matches!(
        (action, version, output_key),
        ("file.read_text", 1, "text")
            | ("file.checksum", 1, "sha256")
            | (catalog::HTTP_REQUEST_ID, catalog::HTTP_GET_VERSION, "text")
    ) {
        return true;
    }
    let Ok(entry) = catalog::resolve(action, Some(version)) else {
        return false;
    };
    let Kind::Action(step) = &entry.kind else {
        return false;
    };
    step.effect == Effect::Pure
        && step.capabilities.is_empty()
        && step.fields.iter().any(|Field { key, role, ty, .. }| {
            (*key, role, ty) == (output_key, &Role::Output, &FieldType::Text)
        })
}

fn browser_output_type(action: &super::CatalogAction, key: &str) -> Option<Scalar> {
    let ty = match (action.id, action.version, key) {
        (browser::GET_TEXT_ID, browser::VERSION, "text") => Scalar::Text,
        (browser::EXTRACT_TABLE_ID, browser::VERSION, "table") => Scalar::DataTable,
        _ => return None,
    };
    // The Editor separately validates Browser bindings and session lifecycle.
    // The exact profile establishes only these data outputs for authoring.
    browser::is_profile(action.id, action.version).then_some(ty)
}

fn scalar_set_value(action: &str, version: u32, key: &str) -> bool {
    (action, version, key)
        == (
            crate::SET_VARIABLE_ID,
            crate::SET_VARIABLE_SCALAR_VERSION,
            "value",
        )
}

fn guarded_consumer_field(action: &str, version: u32, key: &str) -> bool {
    flow_consumer_type(action, version, key).is_some() || scalar_set_value(action, version, key)
}

fn catalog_action_has_read(document: &WorkflowDocument, node: &super::CatalogAction) -> bool {
    node.bindings().inputs.iter().any(|(key, input)| {
        guarded_consumer_field(node.id, node.version, key) && is_produced_reference(document, input)
    }) || node
        .rule_variables()
        .iter()
        .any(|(id, _)| is_produced(document, id))
}

fn is_produced_reference(document: &WorkflowDocument, input: &Input) -> bool {
    matches!(input, Input::Variable(id) if is_produced(document, id))
}

fn is_produced(document: &WorkflowDocument, id: &Id) -> bool {
    // Unknown IDs also need the guarded path (the ordinary scope check
    // rejects them); this covers an inline prospective Local as well.
    document
        .variables
        .by_id
        .get(id)
        .map(|index| &document.variables.ordered[*index])
        .is_none_or(|variable| variable.scope != Scope::Input)
}

fn action_has_read(document: &WorkflowDocument, action: &Action) -> bool {
    let Action::Catalog(node) = action else {
        return false;
    };
    catalog_action_has_read(document, node)
}

pub(super) fn has_reads(document: &WorkflowDocument) -> bool {
    all_nodes(document.body()).any(|node| match node {
        Node::ForEach { .. }
        | Node::Try { .. }
        | Node::Call { .. }
        | Node::IfV2 {
            condition: IfV2Condition::Rules(_),
            ..
        } => true,
        Node::Action { action, .. } => action_has_read(document, action),
        _ => false,
    })
}

pub(super) fn introduces_read(document: &WorkflowDocument, command: &Command) -> bool {
    match command {
        Command::InsertForEach { .. }
        | Command::InsertTry { .. }
        | Command::InsertCall { .. }
        | Command::SetCall { .. }
        | Command::SetSubflows { .. }
        | Command::InsertIfV2 {
            condition: IfV2Condition::Rules(_),
            ..
        }
        | Command::SetBinding {
            binding: Binding::ConditionV2(IfV2Condition::Rules(_)),
            ..
        } => true,
        Command::InsertAction { action, .. }
        | Command::InsertActionWithLocals { action, .. }
        | Command::ChangeAction { action, .. } => action_has_read(document, action),
        Command::SetBinding {
            binding: Binding::Catalog(node),
            ..
        } => catalog_action_has_read(document, node),
        Command::SetBinding {
            binding:
                Binding::Field {
                    action,
                    version,
                    change:
                        Change::Input {
                            key,
                            value: Some(input),
                        },
                },
            ..
        } => {
            guarded_consumer_field(action, *version, key) && is_produced_reference(document, input)
        }
        _ => false,
    }
}

pub(super) fn validate(document: &WorkflowDocument) -> Result<(), EditError> {
    if !has_reads(document) {
        return Ok(());
    }
    validate_loop_declarations(document)?;
    let mut available = HashSet::new();
    validate_sequence(
        document,
        document.body(),
        &mut available,
        Sequence::Root,
        0,
        &mut |_, _| {},
    )
}

// Item IDs are reserved for a single lexical binder, including on cold
// decode. Only reads checked by the definite-assignment walk can use them.
fn validate_loop_declarations(document: &WorkflowDocument) -> Result<(), EditError> {
    let mut items = HashSet::new();
    for node in all_nodes(document.body()) {
        if let Node::ForEach {
            id,
            items: source,
            cells,
            ..
        } = node
        {
            let indexed = |id: &Id| {
                document
                    .variables
                    .by_id
                    .get(id)
                    .map(|i| &document.variables.ordered[*i])
            };
            let declared = |item: &Id| {
                item != document.id()
                    && indexed(item)
                        .is_some_and(|v| v.ty == Scalar::Text && v.scope == Scope::Local)
            };
            let source_fits = indexed(source).is_some_and(|v| match v.ty {
                Scalar::List => cells.is_empty(),
                Scalar::DataTable => {
                    cells.len() <= MAX_ROW_CELLS
                        && cells.iter().enumerate().all(|(index, cell)| {
                            let same = |other: &RowCell| other.column.same_identity(&cell.column);
                            cell.column.table_id() == source && !cells[..index].iter().any(same)
                        })
                }
                _ => false,
            });
            if !node
                .loop_locals()
                .all(|item| declared(item) && items.insert(item))
                || id == source
                || !source_fits
            {
                return Err(EditError::InvalidScope);
            }
        }
    }
    if !items.is_empty() {
        for node in all_nodes(document.body()) {
            if items.contains(node.id()) {
                return Err(EditError::InvalidScope);
            }
            if let Node::Call { outputs, .. } = node {
                if outputs.values().any(|id| items.contains(id)) {
                    return Err(EditError::InvalidScope);
                }
            }
            if let Node::Action {
                action: Action::Catalog(action),
                ..
            } = node
            {
                if action
                    .bindings()
                    .outputs
                    .values()
                    .any(|id| items.contains(id))
                    || action.bindings().inputs.iter().any(|(key, input)| {
                        matches!(input, Input::Variable(id) if items.contains(id))
                            && !guarded_consumer_field(action.id, action.version, key)
                    })
                {
                    return Err(EditError::InvalidScope);
                }
            }
        }
    }
    Ok(())
}

/// Apply what one Catalog step proves, or revokes, about its destinations.
pub(super) fn publish_outputs<'a>(
    document: &WorkflowDocument,
    action: &'a super::CatalogAction,
    available: &mut HashSet<&'a Id>,
) -> Result<(), EditError> {
    let bindings = action.bindings();
    let set_kind = if (action.id, action.version)
        == (crate::SET_VARIABLE_ID, crate::SET_VARIABLE_SCALAR_VERSION)
    {
        Some(crate::set_variable_scalar_type(
            bindings,
            document.variables(),
        )?)
    } else if (action.id, action.version) == crate::formula::FORMULA_STEP {
        crate::formula::formula_step(bindings).map(|(formula, _)| formula.ty())
    } else {
        None
    };
    // Any other writer invalidates earlier proven provenance.
    // Set v1 admits only a literal Text producer.
    let set_text = (action.id, action.version) == (crate::SET_VARIABLE_ID, 1)
        && crate::set_variable_text_fields().is_some_and(|[input, output]| {
            bindings.inputs.len() == 1
                && bindings.outputs.len() == 1
                && matches!(bindings.inputs.get(input.key), Some(Input::Text(_)))
                && bindings.outputs.contains_key(output.key)
        });
    let script = crate::script::script_step_for((action.id, action.version), bindings);
    for (key, destination) in &bindings.outputs {
        // Never infer types or provenance from metadata alone.
        let producer = if let Some(script) = &script {
            script.result(key).map(|result| result.ty)
        } else if set_kind.is_some() {
            set_kind
        } else if text_producer(action.id, action.version, key) || set_text {
            Some(Scalar::Text)
        } else {
            structured_producer_type(action.id, action.version, key)
                .or_else(|| browser_output_type(action, key))
        };
        let typed_destination = document
            .variables
            .by_id
            .get(destination)
            .map(|index| &document.variables.ordered[*index])
            .is_some_and(|variable| {
                Some(variable.ty) == producer
                    && matches!(variable.scope, Scope::Local | Scope::Output)
            });
        if typed_destination {
            available.insert(destination);
        } else {
            available.remove(destination);
        }
    }
    Ok(())
}

/// The variables that have a value after every way through the document.
pub(super) fn facts_at_end(document: &WorkflowDocument) -> Result<HashSet<&Id>, EditError> {
    Walk::Reads.at_end(document)
}

fn validate_sequence<'a>(
    document: &WorkflowDocument,
    nodes: &'a [Node],
    available: &mut HashSet<&'a Id>,
    location: Sequence<'a>,
    depth: usize,
    observe: &mut impl FnMut(Cursor<'a>, &HashSet<&'a Id>),
) -> Result<(), EditError> {
    // The persisted workflow decoder is already depth bounded. The public
    // in-memory constructor must not permit uncontrolled recursion either.
    if depth > crate::workflow::MAX_JSON_DEPTH {
        return Err(EditError::InvalidScope);
    }
    for node in nodes {
        observe(Cursor::Before(node.id()), available);
        match node {
            Node::Control { .. } => {}
            Node::Action {
                action: Action::Catalog(action),
                ..
            } => {
                let bindings = action.bindings();
                let set_kind = if (action.id, action.version)
                    == (crate::SET_VARIABLE_ID, crate::SET_VARIABLE_SCALAR_VERSION)
                {
                    Some(crate::set_variable_scalar_type(
                        bindings,
                        document.variables(),
                    )?)
                } else {
                    None
                };
                for (key, input) in &bindings.inputs {
                    let ty = if scalar_set_value(action.id, action.version, key) {
                        set_kind
                    } else {
                        flow_consumer_type(action.id, action.version, key)
                    };
                    let Some(ty) = ty else {
                        continue;
                    };
                    if !is_produced_reference(document, input) {
                        continue;
                    }
                    let Input::Variable(source) = input else {
                        unreachable!()
                    };
                    let typed_source = document
                        .variables
                        .by_id
                        .get(source)
                        .map(|index| &document.variables.ordered[*index])
                        .is_some_and(|variable| {
                            (variable.ty == ty
                                || (variable.ty == Scalar::FilePath
                                    && file_read_path(action.id, action.version, key)))
                                && matches!(variable.scope, Scope::Local | Scope::Output)
                        });
                    if !typed_source
                        || !available.contains(source)
                        || bindings
                            .outputs
                            .values()
                            .any(|destination| destination == source)
                    {
                        return Err(EditError::UnavailableBinding {
                            node: node.id().clone(),
                            variable: source.clone(),
                        });
                    }
                }
                for (source, ty) in action.rule_variables() {
                    if !is_produced(document, &source) {
                        continue;
                    }
                    let index = document.variables.by_id.get(&source);
                    let typed = index.is_some_and(|i| document.variables.ordered[*i].ty == ty);
                    if !typed || !available.contains(&source) {
                        return Err(EditError::UnavailableBinding {
                            node: node.id().clone(),
                            variable: source,
                        });
                    }
                }
                publish_outputs(document, action, available)?;
            }
            Node::Action {
                action: Action::Log { .. },
                ..
            } => (),
            Node::Call {
                id,
                subflow,
                inputs,
                outputs,
            } => {
                let missing = inputs
                    .values()
                    .flat_map(Input::call_sources)
                    .find(|source| is_produced(document, source) && !available.contains(*source));
                if let Some(source) = missing {
                    return Err(EditError::UnavailableBinding {
                        node: id.clone(),
                        variable: source.clone(),
                    });
                }
                publish_call(document, subflow, outputs, available, Walk::Reads);
            }
            Node::ForEach {
                id, items, body, ..
            } => {
                // Only known List<Text> producers enter this set. A generic
                // List declaration or a FilePath list does not qualify.
                if depth >= crate::MAX_CONTROL_DEPTH {
                    return Err(EditError::InvalidScope);
                }
                // Only a table that the workflow gets as an input needs no step
                // that wrote it first.
                let given = !is_produced(document, items)
                    && crate::workflow::column_identity::readable_table(document, items);
                if !available.contains(items) && !given {
                    return Err(EditError::UnavailableBinding {
                        node: id.clone(),
                        variable: items.clone(),
                    });
                }
                // A later round starts with what the previous one left behind.
                let rounds = Walk::Reads.loop_facts(document, body, available, depth + 1)?;
                let mut inside = rounds.next;
                inside.extend(node.loop_locals());
                validate_sequence(
                    document,
                    body,
                    &mut inside,
                    Sequence::Branch {
                        parent: id,
                        branch: Branch::Body,
                    },
                    depth + 1,
                    observe,
                )?;
                // The body may execute zero times. Retain only facts also
                // true on the empty path, including revocation by a writer.
                *available = rounds.after;
            }
            Node::Try {
                id,
                body,
                catch_body,
                ..
            } => {
                if depth >= crate::MAX_CONTROL_DEPTH {
                    return Err(EditError::InvalidScope);
                }
                // The catch begins with what was there before the body: a run
                // takes back what a failed attempt made.
                let mut caught = available.clone();
                for (branch, nodes, facts) in [
                    (Branch::Try, body, &mut *available),
                    (Branch::Catch, catch_body, &mut caught),
                ] {
                    let location = Sequence::Branch { parent: id, branch };
                    validate_sequence(document, nodes, facts, location, depth + 1, observe)?;
                }
                document.join_arms(body, catch_body, available, caught);
            }
            Node::If {
                id,
                then_body,
                else_body,
                ..
            }
            | Node::IfV2 {
                id,
                then_body,
                else_body,
                ..
            } => {
                if let Node::IfV2 {
                    condition: IfV2Condition::Rules(rules),
                    ..
                } = node
                {
                    let missing = |source: &&Id| {
                        *source == id
                            || is_produced(document, source) && !available.contains(source)
                    };
                    if let Some(source) = rules.variables().find(missing) {
                        return Err(EditError::UnavailableBinding {
                            node: id.clone(),
                            variable: source.clone(),
                        });
                    }
                }
                let mut then_available = available.clone();
                let mut else_available = available.clone();
                validate_sequence(
                    document,
                    then_body,
                    &mut then_available,
                    Sequence::Branch {
                        parent: id,
                        branch: Branch::Then,
                    },
                    depth + 1,
                    observe,
                )?;
                validate_sequence(
                    document,
                    else_body,
                    &mut else_available,
                    Sequence::Branch {
                        parent: id,
                        branch: Branch::Else,
                    },
                    depth + 1,
                    observe,
                )?;
                document.join_arms(then_body, else_body, &mut then_available, else_available);
                *available = then_available;
            }
        }
    }
    observe(Cursor::End(location), available);
    Ok(())
}

#[cfg(test)]
mod log_tests {
    use super::*;
    use crate::workflow::{decode, OpenedWorkflow};
    use serde_json::json;

    #[test]
    fn log_insert_sources_match_saved_log_in_its_scope() {
        let wire = json!({
            "schema_version":1,"workflow_id":"flow","name":"Log scope","revision":1,
            "resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":[
                {"id":"team","name":"Team","type":"Text","scope":"input"},
                {"id":"ready","name":"Ready","type":"Boolean","scope":"input"},
                {"id":"rows","name":"Orders","type":"DataTable","scope":"input"},
                {"id":"items","name":"Items","type":"List","scope":"local"},
                {"id":"item","name":"Item","type":"Text","scope":"local"},
                {"id":"later","name":"Later","type":"Text","scope":"local"}
            ],
            "body":[
                {"kind":"action","id":"split","action":"text.split","version":1,
                 "inputs":{
                    "text":{"kind":"literal","value":{"type":"Text","value":"a,b"}},
                    "delimiter":{"kind":"literal","value":{"type":"Text","value":","}}
                 },"outputs":{"parts":"items"}},
                {"kind":"for_each","id":"each","items":"items","item":"item","body":[
                    {"kind":"action","id":"log","action":"system.log","version":1,"outputs":{},
                     "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":"A"}}}},
                    {"kind":"action","id":"trim","action":"text.trim","version":1,
                     "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":" B "}}},
                     "outputs":{"text":"later"}}
                ]}
            ]
        });
        let OpenedWorkflow::Editable(document) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("editable Log fixture");
        };
        let editor = document.editor();
        let id = |value| Id::new(value).unwrap();
        let root = InsertionSlot {
            workflow: id("flow"),
            revision: 1,
            scope: vec![],
            left: Some(id("split")),
            right: Some(id("each")),
        };
        let inside = InsertionSlot {
            scope: vec![BranchStep {
                parent: id("each"),
                branch: Branch::Body,
            }],
            left: None,
            right: Some(id("log")),
            ..root.clone()
        };
        let names = |values: Vec<&Id>| {
            values
                .into_iter()
                .map(|id| id.as_str().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(editor.log_insert_sources(&root).unwrap()),
            ["team", "ready", "rows"]
        );
        let available = editor.log_insert_sources(&inside).unwrap();
        assert_eq!(available, editor.log_sources(&id("log")).unwrap());
        assert_eq!(names(available), ["team", "ready", "rows", "item"]);
        let end_inside = InsertionSlot {
            left: Some(id("trim")),
            right: None,
            ..inside.clone()
        };
        assert_eq!(
            names(editor.log_insert_sources(&end_inside).unwrap()),
            ["team", "ready", "rows", "item", "later"]
        );
        let foreign = InsertionSlot {
            workflow: id("other"),
            ..inside.clone()
        };
        assert_eq!(
            editor.log_insert_sources(&foreign),
            Err(EditError::WrongWorkflow)
        );
        let stale = InsertionSlot {
            revision: 0,
            ..inside.clone()
        };
        assert_eq!(
            editor.log_insert_sources(&stale),
            Err(EditError::StaleRevision {
                expected: 0,
                actual: 1
            })
        );
        let invalid_anchors = InsertionSlot {
            right: None,
            ..inside
        };
        assert_eq!(
            editor.log_insert_sources(&invalid_anchors),
            Err(EditError::InvalidAnchors)
        );
    }
}
