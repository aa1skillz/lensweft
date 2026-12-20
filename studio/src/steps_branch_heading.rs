//! Steps branch headings move focus to the first existing insertion gap.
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
        let hint = self.locale.label(Msg::Source(
            "Focus the first insertion position",
            "Chuyển tiêu điểm tới vị trí chèn đầu tiên",
        ));
        let transfer = move |studio: &mut Self, w: &mut Window, cx: &mut Context<Self>| {
            studio.reveal_steps_branch_gap(pin.as_ref(), &source.focus, &key, w, cx);
        };
        let key_transfer = transfer.clone();
        button
            .debug_selector(move || heading_id.clone())
            .key_context("ActivateChoice")
            .aria_label(label)
            .aria_description(hint)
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
    }

    fn reveal_steps_branch_gap(
        &mut self,
        pin: &DraftPin,
        heading: &FocusHandle,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
            return;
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
            return;
        };
        w.focus(&gap.focus, cx);
        self.reveal(gap.bounds.get(), w);
        cx.notify();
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
}
