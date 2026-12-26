use super::{all_nodes, EditError, EditorSession, Id, Node, Scope, UndoEntry, WorkflowDocument};

impl WorkflowDocument {
    /// Steps that read this Input, once each in document order, including all
    /// branches. A call reads its arguments here. Its callee has its own scope.
    /// Returns None for a missing or non-Input declaration.
    pub fn input_used_by(&self, input: &Id) -> Option<Vec<&Id>> {
        let index = *self.variables.by_id.get(input)?;
        if self.variables()[index].scope != Scope::Input {
            return None;
        }
        let mut steps = Vec::new();
        collect(self.body(), input, &mut steps);
        Some(steps)
    }
}

fn collect<'a>(body: &'a [Node], input: &Id, steps: &mut Vec<&'a Id>) {
    for node in body {
        if node.used().contains(input) {
            steps.push(node.id());
        }
        for (_, arm) in node.arms() {
            collect(arm, input, steps);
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
