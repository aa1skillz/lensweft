use super::{all_nodes, EditError, EditorSession, Id, Node, Scope, UndoEntry, WorkflowDocument};

/// The declaration on the called subflow, never the caller's source or destination.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubflowPort<'a> {
    Input(&'a Id),
    Output(&'a Id),
}

/// A direct call site in the root workflow or a sibling subflow.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PortCaller {
    pub workflow: Id,
    pub step: Id,
}

impl WorkflowDocument {
    /// Query the complete workflow before editing the signature. Returns None
    /// for a missing callee, missing port or wrong direction, and an empty list
    /// for an unmapped port. Root first, then subflows in document order.
    pub fn subflow_port_callers(
        &self,
        callee: &Id,
        port: SubflowPort<'_>,
    ) -> Option<Vec<PortCaller>> {
        let target = &self.subflow(callee)?.document;
        let (key, scope) = match port {
            SubflowPort::Input(id) => (id, Scope::Input),
            SubflowPort::Output(id) => (id, Scope::Output),
        };
        let index = *target.variables.by_id.get(key)?;
        if target.variables()[index].scope != scope {
            return None;
        }

        let mut callers = Vec::new();
        for document in std::iter::once(self).chain(self.subflows().iter().map(|s| &s.document)) {
            visit(document.body(), &mut |node| {
                let Node::Call {
                    id,
                    subflow,
                    inputs,
                    outputs,
                } = node
                else {
                    return;
                };
                if subflow == callee
                    && match port {
                        SubflowPort::Input(input) => inputs.contains_key(input),
                        SubflowPort::Output(output) => outputs.contains_key(output),
                    }
                {
                    callers.push(PortCaller {
                        workflow: document.id().clone(),
                        step: id.clone(),
                    });
                }
            });
        }
        Some(callers)
    }

    /// Steps that read this Input, once each in document order, including all
    /// branches. A call reads its arguments here. Its callee has its own scope.
    /// Returns None for a missing or non-Input declaration.
    pub fn input_used_by(&self, input: &Id) -> Option<Vec<&Id>> {
        let index = *self.variables.by_id.get(input)?;
        if self.variables()[index].scope != Scope::Input {
            return None;
        }
        let mut steps = Vec::new();
        visit(self.body(), &mut |node| {
            if node.used().contains(input) {
                steps.push(node.id());
            }
        });
        Some(steps)
    }
}

fn visit<'a>(body: &'a [Node], visit_node: &mut impl FnMut(&'a Node)) {
    for node in body {
        visit_node(node);
        for (_, arm) in node.arms() {
            visit(arm, visit_node);
        }
    }
}

impl EditorSession {
    pub(super) fn remove_workflow_input(&mut self, input: &Id) -> Result<(), EditError> {
        match self.document.input_used_by(input) {
            None => return Err(EditError::InvalidScope),
            Some(steps) if !steps.is_empty() => return Err(EditError::InvalidBinding),
            Some(_) => {}
        }
        self.remove_declaration(input)
    }

    pub(super) fn remove_workflow_output(&mut self, output: &Id) -> Result<(), EditError> {
        let document = &self.document;
        let index = *document
            .variables
            .by_id
            .get(output)
            .ok_or(EditError::InvalidScope)?;
        if document.variables()[index].scope != Scope::Output {
            return Err(EditError::InvalidScope);
        }
        if all_nodes(document.body())
            .flat_map(Node::written)
            .any(|id| id == output)
        {
            let revision = self.next_revision()?;
            let state = self.last_issued.next()?;
            self.document.variables.ordered[index].scope = Scope::Local;
            self.record_edit(revision, state, UndoEntry::OutputMadeLocal { index });
            return Ok(());
        }
        if all_nodes(document.body()).any(|node| node.used().contains(output)) {
            return Err(EditError::InvalidBinding);
        }
        self.remove_declaration(output)
    }

    fn remove_declaration(&mut self, id: &Id) -> Result<(), EditError> {
        let revision = self.next_revision()?;
        let state = self.last_issued.next()?;
        let variables = &mut self.document.variables;
        let index = variables.by_id[id];
        let variable = variables.ordered.remove(index);
        let saved = variables.saved.remove(id);
        variables.reindex();
        self.removed_declarations.insert(id.clone());
        self.record_edit(
            revision,
            state,
            UndoEntry::VariableRemoved {
                index,
                variable,
                saved,
            },
        );
        Ok(())
    }
}
