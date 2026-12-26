use super::{Id, Node, Scope, WorkflowDocument};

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
