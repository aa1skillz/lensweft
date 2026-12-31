//! What a card offers beside being chosen: open its form, and show the rows that
//! it gave in the last run.
use super::*;
use palette::Command as Cmd;

impl Studio {
    /// Only one step at a time has a form.
    pub(super) fn can_edit_step(&self) -> bool {
        self.document.editable().is_some_and(|draft| {
            draft.additional_steps.is_empty()
                && draft
                    .selected_node()
                    .is_some_and(Draft::supports_step_edits)
        })
    }

    /// A step, or a block, which has a name of its own.
    pub(super) fn can_rename(&self) -> bool {
        let block = { self.document.editable() }.and_then(Draft::chosen_block);
        block.is_some() || self.can_edit_step()
    }

    /// The same form that added the step, or its fields in Properties.
    pub(super) fn edit_step(&mut self, w: &mut Window, c: &mut Context<Self>) {
        self.open_step_editor(true, w, c);
    }

    fn open_step_editor(&mut self, edit_message: bool, w: &mut Window, c: &mut Context<Self>) {
        if self.blocked(c) || !self.can_edit_step() {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        let Some(node) = draft.selected_node() else {
            return;
        };
        let id = node.id().clone();
        let is_log = matches!(node, Node::Action { action, .. }
            if (action.id(), action.version()) == (LOG.id, LOG.version));
        let is_condition = matches!(node, Node::IfV2 { .. });
        let is_loop = matches!(node, Node::ForEach { .. });
        let is_call = matches!(node, Node::Call { .. });
        // The keyboard comes back to the card when the form closes.
        let card = { self.canvas_controls.borrow() }
            .get(&format!("node-{}", id.as_str()))
            .map_or_else(|| self.focus.clone(), |control| control.focus.clone());
        if let Node::Action { action, .. } = node {
            if self.offers_text_edit(action)
                && let Some(pin) = DraftPin::current(self)
            {
                self.reopen_compose_form(&pin, &id, card, w, c);
                return;
            }
            if table_form::holds_formula(action)
                && let Some(pin) = DraftPin::current(self)
            {
                self.reopen_formula_form(&pin, &id, card, w, c);
                return;
            }
            if table_form::holds_script(action)
                && let Some(pin) = DraftPin::current(self)
            {
                self.reopen_script_form(&pin, &id, card, w, c);
                return;
            }
            if table_form::holds_read(action)
                && let Some(pin) = DraftPin::current(self)
            {
                self.reopen_read_form(&pin, &id, card, w, c);
                return;
            }
            if self.offers_table_edit(action) && self.edit_saved_table(card.clone(), w, c) {
                return;
            }
            let draft = self.document.editable().expect("it is still open");
            if let Some(entry) = Self::all_fields_form(draft) {
                self.edit_every_field(entry, card, w, c);
                return;
            }
        }
        if is_call {
            self.edit_call(card, w, c);
            return;
        }
        if is_condition && let Some(pin) = DraftPin::current(self) {
            self.reopen_condition_form(&pin, &id, card, w, c);
            return;
        }
        if is_loop
            && let Some(pin) = DraftPin::current(self)
            && self.reopen_row_loop_form(&pin, &id, card.clone(), w, c)
        {
            return;
        }
        if !self.show_panel(Panel::Properties, w) {
            self.toggle_panel(Panel::Properties, w, c);
            self.drawer_from = Some(card);
        }
        if is_log && edit_message {
            self.edit_message(w, c);
        } else {
            self.focus_properties_entry(w, c);
        }
        c.notify();
    }

    /// A form switch always chooses exactly one step before opening its editor.
    pub(super) fn switch_to_step_form(&mut self, id: &Id, w: &mut Window, c: &mut Context<Self>) {
        if self.blocked(c) || !w.is_window_active() {
            return;
        }
        let Some(draft) = self
            .document
            .editable_mut()
            .filter(|draft| draft.node(id).is_some())
        else {
            return;
        };
        draft.select_steps(id, false, false);
        self.retire_branch_caller();
        self.follow_step(id, w, c);
        self.open_step_editor(false, w, c);
        if self.picker.is_none() {
            self.show_chosen_step(w, c);
            self.show_properties_tab();
            if !self.show_panel(Panel::Properties, w) {
                self.toggle_panel(Panel::Properties, w, c);
            }
            self.focus_properties_entry(w, c);
        }
        c.notify();
    }

    /// The chosen step, when the last run kept rows of it.
    pub(super) fn step_with_data(&self) -> Option<Id> {
        let draft = self.document.editable()?;
        let id = draft
            .selected
            .clone()
            .filter(|_| draft.additional_steps.is_empty())?;
        self.run_has_rows_of(&id).then_some(id)
    }

    pub(super) fn show_step_data(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if let Some(step) = self.step_with_data() {
            self.open_rows_of(&step, w, c);
        }
    }

    pub(super) fn node_menu_entries(&self) -> Vec<Cmd> {
        let folds = self.document.editable().map(Draft::fold_commands);
        let own = [
            Cmd::EditStep,
            Cmd::RenameStep,
            Cmd::ShowData,
            Cmd::RunUpTo,
            Cmd::CopySteps,
            Cmd::CutSteps,
            Cmd::PasteSteps,
            Cmd::Duplicate,
            Cmd::Earlier,
            Cmd::Later,
            Cmd::Delete,
            Cmd::Undo,
        ];
        let blocks = [Cmd::MakeBlock, Cmd::TakeApart];
        let blocks = blocks
            .into_iter()
            .filter(|cmd| self.block_reason(*cmd).is_none());
        let subflow = self.subflow_reason().is_none().then_some(Cmd::MakeSubflow);
        let stop = [Cmd::StopBefore, Cmd::NoStopBefore];
        let stop = stop
            .into_iter()
            .filter(|cmd| self.can_mark(*cmd == Cmd::StopBefore));
        let blocks = blocks.chain(subflow).chain(stop);
        let block = { self.document.editable() }.is_some_and(|d| d.chosen_block().is_some());
        let folds = folds.into_iter().flatten();
        let folds = folds.filter(|_| block || !self.has_step_group());
        own.into_iter().chain(blocks).chain(folds).collect()
    }
}
