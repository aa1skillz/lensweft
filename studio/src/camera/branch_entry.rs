//! Explicit authored branch entry, not conditional execution.
use super::*;

fn first_branch_node(node: &Node, branch: Branch) -> Option<&Id> {
    let Node::If {
        then_body,
        else_body,
        ..
    } = node
    else {
        return None;
    };
    match branch {
        Branch::Then => then_body,
        Branch::Else => else_body,
    }
    .first()
    .map(Node::id)
}

impl Studio {
    pub(in crate::studio) fn branch_entry_target(
        &self,
        paint: &FitSelectionPaint,
        branch: Branch,
    ) -> Option<&Id> {
        let draft = self.document.editable()?;
        if draft.view != View::Flowchart
            || !Rc::ptr_eq(&self.navigation.fit_visit, &paint.visit)
            || !paint.draft.matches(self)
        {
            return None;
        }
        let node = draft.selected_node()?;
        if node.id() != &paint.node {
            return None;
        }
        first_branch_node(node, branch)
    }

    pub(in crate::studio) fn enter_painted_branch(
        &mut self,
        paint: &FitSelectionPaint,
        branch: Branch,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        // The current Camera's painted gate validates the window, current
        // board/aperture and exact measured source handle. Do not transfer
        // keyboard focus during an active pan, pinch or reorder.
        if self.navigation.pinch.is_some()
            || self.navigation.space
            || self.reorder.is_some()
            || self.current_fit_selection_bounds(paint, w, c).is_none()
        {
            return;
        }
        let Some(id) = self.branch_entry_target(paint, branch).cloned() else {
            return;
        };
        let Some(target) = self
            .canvas_controls
            .borrow()
            .get(&format!("node-{}", id.as_str()))
            .filter(|row| {
                let bounds = row.bounds.get();
                row.drawn
                    && row.node.as_ref() == Some(&id)
                    && row.focus.is_rendered(w)
                    && !bounds.is_empty()
                    && [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()]
                        .into_iter()
                        .all(|edge| f32::from(edge).is_finite())
            })
            .cloned()
        else {
            return;
        };
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        // One exact local selection and normal camera reveal, never an
        // Editor transaction or fallback into the opposite arm.
        draft.selected = Some(id);
        self.retire_branch_caller();
        self.navigation.parent_reveal.retire();
        self.navigation.reveal_journey = None;
        w.focus(&target.focus, c);
        self.reveal(target.bounds.get(), w);
        c.notify();
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "branch_entry_test.rs"]
mod tests;
