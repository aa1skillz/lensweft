//! On-demand navigation only. The modal owns no mutable editor state, and
//! activation rechecks the current draft rather than trusting a rendered row.
use super::binding_lens_query::{Lens, Origin, inspect, inspect_declaration, inspectable_variable};
use super::*;
use gpui::{Modifiers, ScrollAnchor};
use lensweft_catalog::Role as FieldRole;
use lensweft_editor::Scope;

// Type hints decorate existing, validated authoring references; they must
// never create a row or read a value. List is only a declared output here.
fn structured_hint(field: &lensweft_catalog::Field) -> Option<&'static str> {
    use lensweft_catalog::FieldType;
    match (&field.role, &field.ty) {
        (FieldRole::Input | FieldRole::Output, FieldType::DataTable) => Some("DataTable"),
        (FieldRole::Input | FieldRole::Output, FieldType::Record) => Some("Record"),
        (FieldRole::Output, FieldType::List) => Some("List"),
        _ => None,
    }
}

pub(super) struct Panel {
    lens: Lens,
    pin: DraftPin,
    declaration: String,
    rows: Vec<FocusHandle>,
    selected: usize,
    close: FocusHandle,
    scroll: ScrollHandle,
}

// Properties content is nested under a single scroll child, so the field and
// its separate inspection control need their own anchors on narrow drawers.
pub(super) struct Anchors {
    pub(super) scroll: ScrollHandle,
    pub(super) fields: [ScrollAnchor; 5],
    triggers: [ScrollAnchor; 5],
}

impl Anchors {
    pub(super) fn new() -> Self {
        let scroll = ScrollHandle::new();
        Self {
            fields: std::array::from_fn(|_| ScrollAnchor::for_handle(scroll.clone())),
            triggers: std::array::from_fn(|_| ScrollAnchor::for_handle(scroll.clone())),
            scroll,
        }
    }
}

impl Studio {
    pub(super) fn reveal_binding(&self, window: &mut Window, cx: &mut Context<Self>) {
        for (handle, anchor) in self
            .file_focus
            .iter()
            .zip(&self.binding_scroll.fields)
            .chain(self.lens_focus.iter().zip(&self.binding_scroll.triggers))
        {
            if handle.is_focused(window) {
                anchor.scroll_to(window, cx);
                cx.on_next_frame(window, |_, _, cx| cx.notify());
                break;
            }
        }
    }

    pub(super) fn binding_lens_button(
        &self,
        draft: &Draft,
        entry: &'static Entry,
        i: usize,
        field_label: &'static str,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let variable = inspectable_variable(draft, i)?.id.clone();
        let workflow = draft.document().id().clone();
        let revision = draft.document().revision();
        let source = draft.selected.clone()?;
        let pin = Rc::new(DraftPin::current(self)?);
        let label = format!("Data Lens · {field_label}");
        let open = move |this: &mut Studio, w: &mut Window, c: &mut Context<Studio>| {
            if !pin.matches(this)
                || this.blocked(c)
                || this.binding_lens.is_some()
                || this.variables.is_some()
                || this.test_panel.is_some()
            {
                return;
            }
            let Some(draft) = this.document.editable() else {
                return;
            };
            let Some(Node::Action { action, .. }) = draft.selected_node() else {
                return;
            };
            if action.id() != entry.id || action.version() != entry.version {
                return;
            }
            let Some(lens) = inspect(draft, i) else {
                return;
            };
            if lens.workflow != workflow
                || lens.revision != revision
                || draft.selected.as_ref() != Some(&source)
                || lens.variable.id != variable
                || lens.uses.is_empty()
            {
                return;
            }

            this.show_binding_lens(lens, w, c);
        };
        let click = open.clone();
        Some(
            button(theme, ("binding-lens", i))
                .debug_selector(move || format!("binding-lens-{i}"))
                .track_focus(&self.lens_focus[i])
                .anchor_scroll(Some(self.binding_scroll.triggers[i].clone()))
                .key_context("ActivateChoice")
                .aria_label(label.clone())
                .px_2()
                .text_color(rgb(theme.accent))
                .child(div().min_w_0().truncate().child(label))
                .on_action(cx.listener(move |this, _: &ActivateChoice, w, c| open(this, w, c)))
                .on_click(cx.listener(move |this, _, w, c| click(this, w, c))),
        )
    }

    fn binding_lens_current(&self, panel: &Panel) -> bool {
        panel.pin.matches(self)
            && self
                .document
                .editable()
                .is_some_and(|draft| panel.lens.is_current(draft))
    }

    pub(super) fn show_binding_lens(&mut self, lens: Lens, w: &mut Window, c: &mut Context<Self>) {
        let Some(draft) = self.document.editable() else {
            return;
        };
        let Some(pin) = DraftPin::current(self).filter(|_| lens.is_current(draft)) else {
            return;
        };
        let names = file_form::name_counts(draft.document().variables());
        let declaration = file_form::variable_label(&lens.variable, &names);
        self.cancel_resize();
        self.cancel_navigation();
        c.stop_active_drag(w);
        let rows: Vec<_> = lens.uses.iter().map(|_| c.focus_handle()).collect();
        let close = c.focus_handle();
        w.focus(rows.first().unwrap_or(&close), c);
        self.binding_lens = Some(Panel {
            lens,
            pin,
            declaration,
            rows,
            selected: 0,
            close,
            scroll: ScrollHandle::new(),
        });
        c.notify();
    }

    fn close_binding_lens(&mut self, row: Option<usize>, w: &mut Window, c: &mut Context<Self>) {
        let Some(panel) = self.binding_lens.take() else {
            return;
        };
        let mut focus = self.focus.clone();
        let current = self.binding_lens_current(&panel);
        if current && let Some(draft) = self.document.editable_mut() {
            if let Origin::Field { index, .. } = panel.lens.origin {
                focus = self.lens_focus[index].clone();
            }
            if let Some(i) = row
                && let Some(current) = inspect_declaration(draft, &panel.lens.variable.id)
                && let (Some(before), Some(now)) = (panel.lens.uses.get(i), current.uses.get(i))
                && now.node == before.node
                && now.ordinal == before.ordinal
                && now.entry.id == before.entry.id
                && now.entry.version == before.entry.version
                && now.field_index == before.field_index
            {
                draft.selected = Some(now.node.clone());
                focus = self.file_focus[now.field_index].clone();
                self.variables = None;
            }
        }
        // Escape, Close or a stale target must not dismiss the parent dialog.
        if let Some(form) = &self.variables {
            w.focus(&form.list, c);
            c.notify();
            return;
        }
        if focus != self.focus && !self.show_panel(super::Panel::Properties, w) {
            // A resize while inspecting may have collapsed the original dock.
            self.workbench.drawer = Some(Side::Right);
        }
        w.focus(&focus, c);
        // The workbench is absent from the dispatch tree until the next frame.
        c.on_next_frame(w, move |this, w, c| {
            this.reveal_binding(w, c);
            c.on_next_frame(w, move |this, w, c| {
                if focus.is_focused(w) && !focus.is_rendered(w) {
                    w.focus(&this.focus, c);
                }
            });
        });
        c.notify();
    }

    fn binding_lens_key(&mut self, event: &KeyDownEvent, w: &mut Window, c: &mut Context<Self>) {
        let current = self
            .binding_lens
            .as_ref()
            .is_some_and(|panel| self.binding_lens_current(panel));
        let Some(panel) = &mut self.binding_lens else {
            return;
        };
        let key = &event.keystroke;
        let default = key.modifiers == Modifiers::default();
        match key.key.as_str() {
            "escape" if default => self.close_binding_lens(None, w, c),
            "tab" if default || key.modifiers == Modifiers::shift() => {
                if current && panel.close.is_focused(w) && !panel.rows.is_empty() {
                    w.focus(&panel.rows[panel.selected], c);
                    panel.scroll.scroll_to_item(panel.selected);
                } else {
                    w.focus(&panel.close, c);
                }
                c.notify();
            }
            "enter" | "space" if default && !event.is_held => {
                let row = current
                    .then(|| panel.rows.iter().position(|handle| handle.is_focused(w)))
                    .flatten();
                self.close_binding_lens(row, w, c);
            }
            "up" | "down" | "home" | "end" if default && current && !panel.rows.is_empty() => {
                let last = panel.rows.len() - 1;
                panel.selected = match key.key.as_str() {
                    "home" => 0,
                    "end" => last,
                    "up" => panel.selected.saturating_sub(1),
                    _ => (panel.selected + 1).min(last),
                };
                panel.scroll.scroll_to_item(panel.selected);
                w.focus(&panel.rows[panel.selected], c);
                c.notify();
            }
            _ => return,
        }
        w.prevent_default();
        c.stop_propagation();
    }

    pub(super) fn binding_lens_view(
        &self,
        panel: &Panel,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let lens = &panel.lens;
        let current = self.binding_lens_current(panel);
        let declared_json = current && lens.json_declared_target;
        let vi = self.locale == Locale::Vi;
        let title = if vi {
            "Data Lens · Nơi sử dụng"
        } else {
            "Data Lens · Where used"
        };
        let close = if vi { "Đóng" } else { "Close" };
        let scope = match lens.variable.scope {
            Scope::Input if vi => "Đầu vào quy trình",
            Scope::Output if vi => "Đầu ra quy trình",
            Scope::Local if vi => "Biến cục bộ",
            Scope::Input => "Workflow input",
            Scope::Output => "Workflow output",
            Scope::Local => "Local variable",
        };
        let declaration =
            current.then(|| format!("{scope} · {:?} · {}", lens.variable.ty, panel.declaration));
        let unavailable = self.locale.label(Msg::Dv21ProvenanceUnavailable);
        let aria = format!(
            "{title} · {}",
            declaration.as_deref().unwrap_or(unavailable)
        );
        let caption = if vi {
            "Trường hỗ trợ · Mọi nhánh"
        } else {
            "Supported draft fields · All branches"
        };
        let count = format!("{caption} · {}/{}", lens.uses.len(), lens.total);
        let rows = lens
            .uses
            .iter()
            .enumerate()
            .filter(|_| current)
            .map(|(i, usage)| {
                let field = usage
                    .entry
                    .fields()
                    .nth(usage.field_index)
                    .expect("resolved field");
                let role = match (&field.role, vi) {
                    (FieldRole::Output, true) => "Đích",
                    (FieldRole::Output, false) => "Target",
                    (_, true) => "Nguồn",
                    (_, false) => "Source",
                };
                let action = self.locale.label(usage.entry.title);
                let label = self
                    .locale
                    .label(crate::catalog::binding_label(field).expect("form field"));
                let detail = format!("{role} · {label}");
                let ordinal = format!("#{} · {action}", usage.ordinal);
                let hint = structured_hint(field);
                let aria = hint.map_or_else(
                    || format!("{ordinal} · {detail}"),
                    |kind| format!("{ordinal} · {detail} · {kind}"),
                );
                button(theme, ("binding-use", i))
                    .debug_selector(move || format!("binding-use-{i}"))
                    .aria_label(aria)
                    .track_focus(&panel.rows[i])
                    .px_2()
                    .h(px(48.))
                    .w_full()
                    .min_w_0()
                    .when(panel.selected == i, |row| row.bg(rgb(theme.selection)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(ordinal))
                            .child(div().truncate().text_color(rgb(theme.muted)).child(detail)),
                    )
                    .when_some(hint, |row, kind| {
                        row.child(
                            div()
                                .debug_selector(move || format!("binding-use-structured-{i}"))
                                .flex_none()
                                .px_1()
                                .text_size(px(metrics::CAPTION))
                                .text_color(rgb(theme.muted))
                                .child(kind),
                        )
                    })
                    .child(Icon::Right.glyph(theme.accent))
                    .on_click(
                        cx.listener(move |this, _, w, c| this.close_binding_lens(Some(i), w, c)),
                    )
            });
        let dialog = div()
            .id("binding-lens-dialog")
            .debug_selector(|| "binding-lens-dialog".into())
            .role(Role::Dialog)
            .aria_label(aria)
            .flex()
            .flex_col()
            .gap_2()
            .w(px(460.))
            .max_w_full()
            .max_h_full()
            .p_3()
            .bg(rgb(theme.workspace))
            .border_1()
            .border_color(rgb(theme.control_outline))
            .rounded(px(metrics::DIALOG_RADIUS))
            .shadow_lg()
            .on_key_down(cx.listener(Self::binding_lens_key))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .when_some(declaration, |dialog, declaration| {
                dialog
                    .child(div().truncate().child(declaration))
                    .child(
                        div()
                            .debug_selector(|| "binding-lens-provenance".into())
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(self.locale.label(Msg::Dv21ProvenanceDeclaration)),
                    )
                    .child(
                        div()
                            .debug_selector(|| "binding-lens-value-withheld".into())
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(self.locale.label(Msg::Dv21ValueWithheld)),
                    )
                    .child(
                        div()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(count),
                    )
            })
            .when(!current, |dialog| {
                dialog.child(
                    div()
                        .debug_selector(|| "binding-lens-provenance-unavailable".into())
                        .when_some(panel.rows.get(panel.selected), |notice, focus| {
                            notice.track_focus(focus)
                        })
                        .text_color(rgb(theme.muted))
                        .child(unavailable),
                )
            })
            .when(declared_json, |dialog| {
                dialog.child(
                    div()
                        .debug_selector(|| "binding-lens-json-target".into())
                        .text_color(rgb(theme.muted))
                        .child(self.locale.label(Msg::JsonLiteralDeclaredOutput)),
                )
            })
            .when(
                current && lens.uses.is_empty() && !declared_json,
                |dialog| {
                    let guidance = match lens.variable.scope {
                        Scope::Input => Msg::VariableLensEmptyInput,
                        _ => Msg::VariableLensEmptyLocal,
                    };
                    dialog.child(
                        div()
                            .debug_selector(|| "binding-lens-empty".into())
                            .text_color(rgb(theme.muted))
                            .child(self.locale.label(guidance)),
                    )
                },
            )
            .child(
                div()
                    .id("binding-uses")
                    .min_h_0()
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .track_scroll(&panel.scroll)
                    .children(rows),
            )
            .child(
                button(theme, "binding-lens-close")
                    .debug_selector(|| "binding-lens-close".into())
                    .track_focus(&panel.close)
                    .aria_label(close)
                    .px_2()
                    .justify_center()
                    .child(close)
                    .on_click(cx.listener(|this, _, w, c| this.close_binding_lens(None, w, c))),
            );
        div()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p_3()
            .bg(rgb(theme.canvas))
            .text_color(rgb(theme.ink))
            .font_family(super::adaptive::FAMILY)
            .text_size(px(metrics::BODY))
            .line_height(px(18.))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(dialog)
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "binding_lens_test.rs"]
mod tests;
