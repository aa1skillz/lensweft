//! Stage only the selected literal. Reopen the pinned child for each Apply so
//! a parent refusal cannot leave an edited child behind in the visit.
use super::*;

pub(super) const READ_ONLY: Msg = Msg::Source("View only", "Chỉ xem");

pub(super) fn card_label(visit: &Visit, node: &Node) -> Msg {
    if visit.cards.contains_key(node.id()) {
        Msg::Source("Edit", "Sửa")
    } else {
        READ_ONLY
    }
}

pub(super) enum Field<'a> {
    Message(&'a str),
    Json(&'a str),
}

pub(super) fn field<'a>(child: &Draft, node: &'a Node) -> Option<Field<'a>> {
    if let Node::Action {
        action: Action::Log { message },
        ..
    } = node
    {
        return Some(Field::Message(message));
    }
    portable_json_draft::editable_text(node, child.document().variables())
        .map(|(text, _)| Field::Json(text))
}

pub(super) struct Edit {
    step: Id,
    input: Entity<TextInput>,
    cancel: FocusHandle,
    apply: FocusHandle,
    error: Option<String>,
}

impl Edit {
    fn commit(
        &self,
        parent: &mut Draft,
        child: &Id,
        locale: Locale,
        c: &App,
    ) -> Result<bool, String> {
        let stale = || locale.label(Msg::FormStale).to_owned();
        let mut draft = Draft::new(
            parent
                .workflow_draft()
                .open_subflow(child)
                .ok_or_else(stale)?,
        );
        draft.selected = Some(self.step.clone());
        let target = draft.binding_target().ok_or_else(stale)?;
        let value = self.input.read(c).value();
        let changed = match field(&draft, draft.selected_node().ok_or_else(stale)?) {
            Some(Field::Message(_)) => draft.set_message(&target, value)?,
            Some(Field::Json(_)) => draft.set_saved_parse_json_literal(&target, value, locale)?,
            None => return Err(stale()),
        };
        if !changed {
            return Ok(false);
        }
        let doc = parent.document();
        let mut subflows = doc.subflows().to_vec();
        let slot = subflows
            .iter_mut()
            .find(|s| s.document.id() == child)
            .ok_or_else(stale)?;
        *slot = draft.workflow_draft().as_subflow();
        parent
            .edit_steps(lensweft_editor::Command::SetSubflows {
                workflow: doc.id().clone(),
                revision: doc.revision(),
                subflows,
            })
            .map_err(|e| parent.step_edit_message(e, locale))?;
        Ok(true)
    }
}

impl Studio {
    pub(super) fn child_card(
        &self,
        visit: &Visit,
        node: &Node,
        name: &str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let step = node.id().clone();
        let label = self.locale.label(card_label(visit, node));
        let selector = format!("child-{}", step.as_str());
        let theme = self.theme();
        let card = flowchart_card::base(div().id(SharedString::from(selector.clone())), 1., theme)
            .debug_selector(move || selector.clone().into())
            .aria_label(format!("{name} · {} · {label}", step.as_str()));
        let Some(focus) = visit.cards.get(&step).cloned() else {
            return card.role(Role::Label);
        };
        let card = card
            .role(Role::Button)
            .track_focus(&focus)
            .cursor_pointer()
            .focus_visible(move |style| theme.focus_ring(style))
            .hover(move |style| style.border_color(rgb(theme.accent)))
            .child(
                div()
                    .absolute()
                    .right_2()
                    .top_2()
                    .child(Icon::Edit.glyph(theme.accent)),
            );
        in_memory_run::pressed(card, cx, move |s, w, c| {
            let Some(visit) = s.subflow_canvas.as_mut() else {
                return;
            };
            if visit.editing()
                || visit.cards.get(&step) != Some(&focus)
                || !w.is_window_active()
                || !focus.is_rendered(w)
            {
                return;
            }
            visit.child.selected = Some(step.clone());
            let visit = s.subflow_canvas.as_ref().expect("same visit");
            if !visit.current(s) || s.file_busy {
                return;
            }
            let child = &visit.child;
            let Some(node) = child.selected_node() else {
                return;
            };
            let (value, json) = match field(child, node) {
                Some(Field::Message(text)) => (text, false),
                Some(Field::Json(text)) => (text, true),
                None => return,
            };
            let input = s.step_text_input(child, value, json, c);
            w.focus(&input.focus_handle(c), c);
            s.subflow_canvas.as_mut().unwrap().edit = Some(Edit {
                step: step.clone(),
                input,
                cancel: c.focus_handle().tab_stop(true),
                apply: c.focus_handle().tab_stop(true),
                error: None,
            });
            c.notify();
        })
    }

    fn finish_child(
        &mut self,
        token: &FocusHandle,
        apply: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(visit) = self.subflow_canvas.as_ref() else {
            return;
        };
        let Some(edit) = &visit.edit else { return };
        if &edit.cancel != token
            || self.file_busy
            || !w.is_window_active()
            || !token.is_rendered(w)
            || edit.input.read(c).is_composing()
        {
            return;
        }
        // Recheck even for a click queued before the parent changed.
        if !visit.current(self) {
            if !apply {
                self.subflow_canvas = None;
                self.focus_selection(w, c);
            }
            c.notify();
            return;
        }
        if apply {
            let Some(parent) = self.document.editable_mut() else {
                return;
            };
            match edit.commit(parent, visit.child.document().id(), self.locale, c) {
                Ok(true) => {
                    self.subflow_canvas = None;
                    self.set_notice(Msg::ActionUpdated, false);
                    w.focus(&self.open_subflow_focus, c);
                    c.notify();
                    return;
                }
                Ok(false) => {}
                Err(message) => {
                    w.focus(&edit.input.focus_handle(c), c);
                    self.subflow_canvas
                        .as_mut()
                        .unwrap()
                        .edit
                        .as_mut()
                        .unwrap()
                        .error = Some(message);
                    c.notify();
                    return;
                }
            }
        }
        w.focus(&visit.cards[&edit.step], c);
        self.subflow_canvas.as_mut().unwrap().edit = None;
        c.notify();
    }

    pub(super) fn child_editor(
        &self,
        visit: &Visit,
        edit: &Edit,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = self.theme();
        let node = visit.child.selected_node().expect("selected child");
        let title = format!(
            "{}  ›  {} · {}",
            visit.child.authored_name(),
            visit.child.localized_title(node, self.locale),
            edit.step.as_str()
        );
        let label = self
            .locale
            .label(if visit.child.message_target().is_some() {
                Msg::EditMessage
            } else {
                Msg::FieldSource
            });
        let stale = !visit.current(self);
        let warning = self.locale.label(Msg::Source(
            "The parent workflow changed. Copy any text you want to keep, then choose Cancel to return. This edit can no longer be applied.",
            "Quy trình cha đã thay đổi. Hãy sao chép nội dung cần giữ, rồi chọn Hủy để quay lại. Không thể áp dụng thay đổi này nữa.",
        ));
        let button = |id: &'static str, kind, msg, focus, apply| {
            let text = self.locale.label(msg);
            let token = edit.cancel.clone();
            let button = Parts::new(theme, Density::Compact)
                .action(id, kind, text)
                .debug_selector(move || id.into())
                .track_focus(focus)
                .child(text);
            in_memory_run::pressed(button, cx, move |s, w, c| {
                s.finish_child(&token, apply, w, c)
            })
        };
        let token = edit.cancel.clone();
        div()
            .id("child-editor")
            .role(Role::Dialog)
            .aria_label(title.clone())
            .key_context("Studio")
            .size_full()
            .overflow_y_scroll()
            .font_family(adaptive::FAMILY)
            .text_size(px(metrics::BODY))
            .text_color(rgb(theme.ink))
            .bg(rgb(theme.workspace))
            .on_action(|_: &Tab, w, c| {
                w.focus_next(c);
                c.stop_propagation();
            })
            .on_action(|_: &BackTab, w, c| {
                w.focus_prev(c);
                c.stop_propagation();
            })
            .on_action(cx.listener(move |s, _: &Dismiss, w, c| {
                if s.subflow_canvas
                    .as_ref()
                    .is_some_and(|visit| visit.current(s))
                {
                    s.finish_child(&token, false, w, c);
                }
                c.stop_propagation();
            }))
            .child(
                div()
                    .w_full()
                    .max_w(px(660.))
                    .mx_auto()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(metrics::TITLE))
                            .child(title),
                    )
                    .when(stale, |d| {
                        d.child(
                            div()
                                .id("child-stale")
                                .debug_selector(|| "child-stale".into())
                                .role(Role::Alert)
                                .aria_label(warning)
                                .text_color(rgb(theme.danger))
                                .child(warning),
                        )
                    })
                    .child(label)
                    .child(edit.input.clone())
                    .when_some(edit.error.clone().filter(|_| !stale), |d, e| {
                        d.child(
                            div()
                                .id("child-error")
                                .debug_selector(|| "child-error".into())
                                .role(Role::Alert)
                                .text_color(rgb(theme.danger))
                                .child(e),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(button(
                                "cancel-child",
                                Button::Secondary,
                                Msg::Cancel,
                                &edit.cancel,
                                false,
                            ))
                            .when(!stale, |d| {
                                d.child(button(
                                    "apply-child",
                                    Button::Primary,
                                    Msg::Apply,
                                    &edit.apply,
                                    true,
                                ))
                            }),
                    ),
            )
            .into_any_element()
    }
}
