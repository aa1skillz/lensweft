//! What is done with the chosen steps, one or several: copy, cut, paste, and for
//! a group also delete, duplicate and move. Each is one edit with one Undo; when
//! it cannot be done as a whole, nothing changes and the reason is told.
use super::*;
use crate::catalog::Msg;
use lensweft_editor::{
    BranchStep, CopiedSteps, EditError, InsertionSlot, Scalar, Variable, workflow::DraftEditError,
};
use palette::Command as Cmd;

/// Why the chosen steps cannot be taken as one group.
const FIXED: Msg = Msg::Source(
    "One of these steps can only be viewed in this version.",
    "Một trong các bước này chỉ xem được ở phiên bản này.",
);

const NOT_FROM_HERE: Msg = Msg::Source(
    "The copied steps are from another workflow and cannot be pasted here.",
    "Các bước đã sao chép thuộc quy trình khác nên không dán vào đây được.",
);

pub(super) fn steps_word(count: usize, locale: Locale) -> String {
    match (locale, count) {
        (Locale::En, 1) => "1 step".into(),
        (Locale::En, _) => format!("{count} steps"),
        (Locale::Vi, _) => format!("{count} bước"),
    }
}

/// The step that was copied has a name to tell, the copy has none.
fn told_of_the_original(error: DraftEditError, ids: &[(Id, Id)]) -> DraftEditError {
    match error {
        DraftEditError::Edit(EditError::UnavailableBinding { node, variable }) => {
            let from = ids.iter().find(|(_, fresh)| *fresh == node);
            let node = from.map_or(node, |(old, _)| old.clone());
            DraftEditError::Edit(EditError::UnavailableBinding { node, variable })
        }
        error => error,
    }
}

/// The sequence around all of the steps, and the steps in the order of the
/// workflow. They can stand in different branches inside it.
type Chosen = (Vec<BranchStep>, Vec<Id>);

impl Draft {
    /// The chosen steps. What is chosen inside a chosen loop or If goes with it.
    pub(super) fn chosen_steps(&self) -> Option<Result<Chosen, Msg>> {
        fn visit<'a>(draft: &Draft, sequence: &Sequence<'a>, found: &mut Vec<Found<'a>>) {
            for node in sequence.nodes {
                if draft.step_selected(node.id()) {
                    found.push((sequence.scope.clone(), node));
                    continue;
                }
                for (arm, nodes) in node.arms() {
                    visit(draft, &sequence.branch(node.id(), arm, nodes), found);
                }
            }
        }
        type Found<'a> = (Vec<BranchStep>, &'a Node);
        let mut found = Vec::new();
        visit(self, &self.root(), &mut found);
        let mut around = found.first()?.0.clone();
        for (scope, _) in &found {
            let same = around.iter().zip(scope).take_while(|(a, b)| a == b);
            around.truncate(same.count());
        }
        if !(found.iter()).all(|(_, node)| Self::supports_step_edits(node)) {
            return Some(Err(FIXED));
        }
        let ids = found.iter().map(|(_, node)| node.id().clone()).collect();
        Some(Ok((around, ids)))
    }

    /// Whether this place is in a branch of one of the chosen steps.
    pub(super) fn goes_into_chosen(&self, slot: &InsertionSlot) -> bool {
        let mut around = slot.scope.iter();
        around.any(|step| self.step_selected(&step.parent))
    }

    pub(super) fn chosen(&self) -> Result<Chosen, DraftEditError> {
        match self.chosen_steps() {
            Some(Ok(chosen)) => Ok(chosen),
            _ => Err(DraftEditError::Edit(EditError::InvalidScope)),
        }
    }

    pub(super) fn copy_chosen(&self) -> Option<CopiedSteps> {
        let (scope, ids) = self.chosen().ok()?;
        self.workflow_draft().copy_steps(&scope, &ids).ok()
    }

    /// The step to choose when these are gone.
    fn beside(&self, ids: &[Id]) -> Option<Id> {
        let (sequence, last) = self.root().locate(ids.last()?)?;
        let (before, after) = sequence.nodes.split_at(last);
        let mut near = after.iter().chain(before.iter().rev());
        near.find(|node| !ids.contains(node.id()))
            .map(|node| node.id().clone())
            .or_else(|| sequence.scope.last().map(|step| step.parent.clone()))
    }

    pub(super) fn delete_chosen(&mut self) -> Result<(), DraftEditError> {
        let (scope, nodes) = self.chosen()?;
        let survivor = self.beside(&nodes);
        let command = lensweft_editor::Command::DeleteSteps {
            workflow: self.document().id().clone(),
            revision: self.document().revision(),
            scope,
            nodes,
        };
        self.edit_steps(command)?;
        self.additional_steps.clear();
        self.selected = survivor;
        Ok(())
    }

    /// The gap that the group goes to for one place earlier or later.
    pub(super) fn next_to_chosen(&self, later: bool) -> Option<InsertionSlot> {
        let (_, ids) = self.chosen().ok()?;
        let (sequence, first) = self.root().locate(ids.first()?)?;
        let (end, last) = self.root().locate(ids.last()?)?;
        // One place earlier or later says nothing for steps of several branches.
        let direct = sequence.nodes.iter().map(Node::id);
        if end.scope != sequence.scope || direct.filter(|id| ids.contains(id)).count() < ids.len() {
            return None;
        }
        let at = if later {
            (last + 1 < sequence.nodes.len()).then_some(last + 2)?
        } else {
            first.checked_sub(1)?
        };
        Some(self.past_folded(sequence.target(at).slot, later))
    }

    pub(super) fn move_chosen(&mut self, slot: &InsertionSlot) -> Result<(), DraftEditError> {
        let (_, nodes) = self.chosen()?;
        self.edit_steps(lensweft_editor::Command::MoveSteps {
            slot: slot.clone(),
            nodes,
        })
    }

    /// Copies go in with results of their own, and are chosen after that. In
    /// another branch the table that they read may not be there. Then they read
    /// the one made last before this place; its name comes back to be told.
    pub(super) fn paste_steps(
        &mut self,
        steps: &CopiedSteps,
        slot: InsertionSlot,
    ) -> Result<Option<String>, DraftEditError> {
        let refused = match self.paste_as_they_are(steps, slot.clone()) {
            Ok(()) => return Ok(None),
            Err(error) => error,
        };
        let Some((steps, table)) = self.on_the_nearest_table(steps, &slot, &refused) else {
            return Err(refused);
        };
        match self.paste_as_they_are(&steps, slot) {
            Ok(()) => Ok(Some(table)),
            // What was wrong with the steps as they were copied says more.
            Err(_) => Err(refused),
        }
    }

    /// What [`Self::paste_steps`] would answer. Nothing changes.
    pub(super) fn would_paste(
        &self,
        steps: &CopiedSteps,
        slot: &InsertionSlot,
    ) -> Result<Option<String>, DraftEditError> {
        let check = |steps: &CopiedSteps| {
            let (command, ids) = self.paste_command(steps, slot.clone());
            let done = self.workflow_draft().would_take(command);
            done.map_err(|error| told_of_the_original(error, &ids))
        };
        let refused = match check(steps) {
            Ok(()) => return Ok(None),
            Err(error) => error,
        };
        match self.on_the_nearest_table(steps, slot, &refused) {
            Some((steps, table)) if check(&steps).is_ok() => Ok(Some(table)),
            _ => Err(refused),
        }
    }

    pub(super) fn would_move(
        &self,
        nodes: &[Id],
        slot: &InsertionSlot,
    ) -> Result<(), DraftEditError> {
        self.workflow_draft()
            .would_take(lensweft_editor::Command::MoveSteps {
                slot: slot.clone(),
                nodes: nodes.to_vec(),
            })
    }

    /// The steps on the table made last before this place, and its name, when
    /// they were refused only because their own table is not there.
    fn on_the_nearest_table(
        &self,
        steps: &CopiedSteps,
        slot: &InsertionSlot,
        refused: &DraftEditError,
    ) -> Option<(CopiedSteps, String)> {
        let DraftEditError::Edit(EditError::UnavailableBinding { variable, .. }) = refused else {
            return None;
        };
        let near = self.editor().prior_tables(slot).ok()?;
        let near = near.first().map(|id| (*id).clone())?;
        let is_table = |one: &Variable| one.id == *variable && one.ty == Scalar::DataTable;
        self.document()
            .variables()
            .iter()
            .find(|one| is_table(one))?;
        let name = self.variable_name(&near)?.to_owned();
        Some((steps.reading(variable, &near).ok()?, name))
    }

    /// The edit that puts copies there, and the fresh ID of each step.
    fn paste_command(
        &self,
        steps: &CopiedSteps,
        slot: InsertionSlot,
    ) -> (lensweft_editor::Command, Vec<(Id, Id)>) {
        let revision = slot.revision;
        let ids: Vec<_> = steps
            .ids()
            .enumerate()
            .map(|(n, old)| {
                let fresh = self.fresh_authored_id(&format!("copy{n}"), revision);
                (old.clone(), fresh)
            })
            .collect();
        let mut names = Vec::new();
        let locals: Vec<_> = steps
            .declares(self.document())
            .into_iter()
            .enumerate()
            .map(|(n, old)| {
                let name = self.free_name(&old.name, &names);
                names.push(name.clone());
                let local = Variable {
                    id: self.fresh_authored_id(&format!("item{n}"), revision),
                    name,
                    ..old.clone()
                };
                (old.id.clone(), local)
            })
            .collect();
        let command = lensweft_editor::Command::InsertSteps {
            slot,
            steps: Box::new(steps.clone()),
            nodes: ids.clone(),
            locals,
        };
        (command, ids)
    }

    fn paste_as_they_are(
        &mut self,
        steps: &CopiedSteps,
        slot: InsertionSlot,
    ) -> Result<(), DraftEditError> {
        let (command, ids) = self.paste_command(steps, slot);
        let blocks = self.step_blocks().into_iter().map(|block| block.id);
        let blocks = blocks.collect();
        self.edit_steps(command)
            .map_err(|error| told_of_the_original(error, &ids))?;
        // The copy of a block comes in as one card.
        self.folded_blocks
            .extend(step_blocks::new_blocks(&blocks, self));
        // Those at the top of the group, not the ones inside them.
        let first = &ids[0].1;
        let (sequence, at) = self.root().locate(first).expect("the copies are there");
        let mut new = sequence.nodes[at..at + steps.len()].iter();
        let new: Vec<_> = new.by_ref().map(|node| node.id().clone()).collect();
        self.selected = new.first().cloned();
        self.additional_steps = new.into_iter().skip(1).collect();
        Ok(())
    }

    /// All steps beside the chosen one, or those of the workflow itself.
    pub(super) fn choose_all_steps(&mut self) -> bool {
        let sequence = self
            .selected
            .as_ref()
            .and_then(|id| self.root().locate(id))
            .map_or_else(|| self.root(), |(sequence, _)| sequence);
        let all: Vec<_> = sequence.nodes.iter().map(|n| n.id().clone()).collect();
        let Some(first) = self
            .selected
            .clone()
            .filter(|id| all.contains(id))
            .or_else(|| all.first().cloned())
        else {
            return false;
        };
        self.additional_steps = all.into_iter().filter(|id| *id != first).collect();
        self.selected = Some(first);
        true
    }

    /// The step under the pointer is chosen; a group that it is part of stays.
    pub(super) fn choose_for_menu(&mut self, id: &Id) {
        if !self.step_selected(id) {
            self.additional_steps.clear();
        } else if self.selected.as_ref() != Some(id) {
            self.additional_steps.remove(id);
            self.additional_steps.extend(self.selected.take());
        }
        self.selected = Some(id.clone());
    }
}

impl Studio {
    pub(super) fn has_step_group(&self) -> bool {
        self.document
            .editable()
            .is_some_and(|draft| !draft.additional_steps.is_empty())
    }

    /// Why a command on the chosen steps does nothing now.
    pub(super) fn group_reason(&self, cmd: Cmd) -> Option<&'static str> {
        let draft = self.document.editable()?;
        if cmd == Cmd::PasteSteps {
            let words = match &self.copied_steps {
                None => Msg::Source("Copy a step first.", "Hãy sao chép một bước trước."),
                Some(steps) if steps.workflow() != draft.document().id() => NOT_FROM_HERE,
                Some(_) => return None,
            };
            return Some(self.locale.label(words));
        }
        let chosen = match draft.chosen_steps() {
            Some(Ok(_)) => None,
            Some(Err(words)) => Some(words),
            None => Some(Msg::Source(
                "Choose a step first.",
                "Hãy chọn một bước trước.",
            )),
        };
        let edge = match cmd {
            Cmd::Earlier if draft.next_to_chosen(false).is_none() => Some(Msg::SequenceUnavailable),
            Cmd::Later if draft.next_to_chosen(true).is_none() => Some(Msg::SequenceUnavailable),
            _ => None,
        };
        chosen.or(edge).map(|words| self.locale.label(words))
    }

    pub(super) fn group_command(&mut self, cmd: Cmd, w: &mut Window, c: &mut Context<Self>) {
        if let Some(reason) = self.group_reason(cmd) {
            self.set_status(reason, true);
            c.notify();
            return;
        }
        let locale = self.locale;
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        let count = draft.additional_steps.len() + 1;
        let steps = steps_word(count, locale);
        let undo = locale.label(Msg::Source("Ctrl+Z to undo", "Ctrl+Z để hoàn tác"));
        let (done, says) = match cmd {
            // Nothing changes yet: the places to choose from show now.
            Cmd::CopySteps | Cmd::CutSteps => {
                let (Some(copied), Ok((_, ids))) = (draft.copy_chosen(), draft.chosen()) else {
                    return;
                };
                self.copied_steps = Some(copied);
                self.start_placing((cmd == Cmd::CutSteps).then_some(ids), w, c);
                return;
            }
            Cmd::Duplicate => {
                let Some(copied) = draft.copy_chosen() else {
                    return;
                };
                let slot = draft.after_chosen();
                let done = draft.paste_steps(&copied, slot).map(|_| ());
                let says = match locale {
                    Locale::En => format!("{steps} duplicated · {undo}"),
                    Locale::Vi => format!("Đã nhân bản {steps} · {undo}"),
                };
                (done, says)
            }
            Cmd::Delete => {
                let says = match locale {
                    Locale::En => format!("{steps} deleted · {undo}"),
                    Locale::Vi => format!("Đã xóa {steps} · {undo}"),
                };
                (draft.delete_chosen(), says)
            }
            Cmd::Earlier | Cmd::Later => {
                let Some(slot) = draft.next_to_chosen(cmd == Cmd::Later) else {
                    return;
                };
                let says = match locale {
                    Locale::En => format!("{steps} moved · {undo}"),
                    Locale::Vi => format!("Đã chuyển {steps} · {undo}"),
                };
                (draft.move_chosen(&slot), says)
            }
            _ => return,
        };
        self.end_group_edit(done, says, w, c);
    }

    /// At `slot`, or after the last chosen step.
    pub(super) fn paste_copied(
        &mut self,
        slot: Option<InsertionSlot>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if let Some(reason) = self.group_reason(Cmd::PasteSteps) {
            self.set_status(reason, true);
            c.notify();
            return;
        }
        let locale = self.locale;
        let (Some(copied), Some(draft)) = (self.copied_steps.clone(), self.document.editable_mut())
        else {
            return;
        };
        let slot = slot.unwrap_or_else(|| draft.after_chosen());
        if self.placing.as_ref().is_some_and(|p| p.moves.is_some()) {
            self.move_to(&slot, w, c);
            return;
        }
        let done = draft.paste_steps(&copied, slot);
        if done.is_ok() {
            self.placing = None;
        }
        let steps = steps_word(copied.len(), locale);
        let table = done.as_ref().ok().cloned().flatten();
        let says = match (locale, table) {
            (Locale::En, None) => format!("{steps} pasted · Ctrl+Z to undo"),
            (Locale::Vi, None) => format!("Đã dán {steps} · Ctrl+Z để hoàn tác"),
            (Locale::En, Some(table)) => {
                format!("{steps} pasted, now working on “{table}” · Ctrl+Z to undo")
            }
            (Locale::Vi, Some(table)) => {
                format!("Đã dán {steps}, giờ làm việc trên «{table}» · Ctrl+Z để hoàn tác")
            }
        };
        self.end_group_edit(done.map(|_| ()), says, w, c);
    }

    pub(super) fn end_group_edit(
        &mut self,
        done: Result<(), DraftEditError>,
        says: String,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        match done {
            Ok(()) => {
                c.stop_active_drag(w);
                self.retire_branch_caller();
                // A new card is drawn first. Then it can have the keyboard.
                self.focus_selection(w, c);
                c.on_next_frame(w, |s, w, c| s.focus_selection(w, c));
                self.set_status(says, false);
            }
            Err(error) => self.report_step_edit_refusal(error),
        }
        c.notify();
    }

    /// Ctrl+C, Ctrl+X, Ctrl+V and Ctrl+A on the canvas. A text field has these
    /// keys for itself and never gets here.
    pub(super) fn steps_shortcut(&mut self, cmd: Cmd, w: &mut Window, c: &mut Context<Self>) {
        if self.blocked(c) || !w.is_window_active() {
            return;
        }
        // On a place between two steps, Paste goes exactly there.
        let slot = self
            .canvas_controls
            .borrow()
            .values()
            .find(|control| control.focus.is_focused(w))
            .and_then(|control| Some(control.target.as_ref()?.slot.clone()));
        if cmd == Cmd::PasteSteps && slot.is_some() {
            self.paste_copied(slot, w, c);
        } else {
            self.execute(cmd, w, c);
        }
    }

    pub(super) fn choose_all(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if let Some(draft) = self.document.editable_mut()
            && draft.choose_all_steps()
        {
            self.retire_branch_caller();
            self.focus_selection(w, c);
            c.notify();
        }
    }
}

impl Draft {
    /// The gap after the last chosen step of the sequence.
    pub(super) fn after_chosen(&self) -> InsertionSlot {
        let last = match self.chosen_steps() {
            Some(Ok((_, ids))) => ids.last().cloned(),
            _ => self.selected.clone(),
        };
        let root = self.root();
        last.and_then(|id| root.locate(&id))
            .map(|(sequence, at)| sequence.target(at + 1).slot)
            .unwrap_or_else(|| {
                let root = self.root();
                root.target(root.nodes.len()).slot
            })
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "step_groups_test.rs"]
mod tests;
