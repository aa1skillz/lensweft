//! R4-11 native selected Steps row context menu affordance.
//! Reuses the sole canonical node-menu command and selection rather than
//! introducing another mutation path.
use super::*;

const MENU_TARGET: f32 = 28.;

impl Studio {
    fn current_step_menu(&self, pin: &DraftPin, id: &Id, w: &Window, c: &App) -> bool {
        !self.blocked(c)
            && w.is_window_active()
            && self.step_menu_focus.is_rendered(w)
            && pin.matches(self)
            && self.workbench.drawer.is_none()
            && self.document.editable().is_some_and(|draft| {
                draft.view == View::Steps
                    && draft.selected.as_ref() == Some(id)
                    && draft.action_target_for(id).is_some()
            })
            && self
                .canvas_controls
                .borrow()
                .get(&format!("node-{}", id.as_str()))
                .is_some_and(|card| {
                    card.drawn
                        && card.node.as_ref() == Some(id)
                        && card.focus.is_rendered(w)
                        && card.bounds.get().size.width > px(0.)
                        && card.bounds.get().size.height > px(0.)
                })
    }
    fn open_selected_step_menu(
        &mut self,
        pin: &DraftPin,
        id: &Id,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if self.step_menu_focus.is_focused(w) && self.current_step_menu(pin, id, w, c) {
            self.open_node_menu(None, w, c);
        }
    }
    pub(super) fn reveal_selected_step_menu(&self, w: &mut Window) {
        let Some(id) = self
            .document
            .editable()
            .filter(|d| d.view == View::Steps)
            .and_then(|d| d.selected.as_ref())
        else {
            return;
        };
        let controls = self.canvas_controls.borrow();
        if let Some(card) = controls
            .get(&format!("node-{}", id.as_str()))
            .filter(|c| c.drawn && c.node.as_ref() == Some(id))
        {
            self.reveal(card.bounds.get(), w);
        }
    }
    pub(super) fn selected_step_menu(
        &self,
        draft: &Draft,
        node: &Node,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        // Keep the title and measured card geometry stable when selection
        // moves. The unselected cell is passive, never an enabled dead action.
        let selected = draft.selected.as_ref() == Some(node.id())
            && draft.action_target_for(node.id()).is_some()
            && self.workbench.drawer.is_none();
        let id = node.id().clone();
        let pin = DraftPin::for_draft(&self.document_session, draft);
        let keyboard = DraftPin::for_draft(&self.document_session, draft);
        let press = DraftPin::for_draft(&self.document_session, draft);
        let key_id = id.clone();
        let press_id = id.clone();
        let title = draft.localized_title(node, self.locale);
        let caption = self
            .locale
            .label(Msg::Source("Step actions", "Thao tác bước"));
        let label = format!("{caption} · {title}");
        let element = ElementId::Name(
            format!(
                "r4-step-menu-{:p}-{}-{}",
                Rc::as_ptr(&self.document_session),
                draft.document().revision(),
                id.as_str()
            )
            .into(),
        );
        div()
            .flex_none()
            .w(px(MENU_TARGET))
            .flex()
            .items_center()
            .justify_center()
            .when(selected && !self.blocked(cx), |cell| {
                cell.child(
                    button(theme, element)
                        .debug_selector(|| "r4-selected-step-menu".into())
                        .track_focus(&self.step_menu_focus)
                        .key_context("ActivateChoice")
                        .w(px(MENU_TARGET))
                        .h(px(MENU_TARGET))
                        .justify_center()
                        .aria_label(label.clone())
                        .aria_keyshortcuts("Shift+F10")
                        .tooltip(commands::tip(theme, &label))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child("⋯"))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |s, _, w, c| {
                                if !s.current_step_menu(&press, &press_id, w, c) {
                                    w.prevent_default();
                                    c.stop_propagation();
                                }
                            }),
                        )
                        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                            s.open_selected_step_menu(&keyboard, &key_id, w, c)
                        }))
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.open_selected_step_menu(&pin, &id, w, c)
                        })),
                )
            })
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    #[gpui::test]
    fn r4_selected_steps_menu_is_named_28dip_and_opens_exact_current_node(cx: &mut TestAppContext) {
        cx.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        for (locale, viewport) in [
            (Locale::En, size(px(1440.), px(900.))),
            (Locale::Vi, size(px(352.), px(430.))),
        ] {
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/route-request.lwflow")).unwrap()
            else {
                panic!("fixture");
            };
            let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(viewport);
            test.simulate_accessibility_activation();
            let before = studio.update_in(test, |s, w, c| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.replace_document(
                    Document::Editable(Box::new(Draft::new(workflow))),
                    "fixture",
                    w,
                    c,
                );
                s.document.editable_mut().unwrap().view = View::Steps;
                w.activate_window();
                let d = s.document.editable().unwrap();
                (d.workflow_bytes(), d.editor().history_state())
            });
            let draw = |test: &mut VisualTestContext| {
                for _ in 0..3 {
                    test.run_until_parked();
                    test.update(|w, c| {
                        w.simulate_next_frame(c);
                        w.refresh();
                        w.draw(c).clear(c);
                    });
                }
            };
            draw(test);
            let condition = studio.read_with(test, |s, _| {
                s.canvas_controls.borrow()["node-has_attachment"]
                    .bounds
                    .get()
            });
            test.simulate_click(condition.center(), gpui::Modifiers::default());
            draw(test);
            if locale == Locale::Vi {
                test.simulate_keystrokes("escape");
                draw(test);
            }
            assert!(test.debug_bounds("r4-selected-step-menu").is_none());
            let card = studio.read_with(test, |s, _| {
                s.canvas_controls.borrow()["node-ready_for_review"]
                    .bounds
                    .get()
            });
            test.simulate_click(card.center(), gpui::Modifiers::default());
            draw(test);
            if locale == Locale::Vi {
                test.simulate_keystrokes("escape");
                draw(test);
            }
            let b = test
                .debug_bounds("r4-selected-step-menu")
                .expect("selected row menu");
            assert!(b.size.width >= px(28.) && b.size.height >= px(28.));
            let aperture = studio.read_with(test, |s, _| s.scroll.bounds());
            assert!(aperture.contains(&b.center()));
            test.update(|w, _| {
                let ax: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let caption = if locale == Locale::En {
                    "Step actions"
                } else {
                    "Thao tác bước"
                };
                assert!(ax["nodes"].as_object().unwrap().values().any(|n| {
                    n["aria"]["role"] == "Button"
                        && n["aria"]["label"]
                            .as_str()
                            .is_some_and(|l| l.starts_with(caption))
                }));
            });
            if locale == Locale::Vi {
                for _ in 0..50 {
                    if test.update(|w, c| studio.read(c).step_menu_focus.is_focused(w)) {
                        break;
                    }
                    test.simulate_keystrokes("tab");
                    draw(test);
                }
                test.update(|w, c| assert!(studio.read(c).step_menu_focus.is_focused(w)));
                test.simulate_keystrokes("enter");
            } else {
                test.simulate_click(b.center(), gpui::Modifiers::default());
            }
            draw(test);
            assert!(test.debug_bounds("node-menu").is_some());
            studio.read_with(test, |s, _| {
                assert!(s.menu == Some(Menu::Node));
                assert_eq!(
                    s.document
                        .editable()
                        .unwrap()
                        .selected
                        .as_ref()
                        .unwrap()
                        .as_str(),
                    "ready_for_review"
                );
            });
            test.simulate_keystrokes("escape");
            draw(test);
            test.update(|w, c| {
                let s = studio.read(c);
                assert!(s.node_menu.is_none());
                assert!(
                    s.canvas_controls.borrow()["node-ready_for_review"]
                        .focus
                        .is_focused(w)
                );
                let d = s.document.editable().unwrap();
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
        }
    }
}
