//! On-demand navigation only. The modal owns no mutable editor state, and
//! activation rechecks the current draft rather than trusting a rendered row.
use super::binding_lens_query::{Lens, Origin, inspect, inspect_declaration, inspectable_variable};
use super::*;
use crate::inspection::{Inspection, Value};
use gpui::{Modifiers, ScrollAnchor};
use lensweft_catalog::Role as FieldRole;
use lensweft_editor::{Scalar, Scope};
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};

const AUTHORED_TABLE_LIMIT: usize = 8;

struct UseTableRow {
    id: u64,
    ordinal: i64,
    action: &'static str,
    role: &'static str,
    field: &'static str,
}

fn authored_use_table_rows(lens: &Lens, locale: Locale) -> Option<Vec<UseTableRow>> {
    if !matches!(
        lens.variable.ty,
        Scalar::DataTable | Scalar::List | Scalar::Record
    ) || lens.uses.is_empty()
    {
        return None;
    }
    let vi = locale == Locale::Vi;
    let mut seen = HashSet::new();
    lens.uses
        .iter()
        .take(AUTHORED_TABLE_LIMIT)
        .map(|usage| {
            let field = usage.entry.fields().nth(usage.field_index)?;
            let (canonical_role, role) = match (&field.role, vi) {
                (FieldRole::Input, false) => (0u8, "Source"),
                (FieldRole::Input, true) => (0u8, "Nguồn"),
                (FieldRole::Output, false) => (1u8, "Target"),
                (FieldRole::Output, true) => (1u8, "Đích"),
                _ => return None,
            };
            let mut stable = DefaultHasher::new();
            (
                usage.node.as_str(),
                usage.entry.id,
                usage.entry.version,
                canonical_role,
                field.key,
            )
                .hash(&mut stable);
            let id = stable.finish();
            // Never let a duplicate tuple or hash collision alias a painted row.
            if !seen.insert(id) {
                return None;
            }
            Some(UseTableRow {
                id,
                ordinal: i64::try_from(usage.ordinal).ok()?,
                action: locale.label(usage.entry.title),
                role,
                field: locale.label(crate::catalog::binding_label(field)?),
            })
        })
        .collect()
}

struct UseTablePanel {
    table: Inspection,
    back: FocusHandle,
    shown: usize,
}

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
    table_button: FocusHandle,
    table: Option<UseTablePanel>,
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
            table_button: c.focus_handle(),
            table: None,
            scroll: ScrollHandle::new(),
        });
        c.notify();
    }

    fn close_binding_lens(&mut self, row: Option<usize>, w: &mut Window, c: &mut Context<Self>) {
        if self
            .binding_lens
            .as_ref()
            .is_some_and(|panel| panel.table.is_some())
        {
            return;
        }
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

    fn binding_lens_table_ready(&self, panel: &Panel, cx: &App) -> bool {
        crate::ui::studio_kit_ready(cx)
            && self.binding_lens_current(panel)
            && matches!(
                panel.lens.variable.ty,
                Scalar::DataTable | Scalar::List | Scalar::Record
            )
            && !panel.lens.uses.is_empty()
    }

    fn open_binding_use_table(
        &mut self,
        painted: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.binding_lens.as_ref().filter(|panel| {
            panel.table.is_none()
                && panel.table_button == *painted
                && painted.is_rendered(w)
                && self.binding_lens_table_ready(panel, cx)
        }) else {
            return;
        };
        let Some(rows) = authored_use_table_rows(&panel.lens, self.locale) else {
            return;
        };
        let headers = if self.locale == Locale::Vi {
            ["Bước", "Hành động", "Vai trò", "Trường"]
        } else {
            ["Step", "Action", "Role", "Field"]
        };
        let cells: Vec<_> = rows
            .iter()
            .map(|row| {
                [
                    Value::Integer(row.ordinal),
                    Value::Text(row.action),
                    Value::Text(row.role),
                    Value::Text(row.field),
                ]
            })
            .collect();
        let bounded: Vec<_> = rows
            .iter()
            .zip(&cells)
            .map(|(row, values)| (row.id, values.as_slice()))
            .collect();
        let Some(table) = Inspection::for_authored_uses(&headers, &bounded, self.locale, w, cx)
        else {
            return;
        };
        table.focus(w, cx);
        self.binding_lens.as_mut().unwrap().table = Some(UseTablePanel {
            table,
            back: cx.focus_handle().tab_stop(true),
            shown: rows.len(),
        });
        cx.notify();
    }

    fn close_binding_use_table(
        &mut self,
        painted: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.binding_lens.as_ref().filter(|panel| {
            panel
                .table
                .as_ref()
                .is_some_and(|table| table.back == *painted)
                && painted.is_rendered(w)
        }) else {
            return;
        };
        let back_to_offer = self.binding_lens_table_ready(panel, cx);
        let panel = self.binding_lens.as_mut().unwrap();
        panel.table = None;
        w.focus(
            if back_to_offer {
                &panel.table_button
            } else {
                &panel.close
            },
            cx,
        );
        cx.notify();
    }

    fn binding_use_table_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.binding_lens.as_ref() else {
            return;
        };
        let Some(table) = &panel.table else { return };
        let plain = event.keystroke.modifiers == Modifiers::default();
        let back = table.back.clone();
        match event.keystroke.key.as_str() {
            "escape" if plain => {
                // A repeat is never a new dismissal, even after the table remounts.
                if !event.is_held {
                    self.close_binding_use_table(&back, w, cx);
                }
            }
            "tab" if plain || event.keystroke.modifiers == Modifiers::shift() => {
                if back.is_focused(w) && self.binding_lens_table_ready(panel, cx) {
                    table.table.focus(w, cx);
                } else {
                    w.focus(&back, cx);
                }
                cx.notify();
            }
            _ => return,
        }
        w.prevent_default();
        cx.stop_propagation();
    }

    fn binding_use_table_view(
        &self,
        panel: &Panel,
        table: &UseTablePanel,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let title = self.locale.label(Msg::Source(
            "Authored binding-use table",
            "Bảng nơi sử dụng đã khai báo",
        ));
        let back = self.locale.label(Msg::Back);
        let usable = self.binding_lens_table_ready(panel, cx);
        let pointer_origin = table.back.clone();
        div()
            .id("binding-use-table-dialog")
            .debug_selector(|| "binding-use-table-dialog".into())
            .key_context(crate::ui::studio_kit_local_table_escape_context())
            .role(Role::Dialog)
            .aria_label(title)
            .flex()
            .flex_col()
            .gap_2()
            .w(px(740.))
            .max_w_full()
            .max_h_full()
            .p_3()
            .bg(rgb(theme.workspace))
            .border_1()
            .border_color(rgb(theme.control_outline))
            .rounded(px(metrics::DIALOG_RADIUS))
            .shadow_lg()
            .on_key_down(cx.listener(Self::binding_use_table_key))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .when(usable, |dialog| {
                let subtitle = format!(
                    "{} · {}/{}",
                    self.locale.label(Msg::Source(
                        "Read-only authored uses",
                        "Chỉ xem nơi sử dụng đã khai báo"
                    )),
                    table.shown,
                    panel.lens.total,
                );
                dialog
                    .child(
                        div()
                            .id("binding-use-table-count")
                            .role(Role::Status)
                            .aria_label(subtitle.clone())
                            .child(subtitle),
                    )
                    .child(
                        div()
                            .min_h_0()
                            .flex_1()
                            .h(px(244.))
                            .child(table.table.view(false, cx)),
                    )
            })
            .when(!usable, |dialog| {
                dialog.child(
                    div()
                        .id("binding-use-table-stale")
                        .track_focus(&table.table.focus_handle(cx))
                        .child(self.locale.label(Msg::Dv21ProvenanceUnavailable)),
                )
            })
            .child(
                button(theme, &table.back)
                    .debug_selector(|| "binding-use-table-back".into())
                    .track_focus(&table.back)
                    .px_2()
                    .aria_label(back)
                    .child(back)
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.close_binding_use_table(&pointer_origin, w, cx);
                    })),
            )
    }

    fn binding_lens_key(&mut self, event: &KeyDownEvent, w: &mut Window, c: &mut Context<Self>) {
        if self
            .binding_lens
            .as_ref()
            .is_some_and(|panel| panel.table.is_some())
        {
            return;
        }
        let current = self
            .binding_lens
            .as_ref()
            .is_some_and(|panel| self.binding_lens_current(panel));
        let offer = self.binding_lens.as_ref().is_some_and(|panel| {
            self.binding_lens_table_ready(panel, c) && panel.table_button.is_rendered(w)
        });
        let Some(panel) = &mut self.binding_lens else {
            return;
        };
        let key = &event.keystroke;
        let default = key.modifiers == Modifiers::default();
        match key.key.as_str() {
            "escape" if default && !event.is_held => self.close_binding_lens(None, w, c),
            "tab" if offer && (default || key.modifiers == Modifiers::shift()) => {
                let first = panel.rows.get(panel.selected).unwrap_or(&panel.close);
                let stops = [first, &panel.table_button, &panel.close];
                let index = stops
                    .iter()
                    .position(|handle| handle.is_focused(w))
                    .unwrap_or(0);
                let target = stops[(index + if default { 1 } else { 2 }) % stops.len()];
                w.focus(target, c);
                if target == first {
                    panel.scroll.scroll_to_item(panel.selected);
                }
                c.notify();
            }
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
                if offer && panel.table_button.is_focused(w) {
                    let painted = panel.table_button.clone();
                    self.open_binding_use_table(&painted, w, c);
                    w.prevent_default();
                    c.stop_propagation();
                    return;
                }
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
        if let Some(table) = &panel.table {
            return binding_lens_overlay(
                theme,
                self.binding_use_table_view(panel, table, theme, cx),
            )
            .into_any_element();
        }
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
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .when(self.binding_lens_table_ready(panel, cx), |footer| {
                        let label = self.locale.label(Msg::Source(
                            "View binding-use table",
                            "Xem bảng nơi sử dụng",
                        ));
                        let painted = panel.table_button.clone();
                        footer.child(
                            button(theme, &panel.table_button)
                                .debug_selector(|| "binding-lens-open-table".into())
                                .track_focus(&panel.table_button)
                                .px_2()
                                .aria_label(label)
                                .child(label)
                                .on_click(cx.listener(move |this, _, w, c| {
                                    this.open_binding_use_table(&painted, w, c);
                                })),
                        )
                    })
                    .child(
                        button(theme, "binding-lens-close")
                            .debug_selector(|| "binding-lens-close".into())
                            .track_focus(&panel.close)
                            .aria_label(close)
                            .px_2()
                            .flex_1()
                            .justify_center()
                            .child(close)
                            .on_click(
                                cx.listener(|this, _, w, c| this.close_binding_lens(None, w, c)),
                            ),
                    ),
            );
        binding_lens_overlay(theme, dialog).into_any_element()
    }
}

fn binding_lens_overlay(theme: Theme, dialog: impl IntoElement) -> impl IntoElement {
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

#[cfg(all(test, target_os = "linux"))]
#[path = "binding_lens_test.rs"]
mod tests;

#[cfg(all(test, target_os = "linux", debug_assertions))]
mod use_table_tests {
    use super::*;
    use gpui::{ClipboardItem, TestAppContext, px, size};
    use lensweft_editor::{
        Action, Bindings, EditorSession, Id, Input, Node, Variable, WorkflowDocument,
        workflow::WorkflowDraft,
    };

    fn sample() -> Draft {
        let id = |s: &str| Id::new(s).unwrap();
        let mut vars = vec![
            Variable {
                id: id("table"),
                name: "Lookup source".into(),
                ty: Scalar::DataTable,
                scope: Scope::Input,
            },
            Variable {
                id: id("key"),
                name: "Lookup key".into(),
                ty: Scalar::Record,
                scope: Scope::Input,
            },
        ];
        let body = (0..10)
            .map(|i| {
                let out = id(&format!("record_{i}"));
                vars.push(Variable {
                    id: out.clone(),
                    name: format!("Result {i}"),
                    ty: Scalar::Record,
                    scope: Scope::Local,
                });
                Node::Action {
                    id: id(&format!("lookup_{i}")),
                    action: Action::catalog(
                        "data.lookup",
                        1,
                        Bindings {
                            inputs: [
                                ("table".into(), Input::Variable(id("table"))),
                                ("key".into(), Input::Variable(id("key"))),
                            ]
                            .into(),
                            outputs: [("record".into(), out)].into(),
                        },
                    )
                    .unwrap(),
                }
            })
            .collect();
        let document =
            WorkflowDocument::with_variables(id("authoring_table"), 11, body, vars).unwrap();
        Draft::new(WorkflowDraft::new(
            "Authored uses",
            EditorSession::new(document),
        ))
    }

    #[test]
    fn authored_use_table_bounds_and_ids_are_independent_of_locale_and_display_order() {
        use super::super::binding_lens_query::inspect_declaration;
        let draft = sample();
        let mut lens = inspect_declaration(&draft, &Id::new("table").unwrap()).unwrap();
        assert_eq!(lens.total, 10);
        let en = authored_use_table_rows(&lens, Locale::En).unwrap();
        let vi = authored_use_table_rows(&lens, Locale::Vi).unwrap();
        assert_eq!(en.len(), 8);
        assert_eq!(en.iter().map(|row| row.id).collect::<HashSet<_>>().len(), 8);
        assert_eq!(
            en.iter().map(|row| row.id).collect::<Vec<_>>(),
            vi.iter().map(|row| row.id).collect::<Vec<_>>()
        );
        assert!(en.iter().all(|row| row.role == "Source"));
        assert!(vi.iter().all(|row| row.role == "Nguồn"));
        lens.uses.swap(0, 1);
        let swapped = authored_use_table_rows(&lens, Locale::En).unwrap();
        assert_eq!((swapped[0].id, swapped[1].id), (en[1].id, en[0].id));
        lens.variable.ty = Scalar::Text;
        assert!(authored_use_table_rows(&lens, Locale::En).is_none());
    }

    #[gpui::test]
    fn authored_kit_table_keeps_full_lens_read_only_and_returns_to_its_opener(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(viewport);
            let (wire, before_selection) = studio.update_in(cx, |s, w, app| {
                assert!(crate::ui::studio_kit_ready(app));
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(sample())), "fixture", w, app);
                let draft = s.document.editable().unwrap();
                let snapshot = (draft.workflow_bytes(), draft.selected.clone());
                s.open_variables(w, app);
                app.write_to_clipboard(ClipboardItem::new_string("keep".into()));
                snapshot
            });
            cx.simulate_keystrokes("alt-i tab tab tab tab tab enter");
            cx.update(|w, app| {
                let s = studio.read(app);
                let panel = s.binding_lens.as_ref().unwrap();
                assert_eq!(panel.lens.total, 10);
                assert!(panel.rows[0].is_focused(w));
            });
            if locale == Locale::En {
                cx.simulate_keystrokes("tab enter");
            } else {
                let button = cx.debug_bounds("binding-lens-open-table").unwrap();
                let dialog = cx.debug_bounds("binding-lens-dialog").unwrap();
                assert!(dialog.contains(&button.origin) && dialog.contains(&button.bottom_right()));
                cx.simulate_click(button.center(), Modifiers::default());
            }
            cx.simulate_keystrokes("end ctrl-1 ctrl-c");
            cx.update(|w, app| {
                let s = studio.read(app);
                let panel = s.binding_lens.as_ref().unwrap();
                let table = panel.table.as_ref().unwrap();
                assert_eq!((table.shown, panel.lens.total), (8, 10));
                let rows = authored_use_table_rows(&panel.lens, locale).unwrap();
                assert_eq!(table.table.selected_id(app), Some(rows[7].id));
                assert!(table.table.focus_handle(app).is_focused(w));
                assert_eq!(app.read_from_clipboard().unwrap().text().unwrap(), "keep");
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.workflow_bytes(), wire);
                assert_eq!(draft.selected, before_selection);
                assert_eq!(draft.editor().undo_depth(), 0);
            });
            cx.simulate_keystrokes("tab shift-tab escape");
            cx.update(|w, app| {
                let s = studio.read(app);
                let panel = s.binding_lens.as_ref().unwrap();
                assert!(panel.table.is_none() && panel.table_button.is_focused(w));
                assert_eq!((panel.selected, panel.rows.len()), (0, 10));
            });
            cx.simulate_keystrokes("shift-tab enter");
            cx.update(|_, app| {
                let s = studio.read(app);
                let draft = s.document.editable().unwrap();
                assert!(s.binding_lens.is_none() && s.variables.is_none());
                assert_eq!(draft.selected.as_ref().unwrap().as_str(), "lookup_0");
                assert_eq!(draft.workflow_bytes(), wire);
                assert_eq!(draft.editor().undo_depth(), 0);
            });
        }
    }

    #[gpui::test]
    fn authored_kit_table_held_escape_preserves_row_and_returns_one_layer(cx: &mut TestAppContext) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let escape = gpui::Keystroke::parse("escape").unwrap();
        let held = KeyDownEvent {
            keystroke: escape.clone(),
            is_held: true,
            prefer_character_input: false,
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1100.), px(780.))),
            (Locale::Vi, size(px(352.), px(320.))),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(viewport);
            let before = studio.update_in(cx, |s, w, app| {
                assert!(crate::ui::studio_kit_ready(app));
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                s.replace_document(Document::Editable(Box::new(sample())), "fixture", w, app);
                let before = s.document.editable().unwrap().workflow_bytes();
                s.open_variables(w, app);
                before
            });
            cx.simulate_keystrokes("alt-i tab tab tab tab tab enter tab enter end");
            let (table_focus, back, selected_id, opener) = cx.update(|w, app| {
                let panel = studio
                    .read(app)
                    .binding_lens
                    .as_ref()
                    .expect("mounted Lens");
                let table = panel.table.as_ref().expect("mounted Kit Table");
                let focus = table.table.focus_handle(app);
                let target = authored_use_table_rows(&panel.lens, locale).unwrap()[7].id;
                assert!(focus.is_focused(w) && focus.is_rendered(w));
                assert_eq!(table.table.selected_id(app), Some(target));
                (
                    focus,
                    table.back.clone(),
                    target,
                    panel.table_button.clone(),
                )
            });
            // Feed a held key through the real GPUI dispatch path, separately
            // from a new press. A collapsed table here is the distinct stock fault.
            cx.simulate_event(held.clone());
            cx.update(|w, app| {
                let panel = studio.read(app).binding_lens.as_ref().unwrap();
                let table = panel
                    .table
                    .as_ref()
                    .expect("held Escape closed the authored table");
                assert_eq!(table.back, back);
                assert!(table_focus.is_focused(w) && table_focus.is_rendered(w));
                assert_eq!(table.table.selected_id(app), Some(selected_id));
            });
            cx.simulate_event(gpui::KeyUpEvent {
                keystroke: escape.clone(),
            });
            cx.simulate_keystrokes("escape");
            cx.simulate_event(held.clone());
            cx.update(|w, app| {
                let studio = studio.read(app);
                let panel = studio
                    .binding_lens
                    .as_ref()
                    .expect("returned to original Lens");
                assert!(panel.table.is_none());
                assert_eq!(panel.table_button, opener);
                assert!(opener.is_focused(w) && opener.is_rendered(w));
                assert!(studio.variables.is_some());
                let draft = studio.document.editable().unwrap();
                assert_eq!(draft.workflow_bytes(), before);
                assert_eq!(draft.editor().undo_depth(), 0);
            });
            cx.simulate_event(gpui::KeyUpEvent {
                keystroke: escape.clone(),
            });
            // A second fresh Escape is still the original Lens → Variables route.
            cx.simulate_keystrokes("escape");
            cx.update(|w, app| {
                let s = studio.read(app);
                assert!(s.binding_lens.is_none());
                assert!(s.variables.as_ref().unwrap().list.is_focused(w));
            });
        }
    }
}
