//! The right panel holds the settings of the chosen step, or the list of Check
//! in their place. The variables of the workflow are in Data.
use super::*;
use std::collections::HashSet;

/// The step whose Properties the list stands in for. Any other selection shows
/// that step's Properties again, so an edit can never happen out of sight.
#[derive(PartialEq)]
pub(super) struct Instead {
    session: *const (),
    selected: Option<Id>,
    additional: HashSet<Id>,
}

impl Studio {
    fn right_side_target(&self) -> Option<Instead> {
        let draft = self.document.editable()?;
        Some(Instead {
            session: Rc::as_ptr(&self.document_session),
            selected: draft.selected.clone(),
            additional: draft.additional_steps.clone(),
        })
    }

    /// Properties returns as soon as its content is needed: another selection,
    /// an open field or a Data Lens beside its field.
    pub(super) fn check_open(&self) -> bool {
        self.check_list.is_some()
            && self.check_list == self.right_side_target()
            && self.property.is_none()
            && self.binding_lens.is_none()
    }

    pub(super) fn choose_check_tab(&mut self) {
        self.check_list = self.right_side_target();
    }

    /// A command that focuses a field asks for Properties, whatever shows.
    pub(super) fn reconcile_right_side(&mut self, window: &Window) {
        if self.check_list.is_none() {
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
        if wanted || !self.check_open() || self.check_lost_its_panel(window) {
            self.check_list = None;
        }
    }

    /// For a command about to focus a field that Properties must render first.
    pub(super) fn show_properties_tab(&mut self) {
        self.check_list = None;
    }

    /// The state left by opening Check beside `step` before a dialog.
    #[cfg(all(test, debug_assertions, target_os = "linux"))]
    pub(super) fn leave_check_on(&mut self, step: &Id) {
        self.check_list = self.right_side_target().map(|target| Instead {
            selected: Some(step.clone()),
            ..target
        });
    }

    pub(super) fn properties_title(&self) -> impl IntoElement {
        let words = self.locale.label(Msg::Properties);
        div()
            .id("properties-title")
            .debug_selector(|| "properties-title".into())
            .role(Role::Heading)
            .aria_level(2)
            .aria_label(words)
            .truncate()
            .font_weight(FontWeight::SEMIBOLD)
            .child(words)
    }
}

#[cfg(all(test, debug_assertions, target_os = "linux"))]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

    fn fixture() -> Draft {
        let log = |s: &str| Node::Action {
            id: Id::new(s).unwrap(),
            action: Action::Log {
                message: "synthetic".into(),
            },
        };
        let id = Id::new("side").unwrap();
        let document = WorkflowDocument::new(id, 1, vec![log("one"), log("two")]).unwrap();
        Draft::new(WorkflowDraft::new("Side", EditorSession::new(document)))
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

    fn mount(
        cx: &mut TestAppContext,
        locale: Locale,
        viewport: (f32, f32),
    ) -> (Entity<Studio>, &mut VisualTestContext) {
        mount_draft(cx, locale, viewport, fixture())
    }

    fn mount_draft(
        cx: &mut TestAppContext,
        locale: Locale,
        (width, height): (f32, f32),
        draft: Draft,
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
            s.replace_document(Document::Editable(Box::new(draft)), "fixture", w, c);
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
    fn canvas_keys_never_reach_the_step_from_the_side(cx: &mut TestAppContext) {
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
                for key in ["delete", "alt-down", "alt-up", "a", "ctrl-d"] {
                    let focus = studio.read_with(cx, |s, _| s.properties_trigger.clone());
                    cx.update(|w, c| w.focus(&focus, c));
                    settle(cx);
                    cx.update(|w, _| {
                        assert!(focus.is_focused(w) && focus.is_rendered(w));
                    });
                    press(cx, key);
                    assert!(state(cx) == before, "{key} edited the step");
                    assert!(
                        studio.read_with(cx, |s, _| s.picker.is_none()),
                        "{key} opened a picker"
                    );
                }
                // Navigation still works from the same place.
                let focus = studio.read_with(cx, |s, _| s.properties_trigger.clone());
                cx.update(|w, c| w.focus(&focus, c));
                settle(cx);
                press(cx, "alt-3");
                assert!(studio.read_with(cx, |s, _| {
                    s.document.editable().unwrap().view == View::Steps
                }));
                assert!(state(cx) == before);
            }
        }
    }

    #[gpui::test]
    fn properties_opens_closes_and_returns_focus_from_the_keyboard(cx: &mut TestAppContext) {
        for (locale, viewport) in [(Locale::En, (640., 480.)), (Locale::Vi, (640., 480.))] {
            let (studio, cx) = mount(cx, locale, viewport);
            press(cx, "ctrl-alt-b");
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(!s.show_panel(Panel::Properties, w));
                assert!(
                    s.trigger(Side::Right, w).is_focused(w) && s.properties_trigger.is_rendered(w)
                );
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
    fn undo_and_canvas_delete_keep_working_around_the_panel(cx: &mut TestAppContext) {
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
            // Undo is a workflow command, so it also works from a panel.
            let tab = studio.read_with(cx, |s, _| s.properties_trigger.clone());
            cx.update(|w, c| w.focus(&tab, c));
            settle(cx);
            press(cx, "ctrl-z");
            assert_eq!(steps(cx), (2, 0));
        }
    }
}
