//! Keep a drag tied to the step and document it started from. Preview uses
//! the same editor command as drop, without touching the live undo history.
use super::*;
use lensweft_catalog::{Field, Role as FieldRole};
use lensweft_editor::{Binding, Change, Command, EditorSession};

#[derive(Clone)]
pub(super) struct ValueDrag {
    pin: DraftPin,
    target: BindingTarget,
    value: Id,
    kind: Scalar,
}

pub(super) struct Eligible {
    target: BindingTarget,
    value: Id,
    fields: Vec<(usize, &'static Field)>,
}

pub(super) struct Preview(ValueDrag, Theme, String, Pixels);

impl Render for Preview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (icon, family) = view::type_tile(self.0.kind);
        let tone = self.1.tone(family);
        div()
            .flex()
            .items_center()
            .gap_2()
            .ml(self.3)
            .mt(px(-22.))
            .px_2()
            .py_1()
            .rounded(px(metrics::CHIP_RADIUS))
            .bg(rgb(tone.fill))
            .text_color(rgb(tone.ink))
            .child(icon.glyph(tone.ink))
            .child(self.2.clone())
    }
}

impl ValueDrag {
    fn fields(&self, studio: &Studio, cx: &App) -> Option<Vec<(usize, &'static Field)>> {
        let draft = studio.document.editable()?;
        let page = studio.data.0.as_ref()?;
        if !self.pin.matches_draft(&studio.document_session, draft)
            || draft.binding_target().as_ref() != Some(&self.target)
            || !draft.additional_steps.is_empty()
            || studio.file_busy
            || studio.form_waits(cx)
            || studio.step_form_changed(cx)
            || page.saved.as_ref().is_some_and(|field| field.pending(cx))
            || page.naming.is_some()
            || page.port_form.is_some()
        {
            return None;
        }
        let Node::Action { action, .. } = draft.selected_node()? else {
            return None;
        };
        let entry = crate::catalog::binding_entry(action)?;
        Some(
            entry
                .fields()
                .enumerate()
                .filter(|(_, field)| field.role == FieldRole::Input)
                .collect(),
        )
    }

    fn binding(&self, studio: &Studio, field: &'static Field, cx: &App) -> Option<Binding> {
        if !self
            .fields(studio, cx)?
            .iter()
            .any(|(_, f)| std::ptr::eq(*f, field))
        {
            return None;
        }
        let draft = studio.document.editable()?;
        let Node::Action { id, action } = draft.selected_node()? else {
            return None;
        };
        let doc = draft.document();
        let binding = Binding::Field {
            action: action.id().into(),
            version: action.version(),
            change: Change::Input {
                key: field.key.into(),
                value: Some(Input::Variable(self.value.clone())),
            },
        };
        let mut preview = EditorSession::new(doc.clone());
        preview
            .dispatch(Command::SetBinding {
                workflow: doc.id().clone(),
                revision: doc.revision(),
                node_id: id.clone(),
                binding: binding.clone(),
            })
            .ok()?;
        (preview.document().revision() != doc.revision()).then_some(binding)
    }
}

impl Studio {
    pub(super) fn data_drag_source(
        &self,
        item: Stateful<Div>,
        variable: &Variable,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let Some(draft) = self.document.editable() else {
            return item;
        };
        let Some(target) = draft.binding_target() else {
            return item;
        };
        let drag = ValueDrag {
            pin: DraftPin::for_draft(&self.document_session, draft),
            target,
            value: variable.id.clone(),
            kind: self.data_kind(variable),
        };
        let name = variable.name.clone();
        let owner = cx.entity();
        let key = drag.clone();
        let double = drag.clone();
        item.cursor(gpui::CursorStyle::OpenHand)
            .relative()
            .group("drag-data")
            .child(
                div()
                    .absolute()
                    .left_0()
                    .opacity(0.)
                    .group_hover("drag-data", |s| s.opacity(1.))
                    .text_color(rgb(theme.muted))
                    .child("⠿"),
            )
            .on_drag(drag, move |drag, offset, _, c| {
                let preview =
                    c.new(|_| Preview(drag.clone(), theme, name.clone(), offset.x + px(10.)));
                owner.update(c, |s, c| {
                    if let Some(page) = &mut s.data.0 {
                        page.dragged = Some(preview.downgrade());
                        c.notify();
                    }
                });
                preview
            })
            .capture_key_down(cx.listener(move |s, e: &KeyDownEvent, w, c| {
                if !e.is_held
                    && e.keystroke.modifiers.control
                    && e.keystroke.key == "enter"
                    && key.fields(s, c).is_some_and(|fields| {
                        fields.iter().any(|(_, f)| key.binding(s, f, c).is_some())
                    })
                {
                    s.choose_data(&key.value, w, c);
                    s.show_detail(true, w, c);
                    if let Some(page) = &mut s.data.0 {
                        page.use_menu = true;
                    }
                    c.notify();
                    w.prevent_default();
                    c.stop_propagation();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &gpui::MouseDownEvent, w, c| {
                    if e.click_count == 2 && s.use_unique_data_field(&double, w, c) {
                        w.prevent_default();
                        c.stop_propagation();
                    }
                }),
            )
    }

    pub(super) fn use_data_menu(
        &self,
        page: &Page,
        variable: &Variable,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        use crate::ui::{
            menu,
            parts::{Button, Density, Parts},
        };
        let draft = self.document.editable()?;
        let node = draft.selected_node()?;
        let drag = ValueDrag {
            pin: DraftPin::for_draft(&self.document_session, draft),
            target: draft.binding_target()?,
            value: variable.id.clone(),
            kind: self.data_kind(variable),
        };
        let fields = drag.fields(self, cx)?;
        let mut eligible = page.eligible.borrow_mut();
        if eligible
            .as_ref()
            .is_none_or(|e| e.value != drag.value || e.target != drag.target)
        {
            *eligible = Some(Eligible {
                target: drag.target.clone(),
                value: drag.value.clone(),
                fields: fields
                    .into_iter()
                    .filter(|(_, f)| drag.binding(self, f, cx).is_some())
                    .collect(),
            });
        }
        let choices = eligible
            .as_ref()?
            .fields
            .iter()
            .copied()
            .filter_map(|(i, f)| {
                let label = file_form::step_field_name(draft, i, self.locale)?;
                Some(Some(menu::Choice {
                    key: f.key.into(),
                    label: label.into(),
                    checked: false,
                }))
            })
            .collect::<Vec<_>>();
        if choices.is_empty() {
            return None;
        }
        let label = format!(
            "{} {}",
            view::say(self.locale, "Use in", "Dùng trong"),
            draft.localized_title(node, self.locale)
        );
        let trigger = Parts::new(theme, Density::Compact)
            .button("data-use", Button::Quiet, label, None)
            .debug_selector(|| "data-use".into())
            .track_focus(&page.use_focus)
            .aria_expanded(page.use_menu)
            .capture_key_down(cx.listener(|s, e: &KeyDownEvent, w, c| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") && !e.is_held {
                    if let Some(p) = &mut s.data.0 {
                        p.use_menu = true;
                    }
                    w.prevent_default();
                    c.stop_propagation();
                    c.notify();
                }
            }));
        let owner = cx.entity().downgrade();
        let choose = owner.clone();
        Some(
            menu::choices(
                "data-use-menu",
                (trigger, &page.use_focus),
                gpui::Anchor::TopLeft,
                page.use_menu,
                choices,
                move |open, _, c| {
                    let _ = owner.update(c, |s, c| {
                        if let Some(p) = &mut s.data.0 {
                            p.use_menu = *open;
                        }
                        c.notify();
                    });
                },
                move |key, w, c| {
                    let _ = choose.update(c, |s, c| {
                        if let Some((_, field)) = drag
                            .fields(s, c)
                            .and_then(|fs| fs.into_iter().find(|(_, f)| f.key == key))
                        {
                            s.use_data_field(&drag, field, w, c);
                        }
                    });
                },
            )
            .into_any_element(),
        )
    }

    fn use_unique_data_field(
        &mut self,
        drag: &ValueDrag,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(fields) = drag.fields(self, cx) else {
            return false;
        };
        let mut eligible = fields
            .into_iter()
            .filter(|(_, f)| drag.binding(self, f, cx).is_some());
        let Some((_, field)) = eligible.next() else {
            return false;
        };
        if eligible.next().is_some() {
            return false;
        }
        self.use_data_field(drag, field, window, cx)
    }

    fn use_data_field(
        &mut self,
        drag: &ValueDrag,
        field: &'static Field,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !window.is_window_active() {
            return false;
        }
        let Some(binding) = drag.binding(self, field, cx) else {
            return false;
        };
        let Some(draft) = self.document.editable_mut() else {
            return false;
        };
        match draft.set_saved_step(&drag.target, binding) {
            Ok(true) => {
                self.refresh_data(window, cx);
                self.settle_step_form(window, cx);
                cx.notify();
                true
            }
            Err(msg) => {
                self.set_notice(msg, true);
                cx.notify();
                false
            }
            Ok(false) => false,
        }
    }

    fn active_data_drag(&self, cx: &App) -> Option<ValueDrag> {
        if !cx.has_active_drag() {
            return None;
        }
        Some(
            self.data
                .0
                .as_ref()?
                .dragged
                .as_ref()?
                .upgrade()?
                .read(cx)
                .0
                .clone(),
        )
    }

    pub(in crate::studio) fn data_field_drop(
        &self,
        control: Stateful<Div>,
        field: &'static Field,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let Some(drag) = self.active_data_drag(cx) else {
            return control;
        };
        if drag.binding(self, field, cx).is_none() {
            return control.opacity(0.55);
        }
        let tone = theme.tone(view::type_tile(drag.kind).1);
        control
            .bg(rgb(tone.fill))
            .text_color(rgb(tone.ink))
            .drag_over::<ValueDrag>(move |style, _, _, _| style.border_color(rgb(tone.ink)))
            .on_drop(cx.listener(move |s, drag: &ValueDrag, w, c| {
                s.use_data_field(drag, field, w, c);
            }))
    }

    pub(super) fn data_drop_fields(&self, theme: Theme, cx: &Context<Self>) -> Option<Div> {
        let drag = self.active_data_drag(cx)?;
        let draft = self.document.editable()?;
        let fields = drag.fields(self, cx)?;
        let variable = draft
            .document()
            .variables()
            .iter()
            .find(|v| v.id == drag.value)?;
        let (icon, family) = view::type_tile(drag.kind);
        let mut targets = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(icon.glyph(theme.tone(family).ink))
            .child(div().min_w_0().truncate().child(variable.name.clone()));
        for (i, field) in fields {
            let label = file_form::step_field_name(draft, i, self.locale)?;
            let control = div()
                .id(("data-drop", i))
                .debug_selector(move || format!("data-drop-{i}"))
                .role(Role::Group)
                .aria_label(label)
                .rounded(px(metrics::CONTROL_RADIUS))
                .border_1()
                .border_color(rgb(theme.border))
                .px_2()
                .py_1()
                .child(label);
            targets = targets.child(self.data_field_drop(control, field, theme, cx));
        }
        Some(targets)
    }
}
