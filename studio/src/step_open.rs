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

    /// The card of the chosen step takes Enter, so a form that is left gives the
    /// keyboard back to it.
    pub(super) fn card_of_step(&self) -> FocusHandle {
        let node = self.document.editable().and_then(Draft::selected_node);
        let controls = self.canvas_controls.borrow();
        node.and_then(|node| controls.get(&format!("node-{}", node.id().as_str())))
            .map_or_else(|| self.focus.clone(), |control| control.focus.clone())
    }

    fn open_step_editor(&mut self, edit_message: bool, w: &mut Window, c: &mut Context<Self>) {
        if !self.leave_inline(w, c) || self.blocked(c) || !self.can_edit_step() {
            return;
        }
        // The keyboard comes back to the card when the form closes.
        let card = self.card_of_step();
        let Some(node) = self.document.editable().and_then(Draft::selected_node) else {
            return;
        };
        let is_log = matches!(node, Node::Action { action, .. }
            if (action.id(), action.version()) == (LOG.id, LOG.version));
        self.show_properties_tab();
        if !self.show_panel(Panel::Properties, w) {
            self.toggle_panel(Panel::Properties, w, c);
            self.drawer_from = Some(card);
        }
        self.go_into_step_form();
        self.settle_step_form(w, c);
        // The card may be out of view, and a wide form may come to lie over it.
        self.keep_chosen_step_in_sight(w, c);
        if self.shows_step_form() {
            c.notify();
            return;
        }
        if is_log && edit_message {
            self.edit_message(w, c);
        } else {
            self.focus_properties_entry(w, c);
        }
        c.notify();
    }

    /// The form that added the chosen step, with its settings. Nothing opens
    /// where they do not fit in one.
    pub(super) fn open_form_of_step(
        &mut self,
        card: FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let (Some(draft), Some(pin)) = (self.document.editable(), DraftPin::current(self)) else {
            return;
        };
        let Some(node) = draft.selected_node() else {
            return;
        };
        let id = node.id().clone();
        match node {
            Node::Action { action, .. } => {
                if self.offers_text_edit(action) {
                    self.reopen_compose_form(&pin, &id, card, w, c);
                } else if table_form::holds_formula(action) {
                    self.reopen_formula_form(&pin, &id, card, w, c);
                } else if table_form::holds_script(action) {
                    self.reopen_script_form(&pin, &id, card, w, c);
                } else if table_form::holds_read(action) {
                    self.reopen_read_form(&pin, &id, card, w, c);
                } else if action.is_table_step() {
                    if self.offers_table_edit(action) {
                        self.edit_saved_table(card, w, c);
                    }
                } else if (action.id(), action.version()) == (LOG.id, LOG.version) {
                    self.open_log_step(card, w, c);
                } else {
                    self.open_action_step(card, w, c);
                }
            }
            Node::Call { .. } => self.edit_call(card, w, c),
            Node::IfV2 { .. } => self.reopen_condition_form(&pin, &id, card, w, c),
            Node::ForEach { .. } => {
                let over_rows = self.reopen_row_loop_form(&pin, &id, card.clone(), w, c);
                if !over_rows {
                    self.open_loop_step(card, w, c);
                }
            }
            _ => {}
        }
    }

    fn open_log_step(&mut self, card: FocusHandle, w: &mut Window, c: &mut Context<Self>) {
        let look = (self.theme(), self.locale);
        let session = self.document_session.clone();
        let Some(draft) = self.document.editable() else {
            return;
        };
        let Some(form) = log_parts::Insert::of_step(draft, session, look, c) else {
            return;
        };
        let target = draft.target_after_selection();
        self.open_picker(target, Some(card), true, w, c);
        if let Some(picker) = &mut self.picker {
            picker.phase = Phase::Configure(&LOG, Box::new(form));
        }
    }

    /// A form switch always chooses exactly one step before opening its editor.
    pub(super) fn switch_to_step_form(&mut self, id: &Id, w: &mut Window, c: &mut Context<Self>) {
        if self.blocked(c) || !self.may_open_form(w) {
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
        if !self.shows_step_form() {
            self.show_chosen_step(w, c);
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

    /// What most people want from a step, and only what does something for the
    /// steps that are chosen. Everything else is on a key, on a button beside
    /// what it changes, and in the command window.
    pub(super) fn node_menu_entries(&self) -> Vec<Cmd> {
        let several = self.has_step_group();
        let block = { self.document.editable() }.is_some_and(|d| d.chosen_block().is_some());
        let useful = |cmd: &Cmd| match cmd {
            Cmd::EditStep => self.can_edit_step(),
            Cmd::RenameStep => self.can_rename(),
            Cmd::MakeBlock => several && self.block_reason(*cmd).is_none(),
            Cmd::TakeApart => block && self.block_reason(*cmd).is_none(),
            Cmd::RunUpTo => !several,
            Cmd::MakeSubflow => self.subflow_reason().is_none(),
            Cmd::StopBefore | Cmd::NoStopBefore => self.can_mark(*cmd == Cmd::StopBefore),
            _ => true,
        };
        STEP_MENU.into_iter().filter(useful).collect()
    }
}

/// In this order, in three parts: this step, more of it, and away with it.
const STEP_MENU: [Cmd; 11] = [
    Cmd::EditStep,
    Cmd::RenameStep,
    Cmd::MakeBlock,
    Cmd::TakeApart,
    Cmd::RunUpTo,
    Cmd::StopBefore,
    Cmd::NoStopBefore,
    Cmd::CopySteps,
    Cmd::Duplicate,
    Cmd::MakeSubflow,
    Cmd::Delete,
];
