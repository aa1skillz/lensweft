//! The name that a user gives a step, written where the name stands.
use super::*;
use crate::catalog::Msg;
use palette::Command as Cmd;

const LONGEST: usize = 120;
const NAME: Msg = Msg::Source("Name of the step", "Tên của bước");

pub(super) struct StepName {
    step: Id,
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
        if self.blocked(c) || self.property.is_some() || !self.can_edit_step() {
            return;
        }
        self.finish_step_name(true, w, c);
        let theme = self.theme();
        let Some((step, name)) = self.document.editable().and_then(|draft| {
            let node = draft.selected_node()?;
            let name = draft.localized_title(node, self.locale).to_owned();
            Some((node.id().clone(), name))
        }) else {
            return;
        };
        let label = self.locale.label(NAME);
        let input = c.new(|c| TextInput::new(theme, label, label, c).with_offered_value(&name));
        let focus = input.focus_handle(c);
        let leave = c.on_focus_out(&focus, w, |s, _, w, c| {
            s.finish_step_name(true, w, c);
        });
        w.focus(&focus, c);
        self.step_name = Some(StepName {
            step,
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
        let Some(StepName { step, input, .. }) = self.step_name.take() else {
            return false;
        };
        c.notify();
        let own = input.focus_handle(c).is_focused(w);
        let name: String = input.read(c).value().trim().chars().take(LONGEST).collect();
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

    pub(super) fn step_name_input(&self, step: &Id, c: &Context<Self>) -> Option<AnyElement> {
        let name = self.step_name.as_ref().filter(|name| name.step == *step)?;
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
