//! A structural If has no action descriptor. Offer it at an exact root slot
//! in the existing picker, using Editor's Boolean availability query.
use super::*;
use lensweft_editor::{Command, IfV2Condition, IfV2Target};

pub(super) struct IfOffer {
    pin: DraftPin,
    choice: Option<IfV2Condition>,
    pub(super) focus: [FocusHandle; 2],
}

impl IfOffer {
    pub(super) fn new(pin: DraftPin, cx: &App) -> Self {
        Self {
            pin,
            choice: None,
            focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
        }
    }
}

impl Studio {
    fn if_choices(&self, picker: &Picker, cx: &App) -> Option<Vec<IfV2Condition>> {
        if self.file_busy
            || !picker.searching()
            || picker.action_preview.is_some()
            || picker.family_menu_open
            || picker.is_composing(cx)
            || picker.filter.group.is_some()
            || !picker.typed_if.pin.matches(self)
            || !matches!(
                crate::catalog::fold_search(picker.value(cx)).trim(),
                "if" | "neu" | "control.if" | "ifv2"
            )
        {
            return None;
        }
        let draft = self.document.editable()?;
        let available = draft
            .editor()
            .if_v2_sources(IfV2Target::Insert(&picker.target.slot))
            .ok()?;
        Some(
            available
                .into_iter()
                .cloned()
                .map(IfV2Condition::Variable)
                .chain([IfV2Condition::Literal(true), IfV2Condition::Literal(false)])
                .collect(),
        )
    }

    pub(super) fn typed_if_offer(
        &self,
        picker: &Picker,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let choices = self.if_choices(picker, cx)?;
        let locale = picker.filter.locale;
        let draft = self.document.editable()?;
        let selected = picker
            .typed_if
            .choice
            .as_ref()
            .filter(|choice| choices.contains(choice));
        let name = match selected {
            Some(IfV2Condition::Variable(id)) => {
                let var = draft.document().variables().iter().find(|v| &v.id == id)?;
                format!("{} · {}", var.name, id.as_str())
            }
            Some(IfV2Condition::Literal(flag)) => locale
                .label(if *flag { Msg::True } else { Msg::False })
                .into(),
            // Rules are no choice of this picker.
            Some(IfV2Condition::Rules(_)) | None => locale
                .label(Msg::Source(
                    "Choose Boolean condition",
                    "Chọn điều kiện Boolean",
                ))
                .to_owned(),
        };
        let label = locale.label(Msg::Source("Add If", "Thêm If"));
        let mut line = div()
            .flex()
            .items_center()
            .min_w_0()
            .gap_2()
            .px(px(5.))
            .child(library::step_tile("control.if", theme));
        for (index, selector, title) in [
            (0, "picker-if-condition", name),
            (1, "picker-if-add", label.to_owned()),
        ] {
            if index == 1 && selected.is_none() {
                continue;
            }
            let focus = picker.typed_if.focus[index].clone();
            let click = focus.clone();
            let expected = selected.cloned();
            let key_expected = expected.clone();
            line = line.child(
                button(theme, &focus)
                    .debug_selector(move || selector.into())
                    .track_focus(&focus)
                    .aria_label(title.clone())
                    .aria_keyshortcuts("Space Enter")
                    .when(index == 0, |b| b.flex_1())
                    .min_w_0()
                    .h(px(32.))
                    .px_2()
                    .child(div().truncate().child(title))
                    .on_click(cx.listener(move |s, _, w, c| {
                        s.activate_if_choice(index, &click, &expected, w, c)
                    }))
                    .capture_key_down(cx.listener(move |s, event: &KeyDownEvent, w, c| {
                        if focus.is_focused(w)
                            && !event.keystroke.modifiers.modified()
                            && matches!(event.keystroke.key.as_str(), "space" | "enter")
                        {
                            w.prevent_default();
                            c.stop_propagation();
                            if !event.is_held {
                                s.activate_if_choice(index, &focus, &key_expected, w, c);
                            }
                        }
                    })),
            );
        }
        Some(line.into_any_element())
    }

    fn activate_if_choice(
        &mut self,
        index: usize,
        painted: &FocusHandle,
        expected: &Option<IfV2Condition>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.picker.as_ref() else {
            return;
        };
        if !w.is_window_active()
            || !painted.is_rendered(w)
            || &picker.typed_if.focus[index] != painted
            || &picker.typed_if.choice != expected
        {
            return;
        }
        let Some(choices) = self.if_choices(picker, cx) else {
            return;
        };
        if index == 0 {
            let next = expected
                .as_ref()
                .and_then(|choice| choices.iter().position(|v| v == choice))
                .map_or(0, |i| (i + 1) % choices.len());
            self.picker.as_mut().unwrap().typed_if.choice = Some(choices[next].clone());
            w.focus(painted, cx);
            cx.notify();
            return;
        }
        let Some(condition) = expected.as_ref().filter(|choice| choices.contains(choice)) else {
            return;
        };
        let anchor = self.capture_insert_edit_point(&picker.target, w);
        let slot = picker.target.slot.clone();
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        let node_id = draft.fresh_authored_id("if", slot.revision);
        let command = Command::InsertIfV2 {
            slot,
            node_id: node_id.clone(),
            condition: condition.clone(),
        };
        if draft.workflow_draft_mut().dispatch(command).is_err() {
            self.picker.as_mut().unwrap().error = Some(self.locale.label(Msg::FormStale));
            cx.notify();
            return;
        }
        draft.selected = Some(node_id);
        draft.additional_steps.clear();
        self.set_notice(Msg::ActionUpdated, false);
        self.close_picker(w, cx);
        if let Some(anchor) = anchor {
            self.finish_insert_edit_point(anchor, w, cx);
        }
    }
}
