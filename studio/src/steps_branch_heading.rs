//! Steps branch headings reveal the first insertion gap or the other arm of the same If.
//! A heading never opens a chooser or edits the workflow itself.
use super::*;

impl Studio {
    pub(super) fn steps_branch_heading(
        &self,
        draft: &Draft,
        sequence: &Sequence<'_>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let gap = sequence.target(0);
        let key = gap.key();
        let heading_id = format!("steps-heading-{key}");
        let (button, source) = self.canvas_control(heading_id.clone(), None, theme, cx);
        let pin = std::rc::Rc::new(DraftPin::for_draft(&self.document_session, draft));
        let label = self.locale.label(sequence.name());
        let mut sibling = gap.clone();
        let sibling = sibling
            .slot
            .scope
            .last_mut()
            .map(|step| {
                let then_arm = step.branch == Branch::Then;
                step.branch = if then_arm { Branch::Else } else { Branch::Then };
                then_arm
            })
            .map(|then_arm| {
                let (direction, shortcuts, hint) = if then_arm {
                    (
                        "down",
                        "Enter Space Control+ArrowDown",
                        Msg::Source(
                            "Focus the first insertion position. Ctrl+Down: Else.",
                            "Chuyển tiêu điểm tới vị trí chèn đầu tiên. Ctrl+Xuống: nhánh sai.",
                        ),
                    )
                } else {
                    (
                        "up",
                        "Enter Space Control+ArrowUp",
                        Msg::Source(
                            "Focus the first insertion position. Ctrl+Up: Then.",
                            "Chuyển tiêu điểm tới vị trí chèn đầu tiên. Ctrl+Lên: nhánh đúng.",
                        ),
                    )
                };
                (
                    direction,
                    shortcuts,
                    hint,
                    format!("steps-heading-{}", sibling.key()),
                )
            });
        let (shortcuts, hint) = sibling.as_ref().map_or(
            (
                "Enter Space",
                Msg::Source(
                    "Focus the first insertion position",
                    "Chuyển tiêu điểm tới vị trí chèn đầu tiên",
                ),
            ),
            |(_, shortcuts, hint, _)| (*shortcuts, *hint),
        );
        let hint = self.locale.label(hint);
        let navigation_pin = pin.clone();
        let navigation_focus = source.focus.clone();
        let transfer = move |studio: &mut Self, w: &mut Window, cx: &mut Context<Self>| {
            studio.reveal_steps_branch_control(pin.as_ref(), &source.focus, &key, w, cx);
        };
        let key_transfer = transfer.clone();
        button
            .debug_selector(move || heading_id.clone())
            .key_context("ActivateChoice")
            .aria_label(label)
            .aria_description(hint)
            .aria_keyshortcuts(shortcuts)
            .tooltip(commands::tip(theme, hint))
            .h(px(self.row_height()))
            .px_1()
            .min_w_0()
            .text_size(px(metrics::CAPTION))
            .text_color(rgb(theme.muted))
            .child(div().min_w_0().truncate().child(label))
            .child(Icon::Right.glyph(theme.accent).size(px(12.)))
            .on_action(cx.listener(move |studio, _: &ActivateChoice, w, cx| {
                key_transfer(studio, w, cx);
            }))
            .on_click(cx.listener(move |studio, _, w, cx| transfer(studio, w, cx)))
            .on_key_down(cx.listener(move |studio, event: &KeyDownEvent, w, cx| {
                let key = &event.keystroke;
                if !navigation_focus.is_focused(w) || key.modifiers != gpui::Modifiers::control() {
                    return;
                }
                if let Some((direction, _, _, destination)) = &sibling
                    && key.key == *direction
                    && studio.reveal_steps_branch_control(
                        &navigation_pin,
                        &navigation_focus,
                        destination,
                        w,
                        cx,
                    )
                {
                    w.prevent_default();
                    cx.stop_propagation();
                }
            }))
    }

    fn reveal_steps_branch_control(
        &mut self,
        pin: &DraftPin,
        heading: &FocusHandle,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !w.is_window_active()
            || self.blocked(cx)
            || self.workbench.drawer.is_some()
            || self.workbench.drag.is_some()
            || self.reorder.is_some()
            || cx.has_active_drag()
            || self.variables.is_some()
            || self.binding_lens.is_some()
            || self.debugger.is_some()
            || self.test_panel.is_some()
            || self.live_presentation.is_some()
            || !heading.is_rendered(w)
            || !self.document.editable().is_some_and(|draft| {
                draft.view == View::Steps && pin.matches_draft(&self.document_session, draft)
            })
        {
            return false;
        }
        let Some(gap) = self
            .canvas_controls
            .borrow()
            .get(key)
            .filter(|control| {
                let bounds = control.bounds.get();
                control.drawn
                    && control.node.is_none()
                    && control.focus.is_rendered(w)
                    && !bounds.is_empty()
                    && [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()]
                        .into_iter()
                        .all(|edge| f32::from(edge).is_finite())
            })
            .cloned()
        else {
            return false;
        };
        w.focus(&gap.focus, cx);
        self.reveal(gap.bounds.get(), w);
        cx.notify();
        true
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

    #[gpui::test]
    fn steps_arm_headings_reveal_exact_gap_without_opening_or_editing(cx: &mut TestAppContext) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let id = |s| Id::new(s).unwrap();
        let log = |s| Node::Action {
            id: id(s),
            action: Action::Log {
                message: "same label".into(),
            },
        };
        let document = WorkflowDocument::new(
            id("steps-arms"),
            0,
            vec![Node::If {
                id: id("outer"),
                condition: true,
                then_body: vec![Node::If {
                    id: id("inner"),
                    condition: true,
                    then_body: vec![log("kept")],
                    else_body: vec![],
                }],
                else_body: vec![log("outer-alt")],
            }],
        )
        .unwrap();
        let settle = |test: &mut VisualTestContext| {
            for _ in 0..2 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        for (locale, viewport) in [
            (Locale::En, size(px(1000.), px(740.))),
            (Locale::Vi, size(px(352.), px(490.))),
        ] {
            let (studio, test) =
                cx.add_window_view(|w, cx| Studio::with_preferences(w, cx, Err(())));
            test.simulate_resize(viewport);
            studio.update_in(test, |s, w, app| {
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, app);
                let mut d = Draft::new(WorkflowDraft::new(
                    "Branch source",
                    EditorSession::new(document.clone()),
                ));
                d.select_view(View::Steps);
                d.selected = Some(id("kept"));
                s.replace_document(Document::Editable(Box::new(d)), "fixture", w, app);
                w.activate_window();
            });
            settle(test);
            let snapshot = |s: &Studio, _: &App| {
                let d = s.document.editable().unwrap();
                (
                    d.workflow_bytes(),
                    d.selected.clone(),
                    d.editor().undo_depth(),
                )
            };
            let before = studio.read_with(test, snapshot);
            for (arm, key) in [
                (Branch::Then, "insert/outer/then/inner/then/~"),
                (Branch::Else, "insert/outer/then/inner/else/~"),
            ] {
                let header = format!("steps-heading-{key}");
                let (head, gap) = studio.update_in(test, |s, w, app| {
                    let controls = s.canvas_controls.borrow();
                    let source = controls.get(&header).unwrap();
                    assert!(source.focus.is_rendered(w));
                    w.focus(&source.focus, app);
                    s.reveal(source.bounds.get(), w);
                    (source.focus.clone(), controls[key].focus.clone())
                });
                settle(test);
                if locale == Locale::En {
                    test.simulate_keystrokes("enter");
                } else {
                    let bounds = studio.read_with(test, |s, _| {
                        s.canvas_controls.borrow()[&header].bounds.get()
                    });
                    assert!(!bounds.is_empty());
                    test.simulate_click(bounds.center(), gpui::Modifiers::default());
                }
                settle(test);
                let bounds = test.update(|w, app| {
                    let s = studio.read(app);
                    let bounds = s.canvas_controls.borrow()[key].bounds.get();
                    assert!(gap.is_focused(w) && !head.is_focused(w));
                    assert!(s.scroll.bounds().contains(&bounds.center()));
                    assert!(s.picker.is_none());
                    assert_eq!(snapshot(s, app), before);
                    bounds
                });
                // Only clicking the already-existing Add gap opens Picker.
                test.simulate_click(bounds.center(), gpui::Modifiers::default());
                settle(test);
                studio.read_with(test, |s, _| {
                    let picker = s.picker.as_ref().unwrap();
                    assert_eq!(picker.target.key(), key);
                    assert_eq!(picker.target.slot.scope.last().unwrap().branch, arm);
                });
                test.simulate_keystrokes("escape");
                settle(test);
                test.update(|w, app| {
                    let s = studio.read(app);
                    assert!(gap.is_focused(w) && s.picker.is_none());
                    assert_eq!(snapshot(s, app), before);
                });
            }
        }
    }

    #[gpui::test]
    fn steps_heading_peer_keys_reveal_only_the_same_nested_if_arms(cx: &mut TestAppContext) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let id = |name: &str| Id::new(name).unwrap();
        let log = |name: &str| Node::Action {
            id: id(name),
            action: Action::Log {
                message: "Identical".into(),
            },
        };
        let document = WorkflowDocument::new(
            id("branch-peers"),
            0,
            vec![Node::If {
                id: id("outer"),
                condition: true,
                then_body: vec![Node::If {
                    id: id("inner"),
                    condition: true,
                    then_body: (0..12).map(|i| log(&format!("step-{i}"))).collect(),
                    else_body: vec![],
                }],
                else_body: vec![log("other-arm")],
            }],
        )
        .unwrap();
        let draw = |test: &mut VisualTestContext| {
            for _ in 0..2 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        const THEN: &str = "steps-heading-insert/outer/then/inner/then/~";
        const ELSE: &str = "steps-heading-insert/outer/then/inner/else/~";
        const OTHER: &str = "steps-heading-insert/outer/else/~";
        for (locale, viewport) in [
            (Locale::En, size(px(1000.), px(740.))),
            (Locale::Vi, size(px(352.), px(490.))),
        ] {
            let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(viewport);
            studio.update_in(test, |s, w, c| {
                let mut draft = Draft::new(WorkflowDraft::new(
                    "Fixture",
                    EditorSession::new(document.clone()),
                ));
                draft.select_view(View::Steps);
                draft.selected = Some(id("other-arm"));
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
                w.activate_window();
            });
            draw(test);
            studio.update_in(test, |s, w, c| {
                let then = s.canvas_controls.borrow()[THEN].clone();
                w.focus(&then.focus, c);
                s.reveal(then.bounds.get(), w);
            });
            draw(test);
            let start = studio.read_with(test, |s, _| s.scroll.offset().y);
            for (keys, target) in [
                ("ctrl-up", THEN),
                ("ctrl-down", ELSE),
                ("ctrl-down", ELSE),
                ("ctrl-up", THEN),
            ] {
                test.simulate_keystrokes(keys);
                draw(test);
                test.update(|w, app| {
                    let s = studio.read(app);
                    let controls = s.canvas_controls.borrow();
                    assert!(!controls[OTHER].focus.is_focused(w));
                    assert!(controls[target].focus.is_focused(w), "{keys} -> {target}");
                    assert!(
                        s.scroll
                            .bounds()
                            .contains(&controls[target].bounds.get().center())
                    );
                    if target == ELSE {
                        assert!(s.scroll.offset().y < start);
                    }
                    let draft = s.document.editable().unwrap();
                    assert_eq!(draft.document(), &document);
                    assert_eq!(draft.selected.as_ref(), Some(&id("other-arm")));
                    assert_eq!(draft.editor().undo_depth(), 0);
                    assert!(s.picker.is_none());
                });
            }
            test.simulate_keystrokes("ctrl-down");
            draw(test);
            test.simulate_keystrokes("enter");
            draw(test);
            test.update(|w, app| {
                let s = studio.read(app);
                assert!(
                    s.canvas_controls.borrow()["insert/outer/then/inner/else/~"]
                        .focus
                        .is_focused(w)
                );
                assert!(s.picker.is_none());
            });
        }
    }
}
