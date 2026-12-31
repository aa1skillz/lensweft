//! Native saved typed If V2 authoring. Only the Editor's exact directed,
//! definitely-assigned Boolean candidates can be staged or applied.
use super::file_form::destination_picker::matching_indices;
use super::*;
use lensweft_editor::{Binding, IfV2Condition, IfV2Target, Scope};

type MeasuredBounds = Rc<Cell<Option<Bounds<Pixels>>>>;

pub(super) struct TypedConditionEditor {
    pin: DraftPin,
    target: BindingTarget,
    visit: Rc<()>,
    choices: Vec<ConditionChoice>,
    choice_bounds: Vec<MeasuredBounds>,
    filter: Option<ConditionFilter>,
    apply_bounds: MeasuredBounds,
    cancel_bounds: MeasuredBounds,
    staged: IfV2Condition,
    apply: FocusHandle,
    cancel: FocusHandle,
}

struct ConditionFilter {
    input: Entity<TextInput>,
    focus: FocusHandle,
    bounds: MeasuredBounds,
    _watch: gpui::Subscription,
}

impl ConditionFilter {
    fn new(theme: Theme, locale: Locale, cx: &mut Context<Studio>) -> Self {
        let title = locale.label(Msg::Source(
            "Find Boolean data item",
            "Tìm mục dữ liệu Boolean",
        ));
        let input =
            cx.new(|cx| TextInput::single_line(theme, "", title, cx).with_diagnostic_caret());
        let focus = input.focus_handle(cx);
        let watch = cx.observe(&input, |studio, observed, cx| {
            if studio
                .typed_condition_editor
                .as_ref()
                .and_then(|editor| editor.filter.as_ref())
                .is_some_and(|filter| filter.input == observed)
            {
                cx.notify();
            }
        });
        Self {
            input,
            focus,
            bounds: Rc::new(Cell::new(None)),
            _watch: watch,
        }
    }
}

struct ConditionChoice {
    value: IfV2Condition,
    focus: FocusHandle,
}

fn available(draft: &Draft) -> Option<Vec<&Id>> {
    let Node::IfV2 { id, .. } = draft.selected_node()? else {
        return None;
    };
    draft
        .editor()
        .if_v2_sources(IfV2Target::Saved {
            workflow: draft.document().id(),
            revision: draft.document().revision(),
            node: id,
        })
        .ok()
}

pub(super) fn caption(draft: &Draft, condition: &IfV2Condition, locale: Locale) -> String {
    match condition {
        IfV2Condition::Rules(rules) => {
            tabular_authoring::if_rules_lines(rules, draft.document().variables(), locale)
                .join("\n")
        }
        IfV2Condition::Literal(value) => format!(
            "{} · {}",
            locale.label(Msg::Source("Boolean value", "Giá trị Boolean")),
            locale.label(if *value { Msg::True } else { Msg::False }),
        ),
        IfV2Condition::Variable(id) => {
            let Some(variable) = draft.document().variables().iter().find(|v| &v.id == id) else {
                return locale.label(Msg::BindingUnavailable).into();
            };
            let scope = match variable.scope {
                Scope::Input => Msg::Source("Workflow Input", "Đầu vào quy trình"),
                Scope::Local => Msg::Source("Local", "Cục bộ"),
                Scope::Output => Msg::Source("Workflow Output", "Đầu ra quy trình"),
            };
            format!(
                "{} · {} · {}",
                variable.name,
                locale.label(scope),
                variable.id.as_str()
            )
        }
    }
}

impl TypedConditionEditor {
    fn matched_variables(&self, draft: &Draft, locale: Locale, cx: &App) -> Option<Vec<usize>> {
        let Some(filter) = &self.filter else {
            return Some((2..self.choices.len()).collect());
        };
        let eligible: Vec<_> = self
            .choices
            .iter()
            .filter_map(|choice| {
                let IfV2Condition::Variable(id) = &choice.value else {
                    return None;
                };
                Some((id.clone(), caption(draft, &choice.value, locale)))
            })
            .collect();
        matching_indices(filter.input.read(cx).value(), &eligible, Id::as_str)
            .map(|indices| indices.into_iter().map(|index| index + 2).collect())
    }

    fn query_epoch(&self, cx: &App) -> Option<Rc<()>> {
        self.filter
            .as_ref()
            .and_then(|filter| filter.input.read(cx).caret_epoch())
    }

    fn composing(&self, cx: &App) -> bool {
        self.filter
            .as_ref()
            .is_some_and(|filter| filter.input.read(cx).is_composing())
    }

    fn current(&self, studio: &Studio, draft: &Draft) -> bool {
        self.pin.matches_draft(&studio.document_session, draft)
            && draft.binding_target().as_ref() == Some(&self.target)
            && matches!(draft.selected_node(), Some(Node::IfV2 { .. }))
    }

    fn valid(&self, studio: &Studio, window: &Window, cx: &App, visit: &Rc<()>) -> bool {
        !studio.blocked(cx)
            && studio.show_panel(Panel::Properties, window)
            && Rc::ptr_eq(&self.visit, visit)
            && studio
                .document
                .editable()
                .is_some_and(|draft| self.current(studio, draft))
    }
}

// Measure the real row inside the incumbent Properties scroll viewport.
// Like the existing Edit All reveal, scroll only the minimum needed.
fn measured(bounds: MeasuredBounds) -> impl IntoElement {
    canvas(
        move |current, _, _| bounds.set(Some(current.dilate(px(1.)))),
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

impl Studio {
    pub(super) fn reveal_typed_condition_focus(&self, window: &mut Window, cx: &App) {
        if !window.is_window_active()
            || self.blocked(cx)
            || !self.show_panel(Panel::Properties, window)
        {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        if !matches!(draft.selected_node(), Some(Node::IfV2 { .. })) {
            return;
        }
        let target = if let Some(editor) = &self.typed_condition_editor {
            if !editor.current(self, draft) {
                return;
            }
            if let Some(filter) = &editor.filter
                && filter.focus.is_focused(window)
                && filter.focus.is_rendered(window)
            {
                filter.bounds.get()
            } else {
                editor
                    .choices
                    .iter()
                    .zip(&editor.choice_bounds)
                    .map(|(choice, bounds)| (&choice.focus, bounds))
                    .chain([
                        (&editor.apply, &editor.apply_bounds),
                        (&editor.cancel, &editor.cancel_bounds),
                    ])
                    .find(|(focus, _)| focus.is_focused(window) && focus.is_rendered(window))
                    .and_then(|(_, bounds)| bounds.get())
            }
        } else if self.condition_focus.is_focused(window)
            && self.condition_focus.is_rendered(window)
        {
            self.typed_condition_opener_bounds.get()
        } else {
            None
        };
        let Some(target) = target else { return };
        let scroll = &self.binding_scroll.scroll;
        let viewport = scroll.bounds();
        let offset = scroll.offset();
        let dy = if target.top() < viewport.top() {
            viewport.top() - target.top()
        } else {
            (viewport.bottom() - target.bottom()).min(px(0.))
        };
        if dy != px(0.) {
            scroll.set_offset(point(
                offset.x,
                (offset.y + dy).clamp(-scroll.max_offset().y, px(0.)),
            ));
            window.refresh();
        }
    }

    fn reveal_typed_condition_when_mounted(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pin) = DraftPin::current(self) else {
            return;
        };
        let target = self.document.editable().and_then(Draft::binding_target);
        let visit = self
            .typed_condition_editor
            .as_ref()
            .map(|editor| editor.visit.clone());
        let focused = window.focused(cx);
        cx.on_next_frame(window, move |_, w, c| {
            c.on_next_frame(w, move |s, w, c| {
                if pin.matches(s)
                    && s.document.editable().and_then(Draft::binding_target) == target
                    && w.focused(c) == focused
                    && match (&visit, &s.typed_condition_editor) {
                        (Some(expected), Some(current)) => Rc::ptr_eq(expected, &current.visit),
                        (None, None) => true,
                        _ => false,
                    }
                {
                    s.reveal_typed_condition_focus(w, c);
                }
            });
        });
    }

    fn open_typed_condition(
        &mut self,
        pin: &DraftPin,
        target: &BindingTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) || !self.show_panel(Panel::Properties, window) {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        if !pin.matches_draft(&self.document_session, draft)
            || draft.binding_target().as_ref() != Some(target)
        {
            return;
        }
        let Some(Node::IfV2 { condition, .. }) = draft.selected_node() else {
            return;
        };
        let Some(ids) = available(draft) else { return };
        let choices: Vec<_> = [IfV2Condition::Literal(false), IfV2Condition::Literal(true)]
            .into_iter()
            .chain(ids.into_iter().cloned().map(IfV2Condition::Variable))
            .map(|value| ConditionChoice {
                value,
                focus: cx.focus_handle().tab_stop(true),
            })
            .collect();
        let Some(first) = choices.iter().find(|item| item.value == *condition) else {
            return;
        };
        let focus = first.focus.clone();
        let choice_bounds = choices.iter().map(|_| Rc::new(Cell::new(None))).collect();
        let filter =
            (choices.len() > 10).then(|| ConditionFilter::new(self.theme(), self.locale, cx));
        self.typed_condition_opener_bounds.set(None);
        self.typed_condition_editor = Some(TypedConditionEditor {
            choice_bounds,
            filter,
            apply_bounds: Rc::new(Cell::new(None)),
            cancel_bounds: Rc::new(Cell::new(None)),
            pin: DraftPin::for_draft(&self.document_session, draft),
            target: target.clone(),
            visit: Rc::new(()),
            choices,
            staged: condition.clone(),
            apply: cx.focus_handle().tab_stop(true),
            cancel: cx.focus_handle().tab_stop(true),
        });
        window.focus(&focus, cx);
        self.reveal_typed_condition_when_mounted(window, cx);
        cx.notify();
    }

    fn stage_typed_condition_painted(
        &mut self,
        visit: &Rc<()>,
        choice: &IfV2Condition,
        epoch: Option<&Rc<()>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &self.typed_condition_editor else {
            return;
        };
        if match (epoch, editor.query_epoch(cx).as_ref()) {
            (Some(painted), Some(current)) => Rc::ptr_eq(painted, current),
            (None, None) => true,
            _ => false,
        } {
            self.stage_typed_condition(visit, choice, window, cx);
        }
    }

    fn stage_typed_condition(
        &mut self,
        visit: &Rc<()>,
        choice: &IfV2Condition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &self.typed_condition_editor else {
            return;
        };
        if !editor.valid(self, window, cx, visit) || editor.composing(cx) {
            return;
        }
        let Some((index, item)) = editor
            .choices
            .iter()
            .enumerate()
            .find(|(_, item)| &item.value == choice)
        else {
            return;
        };
        if index >= 2
            && self
                .document
                .editable()
                .and_then(|draft| editor.matched_variables(draft, self.locale, cx))
                .is_none_or(|indices| !indices.contains(&index))
        {
            return;
        }
        if let IfV2Condition::Variable(id) = choice
            && self
                .document
                .editable()
                .and_then(available)
                .is_none_or(|ids| !ids.contains(&id))
        {
            return;
        }
        let focus = item.focus.clone();
        if let Some(editor) = &mut self.typed_condition_editor {
            editor.staged = choice.clone();
        }
        window.focus(&focus, cx);
        self.reveal_typed_condition_focus(window, cx);
        cx.notify();
    }

    fn apply_typed_condition(
        &mut self,
        visit: &Rc<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &self.typed_condition_editor else {
            return;
        };
        if !editor.valid(self, window, cx, visit) || editor.composing(cx) {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        if let IfV2Condition::Variable(id) = &editor.staged
            && available(draft).is_none_or(|ids| !ids.contains(&id))
        {
            self.set_notice(Msg::ConditionReselect, true);
            cx.notify();
            return;
        }
        let target = editor.target.clone();
        let condition = editor.staged.clone();
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        match draft.set_binding(&target, Binding::ConditionV2(condition)) {
            Ok(changed) => {
                self.typed_condition_editor = None;
                if changed {
                    self.set_notice(Msg::ConditionChanged, false);
                }
                window.focus(&self.condition_focus, cx);
                self.reveal_typed_condition_when_mounted(window, cx);
            }
            Err(_) => self.set_notice(Msg::ConditionReselect, true),
        }
        cx.notify();
    }

    fn cancel_typed_condition_visit(
        &mut self,
        visit: &Rc<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .typed_condition_editor
            .as_ref()
            .is_some_and(|editor| editor.valid(self, window, cx, visit))
        {
            self.cancel_typed_condition(window, cx);
        }
    }

    pub(super) fn cancel_typed_condition(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editor) = &self.typed_condition_editor else {
            return false;
        };
        if !editor.valid(self, window, cx, &editor.visit) {
            return false;
        }
        self.typed_condition_editor = None;
        window.focus(&self.condition_focus, cx);
        self.reveal_typed_condition_when_mounted(window, cx);
        cx.notify();
        true
    }

    pub(super) fn reconcile_typed_condition(&mut self, window: &Window, cx: &App) {
        if self
            .typed_condition_editor
            .as_ref()
            .is_some_and(|editor| !editor.valid(self, window, cx, &editor.visit))
        {
            self.typed_condition_editor = None;
        }
    }

    pub(super) fn typed_condition_properties(
        &self,
        draft: &Draft,
        condition: &IfV2Condition,
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let summary = caption(draft, condition, self.locale);
        // The editor below knows Boolean conditions only.
        if matches!(condition, IfV2Condition::Rules(_)) {
            let words = div()
                .id("if-rules-summary")
                .debug_selector(|| "if-rules-summary".into())
                .role(Role::Note)
                .aria_label(summary.clone())
                .min_w_0()
                .whitespace_normal()
                .child(summary);
            let open = Rc::new(|studio: &mut Self, w: &mut Window, c: &mut Context<Self>| {
                studio.edit_step(w, c);
            });
            return div()
                .flex()
                .flex_col()
                .gap_2()
                .min_w_0()
                .child(words)
                .child(self.edit_step_button("if-rules-edit", open, theme, cx))
                .into_any_element();
        }
        let Some(target) = draft.binding_target() else {
            return Self::property_value(&summary, theme).into_any_element();
        };
        if let Some(editor) = &self.typed_condition_editor
            && editor.current(self, draft)
        {
            let matches = editor.matched_variables(draft, self.locale, cx);
            let controls = editor
                .choices
                .iter()
                .enumerate()
                .filter(|(index, _)| {
                    *index < 2
                        || matches
                            .as_ref()
                            .is_some_and(|indices| indices.contains(index))
                })
                .map(|(index, item)| {
                    let text = caption(draft, &item.value, self.locale);
                    let visit = editor.visit.clone();
                    let choice = item.value.clone();
                    let clicked = visit.clone();
                    let click_choice = choice.clone();
                    let epoch = editor.query_epoch(cx);
                    let identity = format!(
                        "typed-if-choice-{:p}-{:p}-{index}",
                        Rc::as_ptr(&visit),
                        epoch.as_ref().map_or(std::ptr::null(), Rc::as_ptr)
                    );
                    let click_epoch = epoch.clone();
                    let selected = editor.staged == item.value;
                    button(theme, identity)
                        .relative()
                        .child(measured(editor.choice_bounds[index].clone()))
                        .track_focus(&item.focus)
                        .key_context("ActivateChoice")
                        .debug_selector(move || format!("typed-if-choice-{index}"))
                        .w_full()
                        .min_w_0()
                        .aria_label(text.clone())
                        .aria_toggled(toggled(selected))
                        .px_2()
                        .when(selected, |button| button.border_color(rgb(theme.accent)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis_start()
                                .whitespace_nowrap()
                                .child(text),
                        )
                        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                            s.stage_typed_condition_painted(&visit, &choice, epoch.as_ref(), w, c)
                        }))
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.stage_typed_condition_painted(
                                &clicked,
                                &click_choice,
                                click_epoch.as_ref(),
                                w,
                                c,
                            )
                        }))
                });
            let apply = editor.visit.clone();
            let apply_click = apply.clone();
            let cancel = editor.visit.clone();
            let cancel_click = cancel.clone();
            return div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap_1()
                .child(Self::property_value(&summary, theme))
                .child(
                    div()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(self.locale.label(Msg::Source(
                            "Choose a Boolean value or an available data item. Apply to commit.",
                            "Chọn giá trị Boolean hoặc mục dữ liệu khả dụng. Áp dụng để lưu thay đổi.",
                        ))),
                )
                .when_some(editor.filter.as_ref(), |body, filter| {
                    let status = match (&matches, self.locale) {
                        (None, Locale::En) => "Search must be at most 256 UTF-8 bytes.".to_owned(),
                        (None, Locale::Vi) => "Bộ lọc tối đa 256 byte UTF-8.".to_owned(),
                        (Some(indices), Locale::En) if indices.is_empty() => {
                            "No matching Boolean data items.".to_owned()
                        }
                        (Some(indices), Locale::Vi) if indices.is_empty() => {
                            "Không có mục dữ liệu Boolean phù hợp.".to_owned()
                        }
                        (Some(indices), Locale::En) => {
                            format!("{} Boolean data items. Select to stage.", indices.len())
                        }
                        (Some(indices), Locale::Vi) => {
                            format!("{} mục dữ liệu Boolean. Chọn để chuẩn bị.", indices.len())
                        }
                    };
                    body.child(
                        div()
                            .relative()
                            .debug_selector(|| "typed-if-saved-filter".into())
                            .key_context("TypedConditionSearch")
                            .child(measured(filter.bounds.clone()))
                            .child(filter.input.clone()),
                    )
                    .child(
                        div()
                            .debug_selector(|| "typed-if-filter-status".into())
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(status),
                    )
                    .child(
                        div()
                            .debug_selector(|| "typed-if-staged-caption".into())
                            .text_size(px(metrics::CAPTION))
                            .child(format!(
                                "{}: {}",
                                self.locale.label(Msg::Source("Staged", "Đã chọn")),
                                caption(draft, &editor.staged, self.locale)
                            )),
                    )
                })
                .children(controls)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .child(
                            button(theme, "typed-if-apply")
                                .relative()
                                .child(measured(editor.apply_bounds.clone()))
                                .track_focus(&editor.apply)
                                .key_context("ActivateChoice")
                                .debug_selector(|| "typed-if-apply".into())
                                .px_2()
                                .child(self.locale.label(Msg::Apply))
                                .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                                    s.apply_typed_condition(&apply, w, c)
                                }))
                                .on_click(cx.listener(move |s, _, w, c| {
                                    s.apply_typed_condition(&apply_click, w, c)
                                })),
                        )
                        .child(
                            button(theme, "typed-if-cancel")
                                .relative()
                                .child(measured(editor.cancel_bounds.clone()))
                                .track_focus(&editor.cancel)
                                .key_context("ActivateChoice")
                                .debug_selector(|| "typed-if-cancel".into())
                                .px_2()
                                .child(self.locale.label(Msg::Cancel))
                                .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                                    s.cancel_typed_condition_visit(&cancel, w, c)
                                }))
                                .on_click(cx.listener(move |s, _, w, c| {
                                    s.cancel_typed_condition_visit(&cancel_click, w, c)
                                })),
                        ),
                )
                .into_any_element();
        }
        if available(draft).is_none() {
            return Self::property_value(&summary, theme).into_any_element();
        }
        let pin = Rc::new(DraftPin::for_draft(&self.document_session, draft));
        let click_pin = pin.clone();
        let click_target = target.clone();
        button(theme, "typed-if-edit")
            .relative()
            .child(measured(self.typed_condition_opener_bounds.clone()))
            .track_focus(&self.condition_focus)
            .key_context("ActivateChoice")
            .debug_selector(|| "typed-if-edit".into())
            .aria_label(format!("{} · {summary}", self.locale.label(Msg::EditField)))
            .w_full()
            .min_w_0()
            .px_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis_start()
                    .whitespace_nowrap()
                    .child(summary),
            )
            .child(file_form::field_anatomy::value_mark(false, theme))
            .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                s.open_typed_condition(&pin, &target, w, c)
            }))
            .on_click(cx.listener(move |s, _, w, c| {
                s.open_typed_condition(&click_pin, &click_target, w, c)
            }))
            .into_any_element()
    }
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use gpui::{Modifiers, TestAppContext};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use serde_json::{Value, json};

    #[gpui::test]
    fn typed_if_saved_boolean_options_stage_cancel_apply_roundtrip_and_undo(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, test) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        test.simulate_accessibility_activation();
        let wire = json!({
            "schema_version":1,"workflow_id":"typed_if","name":"Synthetic typed If","revision":3,
            "layout":{"positions":{}},"resources":[],"subflows":[],
            "variables":[
                {"id":"flag_a","name":"Same flag","type":"Boolean","scope":"input"},
                {"id":"flag_b","name":"Same flag","type":"Boolean","scope":"input"},
                {"id":"local","name":"Same flag","type":"Boolean","scope":"local"},
                {"id":"wrong","name":"Same flag","type":"Text","scope":"input"}
            ],
            "body":[{"kind":"if","version":2,"id":"typed","condition":{"kind":"literal","value":{"type":"Boolean","value":false}},"then":[],"else":[]}]
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            test.run_until_parked();
            test.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
        };
        let snap = |s: &Studio, _: &App| {
            let draft = s.document.editable().unwrap();
            (draft.workflow_bytes(), draft.editor().undo_depth())
        };
        for (locale, width, height) in [
            (Locale::En, 1440., 900.),
            (Locale::Vi, 1024., 768.),
            (Locale::Vi, 352., 490.),
        ] {
            test.simulate_resize(size(px(width), px(height)));
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("exact V2 fixture")
            };
            studio.update_in(test, |s, w, c| {
                s.locale = locale;
                let mut draft = Draft::new(workflow);
                draft.selected = Some(Id::new("typed").unwrap());
                s.replace_document(
                    Document::Editable(Box::new(draft)),
                    "Synthetic typed If",
                    w,
                    c,
                );
                w.activate_window();
                if !s.show_panel(Panel::Properties, w) {
                    s.toggle_panel(Panel::Properties, w, c);
                }
                c.notify();
            });
            settle(test);
            let original = studio.read_with(test, snap);
            let before = test
                .debug_bounds("typed-if-edit")
                .expect("native typed Properties entry");
            test.simulate_click(before.center(), Modifiers::default());
            settle(test);
            let old_visit = studio.read_with(test, |s, _| {
                let editor = s.typed_condition_editor.as_ref().unwrap();
                assert_eq!(
                    editor
                        .choices
                        .iter()
                        .map(|item| item.value.clone())
                        .collect::<Vec<_>>(),
                    [
                        IfV2Condition::Literal(false),
                        IfV2Condition::Literal(true),
                        IfV2Condition::Variable(Id::new("flag_a").unwrap()),
                        IfV2Condition::Variable(Id::new("flag_b").unwrap())
                    ]
                );
                editor.visit.clone()
            });
            test.simulate_keystrokes("tab tab tab enter");
            settle(test);
            studio.read_with(test, |s, _| {
                assert_eq!(
                    s.typed_condition_editor.as_ref().unwrap().staged,
                    IfV2Condition::Variable(Id::new("flag_b").unwrap())
                )
            });
            assert_eq!(studio.read_with(test, snap), original);
            test.simulate_keystrokes("escape");
            settle(test);
            assert!(test.debug_bounds("typed-if-edit").is_some());
            assert_eq!(studio.read_with(test, snap), original);
            test.simulate_keystrokes("enter");
            settle(test);
            studio.update_in(test, |s, w, c| {
                s.stage_typed_condition(
                    &old_visit,
                    &IfV2Condition::Variable(Id::new("flag_b").unwrap()),
                    w,
                    c,
                );
                s.apply_typed_condition(&old_visit, w, c);
            });
            assert_eq!(studio.read_with(test, snap), original);
            test.simulate_keystrokes("tab tab tab enter");
            settle(test);
            test.simulate_keystrokes("tab enter");
            settle(test);
            let (saved, depth) = studio.read_with(test, snap);
            assert_eq!(depth, original.1 + 1);
            let saved_wire: Value = serde_json::from_slice(&saved).unwrap();
            assert_eq!(
                saved_wire["body"][0]["condition"],
                json!({"kind":"variable","id":"flag_b"})
            );
            assert_eq!(saved_wire["body"][0]["version"], 2);
            let OpenedWorkflow::Editable(reopened) = decode(&saved).unwrap() else {
                panic!("V2 authoring must roundtrip")
            };
            assert_eq!(reopened.to_bytes().unwrap(), saved);
            test.simulate_keystrokes("ctrl-z");
            settle(test);
            let (undone, depth) = studio.read_with(test, snap);
            let undone: Value = serde_json::from_slice(&undone).unwrap();
            let mut expected: Value = serde_json::from_slice(&original.0).unwrap();
            expected["revision"] = undone["revision"].clone();
            assert_eq!((undone, depth), (expected, original.1));
        }
    }

    #[gpui::test]
    fn saved_typed_if_late_reference_and_footer_focus_are_visible_in_compact_properties(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, test) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        let variables: Vec<_> = (0..24).map(|i| json!({
            "id":format!("flag_{i:02}"),"name":"Same Boolean","type":"Boolean","scope":"input"
        })).collect();
        let wire = json!({
            "schema_version":1,"workflow_id":"typed_if_compact","name":"Synthetic condition",
            "revision":3,"layout":{"positions":{}},"resources":[],"subflows":[],
            "variables":variables,
            "body":[{"kind":"if","version":2,"id":"typed",
                "condition":{"kind":"variable","id":"flag_23"},"then":[],"else":[]}]
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            for _ in 0..4 {
                test.run_until_parked();
                test.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                    w.simulate_next_frame(c);
                });
            }
        };
        let visible = |test: &mut gpui::VisualTestContext, selector: &'static str| {
            let row = test
                .debug_bounds(selector)
                .expect("mounted typed condition row");
            let aperture = test
                .debug_bounds("properties-scroll")
                .expect("canonical scroll aperture");
            assert!(
                aperture.contains(&row.center()),
                "focused {selector} must be inside the actual Properties viewport"
            );
        };
        for (locale, width, height) in [(Locale::En, 640., 430.), (Locale::Vi, 352., 490.)] {
            test.simulate_resize(size(px(width), px(height)));
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("exact editable typed condition");
            };
            studio.update_in(test, |s, w, c| {
                s.locale = locale;
                let mut draft = Draft::new(workflow);
                draft.selected = Some(Id::new("typed").unwrap());
                s.replace_document(
                    Document::Editable(Box::new(draft)),
                    "Synthetic condition",
                    w,
                    c,
                );
                w.activate_window();
                if !s.show_panel(Panel::Properties, w) {
                    s.toggle_panel(Panel::Properties, w, c);
                }
                w.focus(&s.condition_focus, c);
                c.notify();
            });
            settle(test);
            let origin = studio.read_with(test, |s, _| {
                let d = s.document.editable().unwrap();
                (d.workflow_bytes(), d.editor().undo_depth())
            });
            test.simulate_keystrokes("enter");
            settle(test);
            studio.update_in(test, |s, w, _| {
                let editor = s.typed_condition_editor.as_ref().unwrap();
                assert_eq!(editor.choices.len(), 26);
                assert!(editor.choices[25].focus.is_focused(w));
                assert_eq!(
                    editor.staged,
                    IfV2Condition::Variable(Id::new("flag_23").unwrap())
                );
            });
            visible(test, "typed-if-choice-25");
            assert!(studio.read_with(test, |s, _| s.binding_scroll.scroll.offset().y < px(-50.)));
            test.simulate_keystrokes("tab");
            settle(test);
            visible(test, "typed-if-apply");
            test.simulate_keystrokes("tab");
            settle(test);
            visible(test, "typed-if-cancel");
            test.simulate_keystrokes("enter");
            settle(test);
            visible(test, "typed-if-edit");
            studio.update_in(test, |s, w, _| {
                assert!(s.condition_focus.is_focused(w));
                let d = s.document.editable().unwrap();
                assert_eq!((d.workflow_bytes(), d.editor().undo_depth()), origin);
            });

            test.simulate_keystrokes("enter");
            settle(test);
            test.simulate_keystrokes("shift-tab");
            settle(test);
            visible(test, "typed-if-choice-24");
            test.simulate_keystrokes("enter tab tab");
            settle(test);
            visible(test, "typed-if-apply");
            studio.update_in(test, |s, w, _| {
                assert!(
                    s.typed_condition_editor
                        .as_ref()
                        .unwrap()
                        .apply
                        .is_focused(w)
                )
            });
            test.simulate_keystrokes("enter");
            settle(test);
            visible(test, "typed-if-edit");
            studio.update_in(test, |s, w, _| {
                assert!(s.condition_focus.is_focused(w));
                let d = s.document.editable().unwrap();
                let saved: Value = serde_json::from_slice(&d.workflow_bytes()).unwrap();
                assert_eq!(
                    saved["body"][0]["condition"],
                    json!({"kind":"variable","id":"flag_22"})
                );
                assert_eq!(d.editor().undo_depth(), origin.1 + 1);
            });
        }
    }

    #[gpui::test]
    fn saved_typed_if_search_filters_exact_boolean_ids_without_implicit_stage_or_apply(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, test) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        let mut variables: Vec<_> = (0..16)
            .map(|i| {
                json!({
                    "id":format!("flag_{i:02}"),"name":"Dữ liệu","type":"Boolean","scope":"input"
                })
            })
            .collect();
        variables.extend([
            json!({"id":"flag_13_wrong_type","name":"Dữ liệu","type":"Text","scope":"input"}),
            json!({"id":"flag_13_wrong_scope","name":"Dữ liệu","type":"Boolean","scope":"local"}),
        ]);
        let wire = json!({"schema_version":1,"workflow_id":"typed_if_find","name":"Synthetic search",
            "revision":3,"resources":[],"subflows":[],"layout":{"positions":{}},"variables":variables,
            "body":[{"kind":"if","version":2,"id":"typed","condition":{"kind":"literal","value":{"type":"Boolean","value":false}},"then":[],"else":[]}]
        });
        let settle = |test: &mut gpui::VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                    w.simulate_next_frame(c);
                });
            }
        };
        // The short panel holds only part of the list, so scroll to a control
        // the way a person does before clicking it.
        let click = |test: &mut gpui::VisualTestContext, selector: &'static str| {
            for _ in 0..40 {
                let target = test.debug_bounds(selector).expect(selector).center();
                let view = studio.read_with(test, |s, _| s.binding_scroll.scroll.bounds());
                if view.contains(&target) {
                    test.simulate_click(target, Modifiers::default());
                    return;
                }
                let step = if target.y < view.top() { 24. } else { -24. };
                test.simulate_event(gpui::ScrollEvent {
                    position: view.center(),
                    delta: gpui::ScrollDelta::Pixels(point(px(0.), px(step))),
                    ..Default::default()
                });
                settle(test);
            }
            panic!("{selector} never scrolled into view");
        };
        for (locale, width, height) in [
            (Locale::En, 1440., 900.),
            (Locale::Vi, 1024., 768.),
            (Locale::Vi, 640., 430.),
        ] {
            test.simulate_resize(size(px(width), px(height)));
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("exact typed search fixture");
            };
            studio.update_in(test, |s, w, c| {
                s.locale = locale;
                let mut d = Draft::new(workflow);
                d.selected = Some(Id::new("typed").unwrap());
                s.replace_document(Document::Editable(Box::new(d)), "Synthetic search", w, c);
                w.activate_window();
                if !s.show_panel(Panel::Properties, w) {
                    s.toggle_panel(Panel::Properties, w, c);
                }
                w.focus(&s.condition_focus, c);
                c.notify();
            });
            settle(test);
            let origin =
                studio.read_with(test, |s, _| s.document.editable().unwrap().workflow_bytes());
            test.simulate_keystrokes("enter shift-tab");
            settle(test);
            studio.update_in(test, |s, w, _| {
                assert!(
                    s.typed_condition_editor
                        .as_ref()
                        .unwrap()
                        .filter
                        .as_ref()
                        .unwrap()
                        .focus
                        .is_focused(w)
                )
            });
            let camera = studio.read_with(test, |s, _| s.camera);
            // Both 'f' and 'a' are real unmodified Canvas commands. Search
            // text must never activate Fit or open the independent Picker.
            test.simulate_input("du lieu flag_13");
            settle(test);
            let old = studio.read_with(test, |s, c| {
                assert!(
                    s.picker.is_none() && s.camera == camera,
                    "typing authored declaration search must stay inside Properties"
                );
                let e = s.typed_condition_editor.as_ref().unwrap();
                let draft = s.document.editable().unwrap();
                assert_eq!(e.choices.len(), 18);
                assert_eq!(e.matched_variables(draft, s.locale, c), Some(vec![15]));
                assert_eq!(e.staged, IfV2Condition::Literal(false));
                (e.visit.clone(), e.query_epoch(c).unwrap())
            });
            assert!(test.debug_bounds("typed-if-choice-15").is_some());
            assert!(test.debug_bounds("typed-if-choice-14").is_none());
            test.simulate_keystrokes("enter ctrl-a");
            test.simulate_input("flag_04");
            settle(test);
            studio.update_in(test, |s, w, c| {
                s.stage_typed_condition_painted(
                    &old.0,
                    &IfV2Condition::Variable(Id::new("flag_13").unwrap()),
                    Some(&old.1),
                    w,
                    c,
                );
                assert_eq!(
                    s.typed_condition_editor.as_ref().unwrap().staged,
                    IfV2Condition::Literal(false)
                );
                assert_eq!(s.document.editable().unwrap().workflow_bytes(), origin);
            });
            click(test, "typed-if-choice-6");
            settle(test);
            studio.read_with(test, |s, _| {
                assert_eq!(
                    s.typed_condition_editor.as_ref().unwrap().staged,
                    IfV2Condition::Variable(Id::new("flag_04").unwrap())
                );
                assert_eq!(s.document.editable().unwrap().workflow_bytes(), origin);
            });
            // Filtering elsewhere does not silently choose, clear or apply the staged reference.
            click(test, "typed-if-saved-filter");
            test.simulate_keystrokes("ctrl-a");
            test.simulate_input("no such Boolean");
            settle(test);
            assert!(test.debug_bounds("typed-if-choice-6").is_none());
            assert!(test.debug_bounds("typed-if-staged-caption").is_some());
            studio.read_with(test, |s, c| {
                let e = s.typed_condition_editor.as_ref().unwrap();
                assert_eq!(
                    e.matched_variables(s.document.editable().unwrap(), s.locale, c),
                    Some(vec![])
                );
                assert_eq!(
                    e.staged,
                    IfV2Condition::Variable(Id::new("flag_04").unwrap())
                );
            });
            click(test, "typed-if-apply");
            settle(test);
            studio.read_with(test, |s, _| {
                let d = s.document.editable().unwrap();
                let saved: Value = serde_json::from_slice(&d.workflow_bytes()).unwrap();
                assert_eq!(
                    saved["body"][0]["condition"],
                    json!({"kind":"variable","id":"flag_04"})
                );
                assert_eq!(d.editor().undo_depth(), 1);
            });
        }
    }
}
