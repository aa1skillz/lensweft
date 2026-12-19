use crate::catalog::Msg;
use gpui::{
    Context, Entity, FocusHandle, Focusable, FontWeight, KeyDownEvent, Modifiers, MouseButton,
    Role, ScrollHandle, Window, div, prelude::*, px, rgb,
};
use lensweft_editor::{EditError, Id, Scalar, Scope};

use super::{Studio, binding_lens_query::inspect_declaration, button, button_base, toggled};
use crate::{
    input::TextInput,
    style::{PRIMARY, PRIMARY_HOVER, PRIMARY_TEXT, Theme, metrics},
};

const LOCAL_TYPES: [Scalar; 6] = [
    Scalar::Boolean,
    Scalar::Text,
    Scalar::DataTable,
    Scalar::Record,
    Scalar::List,
    Scalar::Json,
];
const INPUT_TYPES: [Scalar; 4] = [
    Scalar::Text,
    Scalar::FilePath,
    Scalar::DataTable,
    Scalar::Record,
];
const SCOPES: [Scope; 2] = [Scope::Local, Scope::Input];

fn type_label(ty: Scalar) -> &'static str {
    match ty {
        Scalar::Boolean => "Boolean",
        Scalar::Text => "Text",
        Scalar::DataTable => "DataTable",
        Scalar::Record => "Record",
        Scalar::Date => "Date",
        Scalar::Json => "JSON",
        Scalar::List => "List",
        Scalar::FilePath => "FilePath",
    }
}

pub(super) struct Variables {
    workflow: Id,
    revision: u64,
    restore: FocusHandle,
    name: Entity<TextInput>,
    scope: Scope,
    scopes: [FocusHandle; SCOPES.len()],
    ty: Scalar,
    types: [FocusHandle; LOCAL_TYPES.len()],
    pub(super) list: FocusHandle,
    selected: usize,
    scroll: ScrollHandle,
    cancel: FocusHandle,
    add: FocusHandle,
    error: Option<&'static str>,
}

impl Variables {
    fn page_declaration(&self, last: usize, forward: bool) -> Option<usize> {
        let aperture = self.scroll.bounds().size.height;
        let selected = self.selected.min(last);
        let pivot = self.scroll.bounds_for_item(selected)?.top();
        if aperture <= px(0.) {
            return None;
        }
        let mut page = selected;
        loop {
            let next = if forward {
                page.checked_add(1).filter(|&index| index <= last)
            } else {
                page.checked_sub(1)
            };
            let Some(next) = next else { break };
            let Some(bounds) = self.scroll.bounds_for_item(next) else {
                break;
            };
            let traveled = if forward {
                bounds.top() - pivot
            } else {
                pivot - bounds.top()
            };
            if traveled <= px(0.) || (page != selected && traveled > aperture) {
                break;
            }
            page = next;
            // A short dialog can expose less than one full row. Still move
            // one declaration, rather than skipping a row or trapping focus.
            if traveled >= aperture {
                break;
            }
        }
        Some(page)
    }

    fn kinds(&self) -> &'static [Scalar] {
        if self.scope == Scope::Input {
            &INPUT_TYPES
        } else {
            &LOCAL_TYPES
        }
    }
}

/// Extended Local types sit beyond the legacy Tab ring.
fn local_list_reverse_type(scope: Scope, selected: Scalar) -> Option<usize> {
    (scope == Scope::Local)
        .then(|| LOCAL_TYPES.iter().position(|&kind| kind == selected))
        .flatten()
        .filter(|&index| index >= INPUT_TYPES.len())
}

impl Studio {
    pub(super) fn open_variables(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_busy
            || self.variables.is_some()
            || self.settings.is_some()
            || self.picker.is_some()
            || self.property.is_some()
            || self.palette.is_some()
            || self.library_search.is_composing(cx)
        {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        let workflow = draft.document().id().clone();
        let revision = draft.document().revision();
        self.close_menu(window, cx);
        self.cancel_resize();
        self.cancel_navigation();
        cx.stop_active_drag(window);
        let theme = self.theme();
        let label = self.locale.label(Msg::VariableName);
        let name = cx.new(|cx| TextInput::single_line(theme, "", label, cx));
        let restore = window
            .focused(cx)
            .filter(|focus| focus.is_rendered(window))
            .unwrap_or_else(|| self.focus.clone());
        window.focus(&name.focus_handle(cx), cx);
        self.variables = Some(Variables {
            workflow,
            revision,
            restore,
            name,
            scope: Scope::Local,
            scopes: std::array::from_fn(|_| cx.focus_handle()),
            ty: Scalar::Text,
            types: std::array::from_fn(|_| cx.focus_handle()),
            list: cx.focus_handle().tab_stop(true),
            selected: 0,
            scroll: ScrollHandle::new(),
            cancel: cx.focus_handle(),
            add: cx.focus_handle(),
            error: None,
        });
        cx.notify();
    }

    fn select_variable_scope(&mut self, scope: Scope, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.variables else {
            return;
        };
        if form.name.read(cx).is_composing() {
            return;
        }
        if form.scope != scope {
            form.scope = scope;
            if !form.kinds().contains(&form.ty) {
                form.ty = Scalar::Text;
            }
            form.error = None;
            form.selected = 0;
            form.scroll.set_offset(Default::default());
        }
        window.focus(&form.name.focus_handle(cx), cx);
        cx.notify();
    }

    fn close_variables(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .variables
            .as_ref()
            .is_some_and(|form| form.name.read(cx).is_composing())
        {
            return;
        }
        if let Some(form) = self.variables.take() {
            // The workbench is absent from the dispatch tree while the dialog is visible.
            window.focus(&form.restore, cx);
            // Check the anchor after the workbench has had a frame to render at the current size.
            if form.restore != self.focus {
                cx.on_next_frame(window, move |_, window, cx| {
                    cx.on_next_frame(window, move |this, window, cx| {
                        if form.restore.is_focused(window) && !form.restore.is_rendered(window) {
                            window.focus(&this.focus, cx);
                        }
                    });
                });
            }
            cx.notify();
        }
    }

    fn add_variable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.variables else {
            return;
        };
        let input = form.name.read(cx);
        if input.is_composing() {
            return;
        }
        let name = input.value();
        let workflow_input = form.scope == Scope::Input;
        let result = self
            .document
            .editable_mut()
            .ok_or(EditError::WrongWorkflow)
            .and_then(|draft| {
                if workflow_input {
                    draft.add_workflow_input(form.workflow.clone(), form.revision, name, form.ty)
                } else {
                    draft.add_local_variable(form.workflow.clone(), form.revision, name, form.ty)
                }
            });
        let locale = self.locale;
        let labels = match result {
            Ok(()) => {
                let notice = if workflow_input {
                    Msg::VariableInputAdded
                } else {
                    Msg::VariableAdded
                };
                self.set_notice(notice, false);
                self.close_variables(window, cx);
                return;
            }
            Err(EditError::InvalidVariableName) if name.trim().is_empty() => {
                Msg::VariableNameRequired
            }
            Err(EditError::InvalidVariableName) => Msg::VariableNameUnique,
            Err(EditError::WrongWorkflow | EditError::StaleRevision { .. }) if workflow_input => {
                Msg::VariableInputStale
            }
            Err(EditError::WrongWorkflow | EditError::StaleRevision { .. }) => Msg::VariableStale,
            Err(_) => Msg::VariableFailed,
        };
        form.error = Some(locale.label(labels));
        window.focus(&form.name.focus_handle(cx), cx);
        cx.notify();
    }

    fn inspect_variable_row(
        &mut self,
        index: usize,
        clicked: Option<&Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) || self.binding_lens.is_some() || self.test_panel.is_some() {
            return;
        }
        let Some(form) = &mut self.variables else {
            return;
        };
        let input = form.name.read(cx);
        if input.is_composing() {
            return;
        }
        // A successful jump closes Variables. Never discard a name in progress.
        if !input.value().is_empty() {
            form.error = Some(self.locale.label(Msg::VariableLensName));
            window.focus(&form.name.focus_handle(cx), cx);
            cx.notify();
            return;
        }
        let lens = self.document.editable().and_then(|draft| {
            let doc = draft.document();
            if doc.id() != &form.workflow || doc.revision() != form.revision {
                return None;
            }
            let variable = doc
                .variables()
                .iter()
                .filter(|v| v.scope == form.scope)
                .nth(index)?;
            if clicked.is_some_and(|id| *id != variable.id) {
                return None;
            }
            inspect_declaration(draft, &variable.id)
        });
        let Some(lens) = lens else {
            form.error = Some(self.locale.label(if form.scope == Scope::Input {
                Msg::VariableInputStale
            } else {
                Msg::VariableStale
            }));
            cx.notify();
            return;
        };
        form.selected = index;
        form.scroll.scroll_to_item(index);
        form.error = None;
        self.show_binding_lens(lens, window, cx);
    }

    fn variable_keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.variables else { return };
        if form.name.read(cx).is_composing() {
            return;
        }
        let key = &event.keystroke;
        let name = form.name.focus_handle(cx);
        let kinds = form.kinds();
        let focused_type = form.types[..kinds.len()]
            .iter()
            .position(|handle| handle.is_focused(window));
        // Preserve the established Tab route into the declaration list. The
        // Local type group exposes its additional choices with Left/Right.
        let mut controls = vec![&name];
        controls.extend(&form.types[..INPUT_TYPES.len()]);
        controls.extend([&form.list, &form.cancel, &form.add]);
        controls.extend(&form.scopes);
        let index = controls
            .iter()
            .position(|handle| handle.is_focused(window))
            .unwrap_or(0);
        match (key.key.as_str(), key.modifiers) {
            ("i", modifiers) if modifiers == Modifiers::alt() => {
                self.select_variable_scope(Scope::Input, window, cx)
            }
            ("l", modifiers) if modifiers == Modifiers::alt() => {
                self.select_variable_scope(Scope::Local, window, cx)
            }
            ("tab", modifiers)
                if modifiers == Modifiers::default() || modifiers == Modifiers::shift() =>
            {
                let step = if modifiers.shift {
                    controls.len() - 1
                } else {
                    1
                };
                let selected_extension = if modifiers.shift
                    && form.list.is_rendered(window)
                    && form.list.is_focused(window)
                {
                    local_list_reverse_type(form.scope, form.ty)
                        .map(|index| &form.types[index])
                        .filter(|focus| focus.is_rendered(window))
                } else {
                    None
                };
                let target = if let Some(focus) = selected_extension {
                    focus
                } else if focused_type.is_some_and(|i| i >= INPUT_TYPES.len()) {
                    if modifiers.shift {
                        &form.types[INPUT_TYPES.len() - 1]
                    } else {
                        &form.list
                    }
                } else {
                    controls[(index + step) % controls.len()]
                };
                if target == &form.list {
                    form.scroll.scroll_to_item(form.selected);
                }
                window.focus(target, cx);
            }
            ("left" | "right", modifiers)
                if form.scope == Scope::Local && modifiers == Modifiers::default() =>
            {
                let Some(i) = focused_type else { return };
                let next = if key.key == "left" {
                    i.saturating_sub(1)
                } else {
                    (i + 1).min(kinds.len() - 1)
                };
                window.focus(&form.types[next], cx);
            }
            ("escape", modifiers) if modifiers == Modifiers::default() => {
                self.close_variables(window, cx)
            }
            ("enter", modifiers)
                if index == 0 && focused_type.is_none() && modifiers == Modifiers::default() =>
            {
                self.add_variable(window, cx)
            }
            ("enter" | "space", modifiers) if modifiers == Modifiers::default() => {
                match focused_type {
                    Some(i) => {
                        self.variables.as_mut().unwrap().ty = kinds[i];
                        cx.notify();
                    }
                    _ if form.scopes[0].is_focused(window) => {
                        self.select_variable_scope(Scope::Local, window, cx)
                    }
                    _ if form.scopes[1].is_focused(window) => {
                        self.select_variable_scope(Scope::Input, window, cx)
                    }
                    _ if form.list.is_focused(window) && !event.is_held => {
                        if self.document.editable().is_some_and(|draft| {
                            draft
                                .document()
                                .variables()
                                .iter()
                                .any(|v| v.scope == form.scope)
                        }) {
                            self.inspect_variable_row(form.selected, None, window, cx);
                        }
                    }
                    _ if form.cancel.is_focused(window) => self.close_variables(window, cx),
                    _ if form.add.is_focused(window) => self.add_variable(window, cx),
                    _ => return,
                }
            }
            ("up" | "down" | "pageup" | "pagedown" | "home" | "end", modifiers)
                if form.list.is_focused(window) && modifiers == Modifiers::default() =>
            {
                let Some(draft) = self.document.editable() else {
                    return;
                };
                let count = draft
                    .document()
                    .variables()
                    .iter()
                    .filter(|v| v.scope == form.scope)
                    .count();
                let Some(last) = count.checked_sub(1) else {
                    return;
                };
                let next = match key.key.as_str() {
                    "up" => form.selected.saturating_sub(1),
                    "down" => (form.selected + 1).min(last),
                    "pageup" | "pagedown" => {
                        let Some(page) =
                            form.page_declaration(last, key.key.as_str() == "pagedown")
                        else {
                            return;
                        };
                        page
                    }
                    "home" => 0,
                    _ => last,
                };
                form.scroll.scroll_to_item(next);
                self.variables.as_mut().unwrap().selected = next;
                cx.notify();
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    pub(super) fn variables_view(
        &self,
        form: &Variables,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let locale = self.locale;
        let workflow_input = form.scope == Scope::Input;
        let title = locale.label(if workflow_input {
            Msg::VariableInputTitle
        } else {
            Msg::VariablesTitle
        });
        let empty = locale.label(if workflow_input {
            Msg::VariableInputEmpty
        } else {
            Msg::VariablesEmpty
        });
        let name = locale.label(Msg::VariableName);
        let ty = locale.label(Msg::VariableType);
        let existing = locale.label(Msg::VariablesCurrent);
        let cancel = locale.label(Msg::Cancel);
        let add = locale.label(if workflow_input {
            Msg::VariableInputAdd
        } else {
            Msg::VariableAdd
        });
        let declarations = self
            .document
            .editable()
            .into_iter()
            .flat_map(|draft| draft.document().variables())
            .filter(|variable| variable.scope == form.scope);
        let count = declarations.clone().count();
        let is_empty = count == 0;
        let rows = declarations.enumerate().map(|(i, variable)| {
            let id = variable.id.clone();
            let title = format!("{} · {}", variable.name, type_label(variable.ty));
            let selected = form.selected == i;
            div()
                .id(format!("local-variable-{}", id.as_str()))
                .debug_selector(move || format!("variable-lens-{i}"))
                .role(Role::ListBoxOption)
                .aria_label(format!("{title} · {} · Data Lens", id.as_str()))
                .aria_position_in_set(i)
                .aria_selected(selected)
                .when(selected, |row| {
                    row.aria_active_descendant().bg(rgb(theme.selection))
                })
                .when(!selected, |row| {
                    row.hover(move |style| style.bg(rgb(theme.hover)))
                })
                .cursor_pointer()
                .flex()
                .items_center()
                .flex_none()
                .gap_2()
                .px_2()
                .h(px(44.))
                .border_b_1()
                .border_color(rgb(theme.border))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(title))
                        .child(
                            div()
                                .truncate()
                                .text_color(rgb(theme.muted))
                                .text_size(px(metrics::CAPTION))
                                .child(id.as_str().to_owned()),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(rgb(theme.accent))
                        .child("Data Lens"),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.inspect_variable_row(i, Some(&id), window, cx);
                }))
        });
        let scopes = SCOPES.into_iter().enumerate().map(|(i, scope)| {
            let (id, label) = if scope == Scope::Input {
                ("variable-input", Msg::VariableScopeInput)
            } else {
                ("variable-local", Msg::VariableScopeLocal)
            };
            let label = locale.label(label);
            button(theme, id)
                .debug_selector(move || id.into())
                .track_focus(&form.scopes[i])
                .aria_label(label)
                .aria_toggled(toggled(form.scope == scope))
                .when(form.scope == scope, |item| {
                    item.bg(rgb(theme.selection))
                        .border_color(rgb(theme.accent))
                })
                // The standard button is flex-none. Let both labels share the
                // available width even in a compact Vietnamese dialog.
                .flex_auto()
                .min_w_0()
                .justify_center()
                .text_size(px(metrics::CAPTION))
                .px_1()
                .child(div().min_w_0().truncate().child(label))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.select_variable_scope(scope, window, cx)
                }))
        });
        let types = form.kinds().iter().copied().enumerate().map(|(i, kind)| {
            button(theme, ("variable-type", i))
                .debug_selector(move || format!("variable-type-{i}"))
                .track_focus(&form.types[i])
                .when(i >= INPUT_TYPES.len(), |item| item.tab_stop(false))
                .aria_label(type_label(kind))
                .when(!workflow_input && kind == Scalar::Record, |item| {
                    item.aria_description(locale.label(Msg::Source(
                        "Press Right arrow for List.",
                        "Nhấn phím Phải để đến kiểu List.",
                    )))
                })
                .when(kind == Scalar::List, |item| {
                    item.aria_description(locale.label(Msg::Source(
                        "Press Right arrow for JSON.",
                        "Nhấn phím Phải để đến kiểu JSON.",
                    )))
                })
                .aria_toggled(toggled(form.ty == kind))
                .when(form.ty == kind, |item| {
                    item.bg(rgb(theme.selection))
                        .border_color(rgb(theme.accent))
                })
                .px_2()
                .child(type_label(kind))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(form) = &mut this.variables
                        && !form.name.read(cx).is_composing()
                        && form.kinds().get(i) == Some(&kind)
                    {
                        form.ty = kind;
                        window.focus(&form.types[i], cx);
                        cx.notify();
                    }
                }))
        });
        let type_choices = div().flex().flex_wrap().gap_1().children(types);
        let type_section = if workflow_input {
            div()
                .flex_none()
                .child(ty)
                .child(type_choices)
                .into_any_element()
        } else {
            div()
                .id("variable-types")
                .role(Role::Group)
                .aria_label(ty)
                .aria_description(locale.label(Msg::Source(
                    "Use Left and Right to browse types. Press Enter or Space to choose.",
                    "Dùng phím Trái và Phải để duyệt kiểu. Nhấn Enter hoặc Dấu cách để chọn.",
                )))
                .flex_none()
                .child(
                    div().flex().justify_between().gap_1().child(ty).child(
                        div()
                            .debug_selector(|| "variable-type-navigation".into())
                            .min_w_0()
                            .truncate()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(
                                locale.label(Msg::Source("← / → Browse types", "← / → Duyệt kiểu")),
                            ),
                    ),
                )
                .child(type_choices)
                .into_any_element()
        };
        let dialog = div()
            .id("local-variables")
            .debug_selector(|| "local-variables".into())
            .role(Role::Dialog)
            .aria_label(title)
            .flex()
            .flex_col()
            .gap_1()
            .w(px(440.))
            .max_w_full()
            .max_h_full()
            .p_2()
            .bg(rgb(theme.workspace))
            .border_1()
            .border_color(rgb(theme.control_outline))
            .rounded(px(metrics::DIALOG_RADIUS))
            .shadow_lg()
            .on_key_down(cx.listener(Self::variable_keys))
            .child(
                div()
                    .flex_none()
                    .text_size(px(metrics::HEADING))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(div().flex().flex_none().gap_1().children(scopes))
            .child(div().flex_none().child(name).child(form.name.clone()))
            .child(type_section)
            .when_some(form.error, |dialog, error| {
                dialog.child(
                    div()
                        .id("variable-error")
                        .role(Role::Alert)
                        .aria_label(error)
                        .flex_none()
                        .text_size(px(metrics::CAPTION))
                        .line_height(px(16.))
                        .text_color(rgb(theme.danger))
                        .child(error),
                )
            })
            .child(
                div()
                    .flex_none()
                    .text_size(px(metrics::CAPTION))
                    .line_height(px(16.))
                    .child(if workflow_input {
                        locale.label(Msg::VariableInputHint)
                    } else {
                        existing
                    }),
            )
            .child(
                div()
                    .id("local-variable-list")
                    .role(Role::ListBox)
                    .aria_size_of_set(count)
                    .aria_label(existing)
                    .flex()
                    .flex_col()
                    .track_focus(&form.list)
                    .focus_visible(move |style| theme.focus_ring(style))
                    .min_h_0()
                    .max_h(px(120.))
                    .overflow_y_scroll()
                    .track_scroll(&form.scroll)
                    .bg(rgb(theme.canvas))
                    .border_1()
                    .border_color(rgb(theme.border))
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .children(rows)
                    .when(is_empty, |list| {
                        list.child(div().p_2().text_color(rgb(theme.muted)).child(empty))
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .child(
                        button(theme, "cancel-variable")
                            .debug_selector(|| "cancel-variable".into())
                            .track_focus(&form.cancel)
                            .aria_label(cancel)
                            .px_3()
                            .child(cancel)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_variables(window, cx);
                            })),
                    )
                    .child(
                        button_base(theme, "add-variable")
                            .focus_visible(move |style| theme.primary_focus_ring(style))
                            .debug_selector(|| "add-variable".into())
                            .track_focus(&form.add)
                            .aria_label(add)
                            .px_3()
                            .bg(rgb(PRIMARY))
                            .text_color(rgb(PRIMARY_TEXT))
                            .hover(|style| style.bg(rgb(PRIMARY_HOVER)))
                            .child(add)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_variable(window, cx);
                            })),
                    ),
            );
        div()
            .size_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            // Reserve room for both the input advisory and validation alert
            // before the scrollable declaration list contracts.
            .p_1()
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
mod tests {
    use gpui::{TestAppContext, size};
    use lensweft_editor::{Action, Input, Node};

    use super::*;
    use crate::catalog::Locale;

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn variables_page_uses_real_list_aperture_before_opening_exact_declaration(
        cx: &mut TestAppContext,
    ) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};
        use serde_json::{Value, json};

        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_accessibility_activation();
        let mut wire: Value = serde_json::from_slice(
            &studio.read_with(test, |s, _| s.document.editable().unwrap().workflow_bytes()),
        )
        .unwrap();
        wire["variables"] = json!(
            (0..14)
                .map(|i| json!({
                    "id":format!("page_decl_{i}"), "name":format!("Declaration {i}"),
                    "scope":"local", "type":"Text"
                }))
                .collect::<Vec<_>>()
        );
        let bytes = serde_json::to_vec(&wire).unwrap();
        let state = |s: &Studio| {
            let d = s.document.editable().unwrap();
            (d.workflow_bytes(), d.editor().history_state(), d.is_dirty())
        };
        let settle = |test: &mut gpui::VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, c| {
                    w.simulate_next_frame(c);
                    w.refresh();
                    w.draw(c).clear(c);
                });
            }
        };
        for (locale, width, height, expected) in
            [(Locale::En, 1320., 820., 2), (Locale::Vi, 352., 320., 1)]
        {
            let OpenedWorkflow::Editable(workflow) = decode(&bytes).unwrap() else {
                panic!("SETUP: typed declarations");
            };
            test.simulate_resize(size(px(width), px(height)));
            studio.update_in(test, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.replace_document(
                    super::super::Document::Editable(Box::new(super::super::Draft::new(workflow))),
                    "fixture",
                    w,
                    c,
                );
                s.open_variables(w, c);
            });
            settle(test);
            let before = studio.read_with(test, |s, _| state(s));
            for _ in 0..12 {
                if test.update(|w, c| {
                    studio
                        .read(c)
                        .variables
                        .as_ref()
                        .unwrap()
                        .list
                        .is_focused(w)
                }) {
                    break;
                }
                test.simulate_keystrokes("tab");
            }
            test.update(|w, c| {
                let s = studio.read(c);
                let form = s.variables.as_ref().unwrap();
                let aperture = form.scroll.bounds().size.height;
                let first = form.scroll.bounds_for_item(0).unwrap();
                let second = form.scroll.bounds_for_item(1).unwrap();
                let stride = second.top() - first.top();
                assert!(form.list.is_focused(w));
                assert!(aperture > px(0.) && stride > px(0.));
                println!("VARIABLES_APERTURE {width}x{height} {aperture:?} stride={stride:?}");
                assert_eq!(
                    ((f32::from(aperture) / f32::from(stride)) as usize).max(1),
                    expected
                );
            });
            test.simulate_keystrokes("pagedown");
            settle(test);
            studio.read_with(test, |s, _| {
                assert_eq!(s.variables.as_ref().unwrap().selected, expected);
                assert!(s.binding_lens.is_none());
                assert_eq!(state(s), before);
            });
            test.simulate_keystrokes("enter");
            settle(test);
            test.update(|w, c| {
                let s = studio.read(c);
                assert!(s.binding_lens.is_some());
                let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let needle = format!("Declaration {expected}");
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Dialog"
                        && node["aria"]["label"]
                            .as_str()
                            .is_some_and(|l| l.contains(&needle))
                }));
                assert_eq!(state(s), before);
            });
            test.simulate_keystrokes("escape");
            settle(test);
            test.update(|w, c| {
                let s = studio.read(c);
                let form = s.variables.as_ref().unwrap();
                assert!(form.list.is_focused(w) && s.binding_lens.is_none());
                assert_eq!(form.selected, expected);
            });
            test.simulate_keystrokes("pageup");
            settle(test);
            test.update(|w, c| {
                let s = studio.read(c);
                let form = s.variables.as_ref().unwrap();
                assert!(form.list.is_focused(w) && s.binding_lens.is_none());
                assert_eq!(form.selected, 0);
                assert_eq!(state(s), before);
            });
            test.simulate_keystrokes("escape");
        }
    }

    #[gpui::test]
    fn data_lens_does_not_discard_an_unfinished_name(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        studio.update_in(cx, |s, w, c| s.open_variables(w, c));
        cx.simulate_keystrokes("q a tab tab tab tab tab");
        cx.update(|w, c| {
            let form = studio.read(c).variables.as_ref().unwrap();
            assert!(form.list.is_focused(w));
        });
        cx.simulate_keystrokes("enter");
        cx.update(|w, c| {
            let s = studio.read(c);
            let form = s.variables.as_ref().unwrap();
            assert_eq!(form.name.read(c).value(), "qa");
            assert_eq!(form.error, Some(s.locale.label(Msg::VariableLensName)));
            assert!(form.name.focus_handle(c).is_focused(w));
            assert!(s.binding_lens.is_none());
            assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
        });
    }

    #[gpui::test]
    fn workflow_inputs_are_typed_declarations_and_separate_edits(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(352.), px(320.)));
        studio.update_in(cx, |s, w, c| {
            s.locale = Locale::Vi;
            w.focus(&s.search_trigger, c);
        });
        let open = "ctrl-k v a r i a b l e s enter";
        let before = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        cx.simulate_keystrokes(open);
        cx.simulate_keystrokes("q a tab space alt-i");
        cx.update(|w, c| {
            let form = studio.read(c).variables.as_ref().unwrap();
            assert_eq!((form.scope, form.ty), (Scope::Input, Scalar::Text));
            assert_eq!(
                form.kinds(),
                &[
                    Scalar::Text,
                    Scalar::FilePath,
                    Scalar::DataTable,
                    Scalar::Record
                ]
            );
            assert_eq!(form.name.read(c).value(), "qa");
            assert!(form.name.focus_handle(c).is_focused(w));
        });
        cx.simulate_keystrokes("tab tab space alt-l");
        studio.read_with(cx, |s, _| {
            let form = s.variables.as_ref().unwrap();
            assert_eq!((form.scope, form.ty), (Scope::Local, Scalar::Text));
        });
        cx.simulate_keystrokes("alt-i escape");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.variables.is_none() && s.search_trigger.is_focused(w));
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
        });

        // Reach Input without a mnemonic, reject a duplicate across scopes,
        // then create Text with Enter and FilePath using the Add control.
        cx.simulate_keystrokes(open);
        cx.simulate_keystrokes("shift-tab space r e s u l t enter");
        cx.update(|w, c| {
            let s = studio.read(c);
            let form = s.variables.as_ref().unwrap();
            assert_eq!(form.scope, Scope::Input);
            assert!(form.error.is_some() && form.name.focus_handle(c).is_focused(w));
            assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
        });
        #[cfg(debug_assertions)]
        {
            let dialog = cx.debug_bounds("local-variables").unwrap();
            for id in ["variable-local", "variable-input", "add-variable"] {
                let control = cx.debug_bounds(id).unwrap();
                assert!(
                    control.left() >= dialog.left() && control.right() <= dialog.right(),
                    "{id}: {control:?} exceeds dialog width {dialog:?}"
                );
                assert!(
                    control.bottom() <= dialog.bottom(),
                    "{id}: {control:?} exceeds dialog height {dialog:?}"
                );
            }
        }
        cx.simulate_keystrokes("ctrl-a t e x t enter");
        cx.simulate_keystrokes(open);
        cx.simulate_keystrokes("alt-i p a t h tab tab");
        cx.update(|w, c| {
            let form = studio.read(c).variables.as_ref().unwrap();
            assert_eq!(form.kinds().get(1), Some(&Scalar::FilePath));
            assert!(form.types[1].is_focused(w));
        });
        cx.simulate_keystrokes("space tab tab tab tab tab");
        cx.update(|w, c| {
            let form = studio.read(c).variables.as_ref().unwrap();
            assert_eq!(form.ty, Scalar::FilePath);
            assert!(form.add.is_focused(w));
        });
        cx.simulate_keystrokes("enter");
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.editor().undo_depth(), 2);
            let inputs: Vec<_> = d
                .document()
                .variables()
                .iter()
                .filter(|v| v.scope == Scope::Input)
                .map(|v| (v.name.as_str(), v.ty))
                .collect();
            assert_eq!(inputs, [("text", Scalar::Text), ("path", Scalar::FilePath)]);
        });
        cx.simulate_keystrokes("ctrl-z ctrl-z");
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.editor().undo_depth(), 0);
            assert!(!draft.is_dirty());
        });
    }

    #[gpui::test]
    fn keyboard_add_recovers_a_duplicate_and_returns_to_search(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(352.), px(320.)));
        studio.update_in(cx, |s, w, c| w.focus(&s.search_trigger, c));
        cx.simulate_keystrokes(
            "ctrl-k v a r i a b l e s enter r e s u l t shift-tab shift-tab shift-tab enter",
        );
        cx.update(|w, c| {
            let s = studio.read(c);
            let form = s.variables.as_ref().unwrap();
            assert!(form.error.is_some() && form.name.focus_handle(c).is_focused(w));
            assert_eq!(form.name.read(c).value(), "result");
            assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
        });
        cx.simulate_keystrokes("ctrl-a q a shift-tab shift-tab shift-tab");
        cx.update(|w, c| {
            let form = studio.read(c).variables.as_ref().unwrap();
            assert!(w.last_input_was_keyboard() && form.add.is_focused(w));
            assert_eq!(form.name.read(c).value(), "qa");
        });
        cx.simulate_keystrokes("enter");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.variables.is_none() && s.search_trigger.is_focused(w));
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.editor().undo_depth(), 1);
            assert_eq!(draft.document().variables().last().unwrap().name, "qa");
        });
    }

    #[gpui::test]
    fn local_declarations_shift_tab_restores_list_or_json_and_keeps_existing_transaction(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for (locale, viewport, ty, index) in [
            (Locale::En, size(px(960.), px(640.)), Scalar::List, 4),
            (Locale::Vi, size(px(352.), px(320.)), Scalar::Json, 5),
        ] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(viewport);
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                w.focus(&s.search_trigger, c);
                c.notify();
            });
            cx.run_until_parked();
            let before = studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.document().body().to_vec(),
                    d.document().variables().to_vec(),
                )
            });
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.variables");
            cx.simulate_keystrokes("enter");
            cx.simulate_input("output_value");
            cx.simulate_keystrokes("tab tab tab tab tab shift-tab");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert_eq!(form.ty, Scalar::Text);
                assert!(form.types[3].is_focused(w), "legacy reverse route");
            });
            cx.simulate_keystrokes(if index == 4 {
                "right space tab shift-tab"
            } else {
                "right right space tab shift-tab"
            });
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert_eq!((form.scope, form.ty), (Scope::Local, ty));
                assert!(form.types[index].is_rendered(w) && form.types[index].is_focused(w));
                assert_eq!(form.name.read(c).value(), "output_value");
            });
            if ty == Scalar::List {
                cx.simulate_keystrokes("escape");
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let d = s.document.editable().unwrap();
                    assert!(s.variables.is_none() && s.search_trigger.is_focused(w));
                    assert_eq!(d.workflow_bytes(), before.0);
                    assert_eq!(d.editor().undo_depth(), 0);
                });
            } else {
                cx.simulate_keystrokes("tab tab tab enter");
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let d = s.document.editable().unwrap();
                    assert!(s.variables.is_none() && s.search_trigger.is_focused(w));
                    assert_eq!(d.document().body(), before.1);
                    assert_eq!(d.document().variables().len(), before.2.len() + 1);
                    let declared = d.document().variables().last().unwrap();
                    assert_eq!((declared.scope, declared.ty), (Scope::Local, ty));
                    assert_eq!(declared.name, "output_value");
                    assert_eq!(d.editor().undo_depth(), 1);
                });
                cx.simulate_keystrokes("ctrl-z");
                studio.read_with(cx, |s, _| {
                    let d = s.document.editable().unwrap();
                    assert_eq!(d.document().body(), before.1);
                    assert_eq!(d.document().variables(), before.2);
                    assert_eq!(d.editor().undo_depth(), 0);
                });
            }
        }
    }

    #[gpui::test]
    fn local_json_uses_the_existing_compact_declaration_transaction(cx: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for locale in [Locale::En, Locale::Vi] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(352.), px(320.)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                w.focus(&s.search_trigger, c);
            });
            let (variables, body) = studio.read_with(cx, |s, _| {
                let doc = s.document.editable().unwrap().document();
                (doc.variables().to_vec(), doc.body().to_vec())
            });
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.variables");
            cx.simulate_keystrokes("enter");
            cx.simulate_keystrokes("alt-i");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert_eq!(form.kinds(), &INPUT_TYPES);
                assert!(!form.types[5].is_rendered(w));
            });
            cx.simulate_keystrokes("alt-l j s o n tab tab tab tab right right");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert!(form.types[5].is_rendered(w) && form.types[5].is_focused(w));
                assert_eq!(form.ty, Scalar::Text);
            });
            #[cfg(debug_assertions)]
            {
                let dialog = cx.debug_bounds("local-variables").unwrap();
                for selector in ["variable-type-4", "variable-type-5", "add-variable"] {
                    let bounds = cx.debug_bounds(selector).unwrap();
                    assert!(bounds.right() > bounds.left() && bounds.bottom() > bounds.top());
                    assert!(
                        dialog.contains(&bounds.origin) && dialog.contains(&bounds.bottom_right())
                    );
                }
            }
            cx.simulate_keystrokes("space shift-tab");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert!(form.types[3].is_focused(w));
                assert_eq!(form.ty, Scalar::Json);
            });
            cx.simulate_keystrokes("right right tab");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert!(form.list.is_focused(w));
                assert_eq!(form.ty, Scalar::Json);
            });
            cx.simulate_keystrokes("tab tab enter");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.variables.is_none() && s.search_trigger.is_focused(w));
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.editor().undo_depth(), 1);
                assert_eq!(draft.document().body(), body);
                let declared = draft.document().variables();
                assert_eq!(&declared[..variables.len()], &variables);
                assert_eq!(declared.len(), variables.len() + 1);
                let variable = declared.last().unwrap();
                assert_eq!((variable.scope, variable.ty), (Scope::Local, Scalar::Json));
                assert_eq!(variable.name, "json");
                let OpenedWorkflow::Editable(copy) = decode(&draft.workflow_bytes()).unwrap()
                else {
                    panic!("expected an editable workflow with Local JSON");
                };
                assert_eq!(copy.editor().document().variables(), declared);
            });
            cx.simulate_keystrokes("ctrl-z");
            studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.document().variables(), variables);
                assert_eq!(draft.document().body(), body);
                assert_eq!(draft.editor().undo_depth(), 0);
            });
        }
    }

    #[gpui::test]
    fn local_list_is_discoverable_at_compact_size_and_cancels_in_both_locales(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        for locale in [Locale::En, Locale::Vi] {
            let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(352.), px(320.)));
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                w.focus(&s.search_trigger, c);
            });
            let original =
                studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
            cx.simulate_keystrokes("ctrl-k v a r i a b l e s enter");
            #[cfg(debug_assertions)]
            {
                let dialog = cx.debug_bounds("local-variables").unwrap();
                for selector in [
                    "variable-type-navigation",
                    "variable-type-4",
                    "cancel-variable",
                    "add-variable",
                ] {
                    let row = cx.debug_bounds(selector).unwrap();
                    assert!(
                        dialog.contains(&row.origin) && dialog.contains(&row.bottom_right()),
                        "{selector} clipped: {row:?} versus {dialog:?}"
                    );
                    assert!(row.right() > row.left() && row.bottom() > row.top());
                }
            }
            cx.simulate_keystrokes("p a r t s tab tab tab tab right");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert_eq!(form.kinds(), &LOCAL_TYPES);
                assert_eq!(form.ty, Scalar::Text);
                assert!(form.types[4].is_rendered(w) && form.types[4].is_focused(w));
            });
            cx.simulate_keystrokes("space left right");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert_eq!(form.ty, Scalar::List);
                assert!(form.types[4].is_focused(w));
            });
            cx.simulate_keystrokes("alt-i");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert_eq!((form.scope, form.ty), (Scope::Input, Scalar::Text));
                assert_eq!(form.kinds(), &INPUT_TYPES);
                assert!(form.name.focus_handle(c).is_focused(w));
                assert!(!form.types[4].is_rendered(w));
                assert_eq!(form.name.read(c).value(), "parts");
            });
            cx.simulate_keystrokes("alt-l tab tab tab tab right enter tab tab");
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert_eq!(form.ty, Scalar::List);
                assert!(form.cancel.is_rendered(w) && form.cancel.is_focused(w));
            });
            cx.simulate_keystrokes("enter");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.variables.is_none() && s.search_trigger.is_focused(w));
                let d = s.document.editable().unwrap();
                assert_eq!(d.workflow_bytes(), original);
                assert_eq!(d.editor().undo_depth(), 0);
                assert!(!d.is_dirty());
            });
        }
    }

    #[gpui::test]
    fn declared_local_list_is_the_exact_existing_split_output_and_round_trips(
        cx: &mut TestAppContext,
    ) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(800.), px(600.)));
        let (before_body, before_variables) = studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            (
                d.document().body().to_vec(),
                d.document().variables().to_vec(),
            )
        });
        cx.simulate_keystrokes(
            "ctrl-k v a r i a b l e s enter p a r t s tab tab tab tab right enter tab tab tab enter",
        );
        let list = studio.read_with(cx, |s, _| {
            assert!(s.variables.is_none());
            let d = s.document.editable().unwrap();
            assert_eq!(d.editor().undo_depth(), 1);
            assert_eq!(d.document().body(), before_body);
            let declaration = d.document().variables().last().unwrap();
            assert_eq!(
                (declaration.scope, declaration.ty),
                (Scope::Local, Scalar::List)
            );
            assert_eq!(declaration.name, "parts");
            declaration.id.clone()
        });

        cx.simulate_keystrokes("a s p l i t enter");
        cx.simulate_input("Đơn/007//");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("/");
        cx.simulate_keystrokes("enter");
        studio.read_with(cx, |s, _| {
            let picker = s
                .picker
                .as_ref()
                .expect("Split must refuse an unselected List");
            assert_eq!(picker.error, Some(Locale::En.label(Msg::SelectList)));
            assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 1);
        });
        // This is the first existing List choice, not the create-local option.
        cx.simulate_keystrokes("space tab tab enter");
        let (saved, wire) = studio.read_with(cx, |s, _| {
            assert!(s.picker.is_none());
            let d = s.document.editable().unwrap();
            assert_eq!(d.editor().undo_depth(), 2);
            assert_eq!(d.document().variables().len(), before_variables.len() + 1);
            let Some(Node::Action {
                action: step @ Action::Catalog(action),
                ..
            }) = d.selected_node()
            else {
                panic!("expected the inserted Split")
            };
            assert_eq!((step.id(), step.version()), ("text.split", 1));
            assert_eq!(
                action.bindings().inputs["text"],
                Input::Text("Đơn/007//".into())
            );
            assert_eq!(
                action.bindings().inputs["delimiter"],
                Input::Text("/".into())
            );
            assert_eq!(action.bindings().outputs["parts"], list);
            (d.document().clone(), d.workflow_bytes())
        });
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("local-list.lwflow");
        cx.simulate_keystrokes("ctrl-shift-s");
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| Some(path.clone()));
        cx.run_until_parked();
        assert_eq!(std::fs::read(&path).unwrap(), wire);
        studio.read_with(cx, |s, _| {
            assert!(!s.document.editable().unwrap().is_dirty())
        });

        cx.simulate_keystrokes("ctrl-z");
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.editor().undo_depth(), 1);
            assert_eq!(d.document().body(), before_body);
            assert!(d.document().variables().iter().any(|v| v.id == list));
        });
        cx.simulate_keystrokes("ctrl-z");
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.editor().undo_depth(), 0);
            assert_eq!(d.document().variables(), before_variables);
        });

        cx.simulate_keystrokes("ctrl-o");
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
        cx.run_until_parked();
        assert!(
            cx.has_pending_prompt(),
            "Undo after saving leaves a dirty draft"
        );
        cx.simulate_prompt_answer("Discard");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.document(), &saved);
            assert_eq!(d.workflow_bytes(), wire);
            assert_eq!(d.editor().undo_depth(), 0);
            assert!(!d.is_dirty());
        });
        assert_eq!(std::fs::read(path).unwrap(), wire);
    }

    #[gpui::test]
    fn local_variables_keyboard_output_and_undo(cx: &mut TestAppContext) {
        cx.update(|cx| {
            super::super::bind_keys(cx);
            crate::input::bind_keys(cx);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(352.), px(320.)));
        studio.update_in(cx, |studio, window, cx| {
            studio.locale = Locale::Vi;
            window.focus(&studio.search_trigger, cx);
        });
        cx.simulate_keystrokes("ctrl-k v a r i a b l e s enter");
        cx.simulate_keystrokes("enter");
        studio.read_with(cx, |studio, _| {
            assert_eq!(
                studio.variables.as_ref().unwrap().error,
                Some("Nhập tên biến.")
            );
            assert!(!studio.document.editable().unwrap().is_dirty());
        });
        cx.simulate_keystrokes("r e s u l t enter");
        studio.read_with(cx, |studio, _| {
            assert_eq!(
                studio.variables.as_ref().unwrap().error,
                Some("Dùng tên duy nhất và không chứa ký tự điều khiển.")
            );
            assert_eq!(studio.document.editable().unwrap().editor().undo_depth(), 0);
        });
        #[cfg(debug_assertions)]
        {
            let dialog = cx.debug_bounds("local-variables").unwrap();
            assert!(dialog.left() >= px(0.) && dialog.right() <= px(352.));
            assert!(dialog.top() >= px(0.) && dialog.bottom() <= px(320.));
            for id in ["cancel-variable", "add-variable"] {
                let button = cx.debug_bounds(id).unwrap();
                assert!(button.left() >= dialog.left() && button.right() <= dialog.right());
                assert!(button.bottom() <= dialog.bottom());
            }
        }
        // Backward traversal now passes the Input and Local scope buttons.
        cx.simulate_keystrokes("shift-tab shift-tab shift-tab");
        cx.update(|window, cx| {
            assert!(
                studio
                    .read(cx)
                    .variables
                    .as_ref()
                    .unwrap()
                    .add
                    .is_focused(window)
            );
        });
        cx.simulate_keystrokes("tab escape");
        cx.update(|window, cx| {
            let studio = studio.read(cx);
            assert!(studio.variables.is_none() && studio.search_trigger.is_focused(window));
            assert!(!studio.document.editable().unwrap().is_dirty());
            let workspace_focus = studio.focus.clone();
            window.focus(&workspace_focus, cx);
        });
        cx.simulate_resize(size(px(640.), px(430.)));

        for (type_keys, ty, picker_keys, output) in [
            (
                Some("tab space"),
                Scalar::Boolean,
                "a e x i s t s enter x tab",
                "exists",
            ),
            (None, Scalar::Text, "a r e a d enter x tab tab", "text"),
            (
                Some("tab tab tab space"),
                Scalar::DataTable,
                "a c s v enter x tab tab tab",
                "table",
            ),
        ] {
            studio.update_in(cx, |studio, window, cx| studio.open_variables(window, cx));
            cx.simulate_keystrokes("q a");
            if let Some(keys) = type_keys {
                cx.simulate_keystrokes(keys);
                let remaining = if ty == Scalar::Boolean {
                    "tab tab tab tab tab tab"
                } else {
                    "tab tab tab tab"
                };
                cx.simulate_keystrokes(remaining);
            }
            cx.update(|w, c| {
                let form = studio.read(c).variables.as_ref().unwrap();
                assert_eq!(form.ty, ty);
                assert!(if type_keys.is_some() {
                    form.add.is_focused(w)
                } else {
                    form.name.focus_handle(c).is_focused(w)
                });
            });
            cx.simulate_keystrokes("enter");
            let id = studio.read_with(cx, |studio, _| {
                assert!(studio.variables.is_none());
                let draft = studio.document.editable().unwrap();
                assert_eq!(draft.editor().undo_depth(), 1);
                let variable = draft.document().variables().last().unwrap();
                assert_eq!(
                    (&*variable.name, variable.scope, variable.ty),
                    ("qa", Scope::Local, ty)
                );
                variable.id.clone()
            });

            // The first matching variable comes from the sample. Select the new one by ID.
            cx.simulate_keystrokes(picker_keys);
            cx.simulate_keystrokes("space space tab tab enter");
            studio.read_with(cx, |studio, _| {
                let draft = studio.document.editable().unwrap();
                assert_eq!(draft.editor().undo_depth(), 2);
                let Some(Node::Action {
                    action: Action::Catalog(action),
                    ..
                }) = draft.selected_node()
                else {
                    panic!("expected the inserted file action");
                };
                assert_eq!(action.bindings().outputs[output], id);

                // Round-trip the binding without changing the active draft's save point.
                use lensweft_editor::workflow::{OpenedWorkflow, decode};
                let OpenedWorkflow::Editable(mut copy) = decode(&draft.workflow_bytes()).unwrap()
                else {
                    panic!("expected an editable local binding");
                };
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("local.lwflow");
                copy.save_as(&path).unwrap();
                let reopened = crate::model::Document::open(path).unwrap();
                assert_eq!(reopened.editable().unwrap().document(), draft.document());
            });
            cx.simulate_keystrokes("ctrl-z");
            studio.read_with(cx, |studio, _| {
                let draft = studio.document.editable().unwrap();
                assert_eq!(draft.editor().undo_depth(), 1);
                assert!(
                    draft
                        .document()
                        .variables()
                        .iter()
                        .any(|variable| variable.id == id)
                );
            });
            cx.simulate_keystrokes("ctrl-z");
            studio.read_with(cx, |studio, _| {
                let draft = studio.document.editable().unwrap();
                assert_eq!(draft.editor().undo_depth(), 0);
                assert!(!draft.is_dirty());
                assert!(
                    !draft
                        .document()
                        .variables()
                        .iter()
                        .any(|variable| variable.id == id)
                );
            });
        }
    }
}
