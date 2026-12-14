use gpui::{
    Context, Entity, FocusHandle, Focusable, FontWeight, KeyDownEvent, Modifiers, MouseButton,
    Role, ScrollHandle, Window, div, prelude::*, px, rgb,
};
use lensweft_editor::{EditError, Id, Scalar, Scope};

use super::{Studio, button, button_base, toggled};
use crate::{
    input::TextInput,
    style::{PRIMARY, PRIMARY_HOVER, PRIMARY_TEXT, Theme, metrics},
};

const TYPES: [Scalar; 3] = [Scalar::Boolean, Scalar::Text, Scalar::DataTable];

fn type_label(ty: Scalar) -> &'static str {
    match ty {
        Scalar::Boolean => "Boolean",
        Scalar::Text => "Text",
        Scalar::DataTable => "DataTable",
        Scalar::FilePath => "FilePath",
    }
}

pub(super) struct Variables {
    workflow: Id,
    revision: u64,
    restore: FocusHandle,
    name: Entity<TextInput>,
    ty: Scalar,
    types: [FocusHandle; TYPES.len()],
    list: FocusHandle,
    scroll: ScrollHandle,
    cancel: FocusHandle,
    add: FocusHandle,
    error: Option<&'static str>,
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
        let label = self.locale.label(["Variable name", "Tên biến"]);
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
            ty: Scalar::Text,
            types: std::array::from_fn(|_| cx.focus_handle()),
            list: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
            cancel: cx.focus_handle(),
            add: cx.focus_handle(),
            error: None,
        });
        cx.notify();
    }

    fn close_variables(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let result = self
            .document
            .editable_mut()
            .ok_or(EditError::WrongWorkflow)
            .and_then(|draft| {
                draft.add_local_variable(form.workflow.clone(), form.revision, name, form.ty)
            });
        let locale = self.locale;
        let labels = match result {
            Ok(()) => {
                self.set_status(
                    locale.label([
                        "Added local variable · Ctrl+Z to undo",
                        "Đã thêm biến cục bộ · Ctrl+Z để hoàn tác",
                    ]),
                    false,
                );
                self.close_variables(window, cx);
                return;
            }
            Err(EditError::InvalidVariableName) if name.trim().is_empty() => {
                ["Enter a variable name.", "Nhập tên biến."]
            }
            Err(EditError::InvalidVariableName) => [
                "Use a unique name without control characters.",
                "Dùng tên duy nhất và không chứa ký tự điều khiển.",
            ],
            Err(EditError::WrongWorkflow | EditError::StaleRevision { .. }) => [
                "The workflow changed. Close and reopen Local Variables.",
                "Workflow đã thay đổi. Đóng và mở lại Biến cục bộ.",
            ],
            Err(_) => [
                "The editor could not add the variable.",
                "Trình chỉnh sửa không thể thêm biến.",
            ],
        };
        form.error = Some(locale.label(labels));
        window.focus(&form.name.focus_handle(cx), cx);
        cx.notify();
    }

    fn variable_keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.variables else { return };
        if form.name.read(cx).is_composing() {
            return;
        }
        let key = &event.keystroke;
        let name = form.name.focus_handle(cx);
        let [boolean, text, table] = &form.types;
        let controls = [
            &name,
            boolean,
            text,
            table,
            &form.list,
            &form.cancel,
            &form.add,
        ];
        let index = controls
            .iter()
            .position(|handle| handle.is_focused(window))
            .unwrap_or(0);
        match (key.key.as_str(), key.modifiers) {
            ("tab", modifiers)
                if modifiers == Modifiers::default() || modifiers == Modifiers::shift() =>
            {
                let step = if modifiers.shift {
                    controls.len() - 1
                } else {
                    1
                };
                window.focus(controls[(index + step) % controls.len()], cx);
            }
            ("escape", modifiers) if modifiers == Modifiers::default() => {
                self.close_variables(window, cx)
            }
            ("enter", modifiers) if index == 0 && modifiers == Modifiers::default() => {
                self.add_variable(window, cx)
            }
            ("enter" | "space", modifiers) if modifiers == Modifiers::default() => match index {
                1..=3 => {
                    self.variables.as_mut().unwrap().ty = TYPES[index - 1];
                    cx.notify();
                }
                _ if form.cancel.is_focused(window) => self.close_variables(window, cx),
                _ if form.add.is_focused(window) => self.add_variable(window, cx),
                _ => return,
            },
            ("up" | "down" | "pageup" | "pagedown" | "home" | "end", modifiers)
                if form.list.is_focused(window) && modifiers == Modifiers::default() =>
            {
                let height = form.scroll.bounds().size.height;
                let limit = form.scroll.max_offset().y;
                let offset = form.scroll.offset().y;
                let next = match key.key.as_str() {
                    "up" => offset + px(40.),
                    "down" => offset - px(40.),
                    "pageup" => offset + height,
                    "pagedown" => offset - height,
                    "home" => px(0.),
                    _ => -limit,
                };
                form.scroll
                    .set_offset(gpui::point(px(0.), next.clamp(-limit, px(0.))));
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
        let title = locale.label(["Local Variables", "Biến cục bộ"]);
        let name = locale.label(["Variable name", "Tên biến"]);
        let ty = locale.label(["Type", "Kiểu dữ liệu"]);
        let existing = locale.label(["Current variables", "Biến hiện có"]);
        let cancel = locale.label(["Cancel", "Hủy"]);
        let add = locale.label(["Add variable", "Thêm biến"]);
        let locals = self
            .document
            .editable()
            .into_iter()
            .flat_map(|draft| draft.document().variables())
            .filter(|variable| variable.scope == Scope::Local);
        let mut rows = locals
            .map(|variable| {
                let id = variable.id.as_str();
                let label = format!("{} · {} · {id}", variable.name, type_label(variable.ty));
                div()
                    .id(format!("local-variable-{id}"))
                    .role(Role::ListItem)
                    .aria_label(label)
                    .flex_none()
                    .px_2()
                    .py_1()
                    .border_b_1()
                    .border_color(rgb(theme.border))
                    .child(div().child(format!("{} · {}", variable.name, type_label(variable.ty))))
                    .child(
                        div()
                            .text_color(rgb(theme.muted))
                            .text_size(px(metrics::CAPTION))
                            .child(id.to_owned()),
                    )
            })
            .peekable();
        let is_empty = rows.peek().is_none();
        let dialog = div()
            .id("local-variables")
            .debug_selector(|| "local-variables".into())
            .role(Role::Dialog)
            .aria_label(title)
            .flex()
            .flex_col()
            .gap_2()
            .w(px(440.))
            .max_w_full()
            .max_h_full()
            .p_3()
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
            .child(div().flex_none().child(name).child(form.name.clone()))
            .child(
                div()
                    .flex_none()
                    .child(ty)
                    .child(div().flex().flex_wrap().gap_1().children(
                        TYPES.into_iter().enumerate().map(|(i, kind)| {
                            button(theme, ("variable-type", i))
                                .track_focus(&form.types[i])
                                .aria_label(type_label(kind))
                                .aria_toggled(toggled(form.ty == kind))
                                .when(form.ty == kind, |item| {
                                    item.bg(rgb(theme.selection))
                                        .border_color(rgb(theme.accent))
                                })
                                .px_2()
                                .child(type_label(kind))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if let Some(form) = &mut this.variables {
                                        form.ty = kind;
                                        window.focus(&form.types[i], cx);
                                        cx.notify();
                                    }
                                }))
                        }),
                    )),
            )
            .when_some(form.error, |dialog, error| {
                dialog.child(
                    div()
                        .id("variable-error")
                        .role(Role::Alert)
                        .aria_label(error)
                        .flex_none()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.danger))
                        .child(error),
                )
            })
            .child(div().flex_none().child(existing))
            .child(
                div()
                    .id("local-variable-list")
                    .role(Role::List)
                    .aria_label(existing)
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
                        list.child(
                            div()
                                .p_2()
                                .text_color(rgb(theme.muted))
                                .child(locale.label(["No local variables", "Chưa có biến cục bộ"])),
                        )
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
mod tests {
    use gpui::{TestAppContext, size};
    use lensweft_editor::{Action, Node};

    use super::*;
    use crate::catalog::Locale;

    #[gpui::test]
    fn keyboard_add_recovers_a_duplicate_and_returns_to_search(cx: &mut TestAppContext) {
        cx.update(|app| {
            super::super::bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(352.), px(320.)));
        studio.update_in(cx, |s, w, c| w.focus(&s.search_trigger, c));
        cx.simulate_keystrokes("ctrl-k v a r i a b l e s enter r e s u l t shift-tab enter");
        cx.update(|w, c| {
            let s = studio.read(c);
            let form = s.variables.as_ref().unwrap();
            assert!(form.error.is_some() && form.name.focus_handle(c).is_focused(w));
            assert_eq!(form.name.read(c).value(), "result");
            assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
        });
        cx.simulate_keystrokes("ctrl-a q a shift-tab");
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
        cx.simulate_keystrokes("shift-tab");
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
                    "tab tab tab tab tab"
                } else {
                    "tab tab tab"
                };
                cx.simulate_keystrokes(remaining);
            }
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
