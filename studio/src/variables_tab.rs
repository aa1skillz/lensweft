//! The Variables tab of the right panel: the authored declarations beside the
//! canvas. Rows open the existing Variables manager at the exact declaration.
//! Nothing here edits, reads a run or shows a value.
use super::*;
use lensweft_editor::{Scope, Variable};
use std::collections::HashSet;

/// A long contract stays bounded; the manager pages through all of it.
const ROWS: usize = 60;

/// The step whose Properties the tab stands in for. Any other selection shows
/// that step's Properties again, so an edit can never happen out of sight.
#[derive(PartialEq)]
pub(super) struct VariablesTab {
    session: *const (),
    selected: Option<Id>,
    additional: HashSet<Id>,
}

pub(super) struct RightTabs {
    open: Option<VariablesTab>,
    tabs: [FocusHandle; 2],
}

impl RightTabs {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            open: None,
            tabs: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
        }
    }
}

impl Studio {
    fn variables_tab_target(&self) -> Option<VariablesTab> {
        let draft = self.document.editable()?;
        Some(VariablesTab {
            session: Rc::as_ptr(&self.document_session),
            selected: draft.selected.clone(),
            additional: draft.additional_steps.clone(),
        })
    }

    /// Properties returns as soon as its content is needed: another selection,
    /// an open field or a Data Lens beside its field.
    pub(super) fn variables_tab_open(&self) -> bool {
        self.right_tabs.open.is_some()
            && self.right_tabs.open == self.variables_tab_target()
            && self.property.is_none()
            && self.binding_lens.is_none()
    }

    /// A command that focuses a field asks for Properties, whatever tab shows.
    pub(super) fn reconcile_right_tabs(&mut self, window: &Window) {
        if self.right_tabs.open.is_none() {
            return;
        }
        let wanted = self.file_focus.iter().any(|field| field.is_focused(window))
            || [
                &self.message_focus,
                &self.condition_focus,
                &self.typed_json_focus,
            ]
            .into_iter()
            .any(|field| field.is_focused(window));
        if wanted || !self.variables_tab_open() {
            self.right_tabs.open = None;
        }
    }

    /// For a command about to focus a field that Properties must render first.
    pub(super) fn show_properties_tab(&mut self) {
        self.right_tabs.open = None;
    }

    /// The state left by opening the tab beside `step` before a dialog.
    #[cfg(all(test, debug_assertions, target_os = "linux"))]
    pub(super) fn leave_variables_tab_on(&mut self, step: &Id) {
        self.right_tabs.open = self.variables_tab_target().map(|tab| VariablesTab {
            selected: Some(step.clone()),
            ..tab
        });
    }

    pub(super) fn variables_tab_focus(&self) -> &FocusHandle {
        &self.right_tabs.tabs[1]
    }

    pub(super) fn choose_right_tab(
        &mut self,
        variables: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) || !self.show_panel(Panel::Properties, window) {
            return;
        }
        self.right_tabs.open = if variables {
            self.variables_tab_target()
        } else {
            None
        };
        window.focus(&self.right_tabs.tabs[usize::from(variables)], cx);
        cx.notify();
    }

    pub(super) fn right_panel_tabs(&self, theme: Theme, cx: &Context<Self>) -> AnyElement {
        let open = self.variables_tab_open();
        let tab = |label: &'static str, variables: bool| {
            let active = open == variables;
            button(theme, ("right-tab", usize::from(variables)))
                .debug_selector(move || {
                    if variables {
                        "right-tab-variables".into()
                    } else {
                        "right-tab-properties".into()
                    }
                })
                .track_focus(&self.right_tabs.tabs[usize::from(variables)])
                .role(Role::Tab)
                .aria_label(label)
                .aria_selected(active)
                .relative()
                .h_full()
                .px_2()
                .text_color(rgb(if active { theme.accent } else { theme.muted }))
                .when(active, |tab| tab.child(run_rows::tab_mark(theme)))
                .child(label)
                .key_context("ActivateChoice")
                .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                    s.choose_right_tab(variables, w, c);
                }))
                .on_click(cx.listener(move |s, _, w, c| s.choose_right_tab(variables, w, c)))
        };
        div()
            .id("right-tabs")
            .role(Role::TabList)
            .h_full()
            .flex()
            .ml(px(-8.))
            .child(tab(self.locale.label(Msg::Properties), false))
            .child(tab(
                self.locale.label(Msg::Source("Variables", "Biến")),
                true,
            ))
            .into_any_element()
    }

    fn open_declaration(
        &mut self,
        pin: &DraftPin,
        id: &Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if pin.matches(self) && !self.blocked(cx) && self.variables_tab_open() {
            self.open_variables_at(id, window, cx);
        }
    }

    pub(super) fn variables_tab(
        &self,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let locale = self.locale;
        let all = draft.document().variables();
        let pin = Rc::new(DraftPin::for_draft(&self.document_session, draft));
        let section = |scope: Scope, title: Msg| {
            let rows: Vec<_> = all.iter().filter(|row| row.scope == scope).collect();
            let heading = format!("{} ({})", locale.label(title), locale.quantity(rows.len()));
            let more = rows.len().saturating_sub(ROWS);
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(
                    run_rows::heading(theme, heading.clone(), None)
                        .id(("variables-tab-scope", scope as usize))
                        .role(Role::Heading)
                        .aria_level(3)
                        .aria_label(heading),
                )
                .when(rows.is_empty(), |list| {
                    list.child(run_rows::note(
                        theme,
                        locale.label(Msg::Source("None declared", "Chưa khai báo")),
                    ))
                })
                .children(
                    rows.into_iter()
                        .take(ROWS)
                        .map(|row| self.declaration_row(row, &pin, theme, cx)),
                )
                .when(more > 0, |list| {
                    list.child(
                        div()
                            .py_1()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(format!(
                                "{}: {}",
                                locale
                                    .label(Msg::Source("Additional declarations", "Khai báo khác")),
                                locale.quantity(more)
                            )),
                    )
                })
        };
        let manage = locale.label(Msg::Source("Manage variables", "Quản lý biến"));
        div()
            .id("variables-tab")
            .debug_selector(|| "variables-tab".into())
            .role(Role::TabPanel)
            .aria_label(locale.label(Msg::Source("Variables", "Biến")))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .child(section(
                Scope::Input,
                Msg::Source("Workflow inputs", "Đầu vào quy trình"),
            ))
            .child(section(
                Scope::Local,
                Msg::Source("Local variables", "Biến cục bộ"),
            ))
            .child(section(
                Scope::Output,
                Msg::Source("Declared outputs", "Đầu ra khai báo"),
            ))
            .child(
                div().flex().child(
                    button(theme, "variables-tab-manage")
                        .debug_selector(|| "variables-tab-manage".into())
                        .aria_label(manage)
                        .px_2()
                        .border_1()
                        .border_color(rgb(theme.border))
                        .child(Icon::Variable.glyph(theme.muted))
                        .child(manage)
                        .on_click(cx.listener(|s, _, w, c| {
                            if s.variables_tab_open() && !s.blocked(c) {
                                s.open_variables(w, c);
                            }
                        })),
                ),
            )
    }

    fn declaration_row(
        &self,
        variable: &Variable,
        pin: &Rc<DraftPin>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let kind = variables::type_label(variable.ty);
        let id = variable.id.clone();
        let name = if variable.name == id.as_str() {
            format!("{} · {kind}", variable.name)
        } else {
            format!("{} · {} · {kind}", variable.name, id.as_str())
        };
        let selector = format!("variables-tab-row-{}", id.as_str());
        let face = |row: Stateful<Div>| {
            row.flex()
                .items_center()
                .gap_2()
                .w_full()
                .min_w_0()
                .px_1()
                .h(px(self.row_height()))
                .aria_label(name.clone())
                .tooltip(commands::tip(theme, &name))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(variable.name.clone()),
                )
                .child(run_rows::badge(theme, kind, theme.muted))
        };
        // The manager declares inputs and locals. Outputs are read only.
        if variable.scope == Scope::Output {
            return face(div().id(selector.clone()).debug_selector(move || selector))
                .role(Role::Label)
                .into_any_element();
        }
        let pin = pin.clone();
        face(button(theme, selector.clone()).debug_selector(move || selector))
            .on_click(cx.listener(move |s, _, w, c| s.open_declaration(&pin, &id, w, c)))
            .into_any_element()
    }
}

#[cfg(all(test, debug_assertions, target_os = "linux"))]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_editor::{EditorSession, Scalar, WorkflowDocument, workflow::WorkflowDraft};

    fn fixture() -> Draft {
        let id = |s: &str| Id::new(s).unwrap();
        let variable = |s: &str, name: &str, ty, scope| Variable {
            id: id(s),
            name: name.into(),
            ty,
            scope,
        };
        let log = |s: &str| Node::Action {
            id: id(s),
            action: Action::Log {
                message: "synthetic".into(),
            },
        };
        let document = WorkflowDocument::with_variables(
            id("tabs"),
            1,
            vec![log("one"), log("two")],
            vec![
                variable("raw", "RawCode", Scalar::Text, Scope::Input),
                variable("trimmed", "TrimmedCode", Scalar::Text, Scope::Local),
                variable("order", "OrderCode", Scalar::Text, Scope::Local),
                variable("answer", "Answer", Scalar::Text, Scope::Output),
            ],
        )
        .unwrap();
        Draft::new(WorkflowDraft::new("Tabs", EditorSession::new(document)))
    }

    fn settle(cx: &mut VisualTestContext) {
        for _ in 0..2 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        }
        cx.run_until_parked();
    }

    fn press(cx: &mut VisualTestContext, key: &'static str) {
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        settle(cx);
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let at = cx.debug_bounds(selector).expect(selector).center();
        cx.simulate_click(at, Default::default());
        settle(cx);
    }

    fn mount(
        cx: &mut TestAppContext,
        locale: Locale,
        (width, height): (f32, f32),
    ) -> (Entity<Studio>, &mut VisualTestContext) {
        cx.update(|app| {
            crate::ui::init_studio_kit(app);
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(width), px(height)));
        cx.simulate_accessibility_activation();
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.replace_document(Document::Editable(Box::new(fixture())), "fixture", w, c);
            w.activate_window();
            s.document.editable_mut().unwrap().selected = Some(Id::new("one").unwrap());
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, c);
            }
            c.notify();
        });
        settle(cx);
        (studio, cx)
    }

    #[gpui::test]
    fn variables_tab_opens_the_exact_declaration_and_returns(cx: &mut TestAppContext) {
        for (locale, viewport) in [(Locale::En, (1440., 900.)), (Locale::Vi, (640., 480.))] {
            let (studio, cx) = mount(cx, locale, viewport);
            let state = |cx: &mut VisualTestContext| {
                studio.read_with(cx, |s, _| {
                    let draft = s.document.editable().unwrap();
                    (draft.workflow_bytes(), draft.editor().history_state())
                })
            };
            let before = state(cx);
            click(cx, "right-tab-variables");
            assert!(cx.debug_bounds("variables-tab").is_some());
            assert!(cx.debug_bounds("properties-scroll").is_none());
            click(cx, "variables-tab-row-order");
            let (scope, picked) = studio.read_with(cx, |s, _| s.variables_selection().unwrap());
            assert!(scope == Scope::Local && picked == "order");
            press(cx, "escape");
            assert!(studio.read_with(cx, |s, _| s.variables.is_none() && s.variables_tab_open()));
            click(cx, "variables-tab-row-answer"); // Outputs are read only.
            assert!(studio.read_with(cx, |s, _| s.variables.is_none()));
            click(cx, "right-tab-properties");
            assert!(cx.debug_bounds("properties-scroll").is_some());
            assert_eq!(state(cx), before);
        }
    }

    #[gpui::test]
    fn right_tabs_work_from_the_keyboard_and_yield_to_properties(cx: &mut TestAppContext) {
        let (studio, cx) = mount(cx, Locale::En, (1440., 900.));
        cx.update(|w, c| w.focus(&studio.read(c).variables_tab_focus().clone(), c));
        settle(cx);
        press(cx, "enter");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.variables_tab_open() && s.variables_tab_focus().is_focused(w));
        });
        // Another step always shows its own Properties.
        studio.update(cx, |s, c| {
            s.document.editable_mut().unwrap().selected = Some(Id::new("two").unwrap());
            c.notify();
        });
        settle(cx);
        assert!(cx.debug_bounds("properties-scroll").is_some());
        // So does a command that focuses the step's field.
        click(cx, "right-tab-variables");
        cx.update(|w, c| w.focus(&studio.read(c).message_focus.clone(), c));
        settle(cx);
        assert!(cx.debug_bounds("properties-scroll").is_some());
        cx.update(|w, c| assert!(studio.read(c).message_focus.is_focused(w)));
    }

    #[gpui::test]
    fn canvas_keys_never_reach_the_step_from_the_variables_tab(cx: &mut TestAppContext) {
        let (studio, cx) = mount(cx, Locale::En, (1440., 900.));
        let state = |cx: &mut VisualTestContext| {
            studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                (draft.workflow_bytes(), draft.editor().history_state())
            })
        };
        let before = state(cx);
        click(cx, "right-tab-variables");
        for _ in 0..4 {
            for key in ["delete", "alt-down", "a"] {
                press(cx, key);
            }
            press(cx, "tab"); // The tab itself, then each declaration row.
        }
        assert_eq!(state(cx), before);
        assert!(studio.read_with(cx, |s, _| s.picker.is_none() && s.variables_tab_open()));
    }

    #[gpui::test]
    fn canvas_keys_never_reach_the_step_from_either_tab_beside_properties(cx: &mut TestAppContext) {
        for (locale, viewport) in [(Locale::En, (1440., 900.)), (Locale::Vi, (640., 480.))] {
            for also in [&[][..], &["two"][..]] {
                let (studio, cx) = mount(cx, locale, viewport);
                studio.update(cx, |s, c| {
                    s.document.editable_mut().unwrap().additional_steps =
                        also.iter().map(|id| Id::new(id).unwrap()).collect();
                    c.notify();
                });
                settle(cx);
                let state = |cx: &mut VisualTestContext| {
                    studio.read_with(cx, |s, _| {
                        let draft = s.document.editable().unwrap();
                        (draft.workflow_bytes(), draft.editor().history_state())
                    })
                };
                let before = state(cx);
                for tab in 0..3 {
                    for key in ["delete", "alt-down", "alt-up", "a", "ctrl-d"] {
                        let focus = studio.read_with(cx, |s, _| match tab {
                            2 => s.properties_trigger.clone(),
                            _ => s.right_tabs.tabs[tab].clone(),
                        });
                        cx.update(|w, c| w.focus(&focus, c));
                        settle(cx);
                        cx.update(|w, c| {
                            assert!(focus.is_focused(w) && focus.is_rendered(w));
                            assert!(!studio.read(c).variables_tab_open());
                        });
                        press(cx, key);
                        assert!(state(cx) == before, "tab {tab}: {key} edited the step");
                        assert!(
                            studio.read_with(cx, |s, _| s.picker.is_none()),
                            "tab {tab}: {key} opened a picker"
                        );
                    }
                }
                // Navigation still works from the same place.
                let focus = studio.read_with(cx, |s, _| s.right_tabs.tabs[0].clone());
                cx.update(|w, c| w.focus(&focus, c));
                settle(cx);
                press(cx, "alt-o");
                assert!(studio.read_with(cx, |s, _| s.outline));
                assert!(state(cx) == before);
            }
        }
    }

    #[gpui::test]
    fn undo_and_canvas_delete_keep_working_around_the_right_tabs(cx: &mut TestAppContext) {
        for (locale, viewport) in [(Locale::En, (1440., 900.)), (Locale::Vi, (640., 480.))] {
            let (studio, cx) = mount(cx, locale, viewport);
            let steps = |cx: &mut VisualTestContext| {
                studio.read_with(cx, |s, _| {
                    let draft = s.document.editable().unwrap();
                    (draft.document().body().len(), draft.editor().undo_depth())
                })
            };
            assert_eq!(steps(cx), (2, 0));
            // Delete still edits the selected step from the canvas itself.
            cx.update(|w, c| w.focus(&studio.read(c).focus.clone(), c));
            settle(cx);
            press(cx, "delete");
            assert_eq!(steps(cx), (1, 1));
            // Undo is a workflow command, so it also works from a panel tab.
            let tab = studio.read_with(cx, |s, _| s.right_tabs.tabs[0].clone());
            cx.update(|w, c| w.focus(&tab, c));
            settle(cx);
            press(cx, "ctrl-z");
            assert_eq!(steps(cx), (2, 0));
        }
    }

    #[gpui::test]
    fn properties_opens_closes_and_returns_focus_from_the_keyboard(cx: &mut TestAppContext) {
        for (locale, viewport) in [(Locale::En, (640., 480.)), (Locale::Vi, (640., 480.))] {
            let (studio, cx) = mount(cx, locale, viewport);
            click(cx, "right-tab-variables");
            let tab = studio.read_with(cx, |s, _| s.right_tabs.tabs[0].clone());
            cx.update(|w, c| w.focus(&tab, c));
            settle(cx);
            press(cx, "enter");
            cx.update(|w, c| {
                assert!(!studio.read(c).variables_tab_open() && tab.is_focused(w));
            });
            press(cx, "tab"); // Variables, then the collapse button.
            press(cx, "tab");
            cx.update(|w, c| assert!(studio.read(c).properties_trigger.is_focused(w)));
            press(cx, "enter");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(!s.show_panel(Panel::Properties, w));
                assert!(s.properties_trigger.is_focused(w) && s.properties_trigger.is_rendered(w));
            });
            press(cx, "enter");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.show_panel(Panel::Properties, w));
                assert!(s.message_focus.is_focused(w) && s.message_focus.is_rendered(w));
            });
        }
    }

    #[gpui::test]
    fn variables_tab_opens_beside_a_shared_selection(cx: &mut TestAppContext) {
        let (studio, cx) = mount(cx, Locale::En, (1440., 900.));
        let select = |cx: &mut VisualTestContext, also: &[&str]| {
            let also = also.iter().map(|id| Id::new(id).unwrap()).collect();
            studio.update(cx, |s, c| {
                s.document.editable_mut().unwrap().additional_steps = also;
                c.notify();
            });
            settle(cx);
        };
        select(cx, &["two"]);
        click(cx, "right-tab-variables");
        assert!(cx.debug_bounds("variables-tab").is_some());
        // Any change of selection shows Properties again.
        select(cx, &[]);
        assert!(cx.debug_bounds("variables-tab").is_none());
    }

    #[gpui::test]
    fn closing_and_opening_the_panel_keeps_the_variables_tab(cx: &mut TestAppContext) {
        let (studio, cx) = mount(cx, Locale::En, (1440., 900.));
        click(cx, "right-tab-variables");
        click(cx, "toggle-properties");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(!s.show_panel(Panel::Properties, w));
            assert!(s.properties_trigger.is_focused(w) && s.properties_trigger.is_rendered(w));
        });
        press(cx, "enter");
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.show_panel(Panel::Properties, w));
            assert!(s.variables_tab_focus().is_focused(w));
        });
        assert!(cx.debug_bounds("variables-tab").is_some());
    }
}
