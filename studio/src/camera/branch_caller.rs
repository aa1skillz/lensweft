//! Return through controlling Ifs to the exact authored steps that invoked them.
//! This is Designer navigation, not a subflow, command invocation, or edit.
use super::*;

pub(in crate::studio) struct BranchCaller {
    pin: DraftPin,
    view: View,
    child: Id,
    parent: Id,
    scope: Vec<lensweft_editor::BranchStep>,
    // At most one preceding receipt per direct authored ancestor. This is
    // not generic navigation history, and ordinary movement retires it.
    previous: Option<Rc<Self>>,
}

impl BranchCaller {
    fn matches_authored_origin(&self, studio: &Studio, draft: &Draft) -> bool {
        self.pin.matches(studio)
            && draft.view == self.view
            && draft
                .sequence_edge(&self.child, false)
                .is_some_and(|edge| edge.scope == self.scope)
    }
}

impl Studio {
    pub(in crate::studio) fn retire_branch_caller(&mut self) {
        self.navigation.branch_caller = None;
    }

    pub(super) fn remember_branch_caller(&mut self, child: Id, parent: Id) {
        let previous = self.navigation.branch_caller.take();
        let Some(pin) = DraftPin::current(self) else {
            return;
        };
        let Some(draft) = self.document.editable() else {
            return;
        };
        let Some(edge) = draft.sequence_edge(&child, false) else {
            return;
        };
        if draft.selected.as_ref() != Some(&parent)
            || edge.scope.last().is_none_or(|owner| owner.parent != parent)
        {
            return;
        }
        let previous = previous.filter(|ancestor_visit| {
            ancestor_visit.parent == child
                && ancestor_visit.matches_authored_origin(self, draft)
                && ancestor_visit
                    .scope
                    .split_last()
                    .is_some_and(|(owner, ancestors)| {
                        owner.parent == child && ancestors == edge.scope.as_slice()
                    })
        });
        self.navigation.branch_caller = Some(Rc::new(BranchCaller {
            pin,
            view: draft.view,
            child,
            parent,
            scope: edge.scope,
            previous,
        }));
    }

    pub(in crate::studio) fn current_branch_caller(&self) -> Option<Rc<BranchCaller>> {
        let proof = self.navigation.branch_caller.as_ref()?;
        let draft = self.document.editable()?;
        if draft.selected.as_ref() != Some(&proof.parent)
            || !proof.matches_authored_origin(self, draft)
        {
            return None;
        }
        Some(proof.clone())
    }

    pub(in crate::studio) fn paint_branch_caller(
        &self,
        w: &Window,
        c: &App,
    ) -> Option<Rc<BranchCaller>> {
        self.reveal_transfer_available(w, c)
            .then(|| self.current_branch_caller())
            .flatten()
    }

    pub(in crate::studio) fn return_from_focused_branch_caller(
        &mut self,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(proof) = self.current_branch_caller() else {
            return;
        };
        if !self
            .canvas_controls
            .borrow()
            .get(&format!("node-{}", proof.parent.as_str()))
            .is_some_and(|parent| {
                parent.drawn
                    && parent.node.as_ref() == Some(&proof.parent)
                    && parent.focus.is_rendered(w)
                    && parent.focus.is_focused(w)
            })
        {
            return;
        }
        self.return_to_branch_caller(&proof, w, c);
    }

    pub(in crate::studio) fn return_to_branch_caller(
        &mut self,
        painted: &Rc<BranchCaller>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !self.reveal_transfer_available(w, c)
            || self.library_pressed
            || !self
                .current_branch_caller()
                .is_some_and(|proof| Rc::ptr_eq(&proof, painted))
        {
            return;
        }
        let away = self
            .document
            .editable()
            .and_then(|draft| draft.put_away_by(&painted.child));
        if away.is_some()
            && let Some(draft) = self.document.editable_mut()
        {
            // Its row comes back with the selection and takes the keyboard.
            draft.selected = Some(painted.child.clone());
            self.navigation.branch_caller = painted.previous.clone();
            w.focus(&self.focus, c);
            c.notify();
            return;
        }
        let Some(child) = self
            .canvas_controls
            .borrow()
            .get(&format!("node-{}", painted.child.as_str()))
            .filter(|child| {
                let bounds = child.bounds.get();
                child.drawn
                    && child.node.as_ref() == Some(&painted.child)
                    && child.focus.is_rendered(w)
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
        draft.selected = Some(painted.child.clone());
        self.navigation.branch_caller = painted.previous.clone();
        w.focus(&child.focus, c);
        self.reveal(child.bounds.get(), w);
        c.notify();
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "branch_caller_test.rs"]
mod tests;
