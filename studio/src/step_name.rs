//! The name that a user gives a step, written where the name stands.
use super::*;
use crate::catalog::Msg;
use palette::Command as Cmd;

pub(super) const LONGEST: usize = 120;
const BLOCK_NAME: Msg = Msg::Source("Name of the block", "Tên của khối");
const NAME: Msg = Msg::Source("Name of the step", "Tên của bước");
const SUBFLOW_NAME: Msg = Msg::Source("Name of the subflow", "Tên của quy trình con");

#[derive(Clone, PartialEq, Eq)]
enum Named {
    Step(Id),
    Block(Id),
    /// The card, and the subflow that only this card runs.
    Subflow(Id, Id),
}

pub(super) struct StepName {
    named: Named,
    input: Entity<TextInput>,
    _leave: gpui::Subscription,
}

impl Draft {
    pub(super) fn has_own_name(&self, step: &Id) -> bool {
        self.workflow_draft().node_label(step).is_some()
    }
}

impl Studio {
    pub(super) fn start_step_name(&mut self, w: &mut Window, c: &mut Context<Self>) {
        if self.blocked(c) || self.property.is_some() || !self.can_rename() {
            return;
        }
        self.finish_step_name(true, w, c);
        let theme = self.theme();
        let Some((named, name)) = self.document.editable().and_then(|draft| {
            if let Some(block) = draft.chosen_block() {
                return Some((Named::Block(block.id), block.name));
            }
            let node = draft.selected_node()?;
            if let Some((subflow, name)) = draft.names_its_subflow(node) {
                return Some((Named::Subflow(node.id().clone(), subflow), name));
            }
            let name = draft.localized_title(node, self.locale).to_owned();
            Some((Named::Step(node.id().clone()), name))
        }) else {
            return;
        };
        let label = self.locale.label(match named {
            Named::Step(_) => NAME,
            Named::Block(_) => BLOCK_NAME,
            Named::Subflow(..) => SUBFLOW_NAME,
        });
        let input = c.new(|c| TextInput::new(theme, label, label, c).with_offered_value(&name));
        let focus = input.focus_handle(c);
        let leave = c.on_focus_out(&focus, w, |s, _, w, c| {
            s.finish_step_name(true, w, c);
        });
        w.focus(&focus, c);
        self.step_name = Some(StepName {
            named,
            input,
            _leave: leave,
        });
        c.notify();
    }

    /// Whether a name was being written. Leaving the field keeps the name, like
    /// Enter; Escape does not.
    pub(super) fn finish_step_name(
        &mut self,
        keep: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) -> bool {
        if { self.step_name.as_ref() }.is_some_and(|name| name.input.read(c).is_composing()) {
            return true;
        }
        let Some(StepName { named, input, .. }) = self.step_name.take() else {
            return false;
        };
        c.notify();
        let own = input.focus_handle(c).is_focused(w);
        let name: String = input.read(c).value().trim().chars().take(LONGEST).collect();
        let step = match named {
            Named::Step(step) => step,
            Named::Block(block) => {
                if keep && !name.is_empty() {
                    self.name_one_block(&block, name);
                }
                if own {
                    self.focus_selection(w, c);
                }
                return true;
            }
            Named::Subflow(_, subflow) => {
                if keep {
                    self.name_one_subflow(&subflow, &name);
                }
                if own {
                    self.focus_selection(w, c);
                }
                return true;
            }
        };
        let plain = |draft: &Draft| {
            let node = draft.root().locate(&step).map(|(seq, at)| &seq.nodes[at]);
            node.map(|node| draft.localized_title(node, self.locale).to_owned())
        };
        let shown = self.document.editable().and_then(plain);
        if keep
            && self.in_memory.is_none()
            && shown.is_some_and(|shown| shown != name)
            && let Some(draft) = self.document.editable_mut()
        {
            let command = lensweft_editor::Command::RenameStep {
                workflow: draft.document().id().clone(),
                revision: draft.document().revision(),
                node_id: step,
                // Without a name of its own a step has the name of its action.
                label: (!name.is_empty()).then_some(name),
            };
            match draft.edit_steps(command) {
                Ok(()) => self.set_notice(
                    Msg::Source(
                        "Step renamed · Ctrl+Z to undo",
                        "Đã đổi tên bước · Ctrl+Z để hoàn tác",
                    ),
                    false,
                ),
                Err(error) => self.report_step_edit_refusal(error),
            }
        }
        if own {
            self.focus_selection(w, c);
        }
        true
    }

    fn name_one_block(&mut self, id: &Id, name: String) {
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        let mut blocks = draft.step_blocks().into_iter();
        if self.in_memory.is_some() || !blocks.any(|one| one.id == *id && one.name != name) {
            return;
        }
        match draft.rename_block(id, name) {
            Ok(()) => self.set_notice(
                Msg::Source(
                    "Block renamed · Ctrl+Z to undo",
                    "Đã đổi tên khối · Ctrl+Z để hoàn tác",
                ),
                false,
            ),
            Err(error) => self.report_step_edit_refusal(error),
        }
    }

    fn name_one_subflow(&mut self, id: &Id, name: &str) {
        if self.in_memory.is_some() || name.is_empty() {
            return;
        }
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        if { draft.document().subflow(id) }.is_none_or(|one| one.name == name) {
            return;
        }
        match draft.rename_subflow(id, name) {
            Ok(()) => self.set_notice(
                Msg::Source(
                    "Subflow renamed · Ctrl+Z to undo",
                    "Đã đổi tên quy trình con · Ctrl+Z để hoàn tác",
                ),
                false,
            ),
            Err(error) => self.report_step_edit_refusal(error),
        }
    }

    pub(super) fn step_name_input(&self, step: &Id, c: &Context<Self>) -> Option<AnyElement> {
        let named = &self.step_name.as_ref()?.named;
        let on_card = matches!(named, Named::Step(id) | Named::Subflow(id, _) if id == step);
        on_card.then(|| self.name_input(named, c)).flatten()
    }

    pub(super) fn block_name_input(&self, block: &Id, c: &Context<Self>) -> Option<AnyElement> {
        self.name_input(&Named::Block(block.clone()), c)
    }

    fn name_input(&self, named: &Named, c: &Context<Self>) -> Option<AnyElement> {
        let name = { self.step_name.as_ref() }.filter(|name| name.named == *named)?;
        Some(
            div()
                .id("step-name")
                .debug_selector(|| "step-name".into())
                .key_context("StepName")
                .min_w_0()
                .w_full()
                .bg(rgb(self.theme().workspace))
                // A press in the field is not one on the card.
                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                .on_click(|_, _, c| c.stop_propagation())
                .on_action(c.listener(|s, _: &Submit, w, c| {
                    s.finish_step_name(true, w, c);
                }))
                .on_action(c.listener(|s, _: &Dismiss, w, c| {
                    s.finish_step_name(false, w, c);
                }))
                .child(name.input.clone())
                .into_any_element(),
        )
    }

    /// Two clicks on a name that the user gave write another one.
    pub(super) fn names_step(&mut self, step: &Id, w: &mut Window, c: &mut Context<Self>) -> bool {
        let own = { self.document.editable() }.is_some_and(|draft| draft.has_own_name(step));
        if own {
            self.execute(Cmd::RenameStep, w, c);
        }
        own && self.step_name.is_some()
    }
}
