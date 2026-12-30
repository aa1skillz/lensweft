//! Discoverable, presentation-only navigation to the controlling If.
//! Keep the current graph/editor as the only workflow source.
use super::*;

pub(super) const CONTROL_WIDTH: f32 = 104.;

pub(super) fn has_room(canvas: f32, controls: f32) -> bool {
    // Keep the existing right-anchored controls, margin, and translated
    // labels. Compact Designer keeps its incumbent Left navigation.
    canvas.is_finite()
        && controls.is_finite()
        && canvas >= (controls + CONTROL_WIDTH + 16.).max(480.)
}

#[derive(Default)]
pub(super) struct Slot {
    live: RefCell<Option<Rc<Paint>>>,
    retired: RefCell<Option<FocusHandle>>,
    return_live: RefCell<Option<Rc<ReturnPaint>>>,
    return_retired: RefCell<Option<FocusHandle>>,
}

struct Paint {
    source: FitSelectionPaint,
    parent: Id,
    viewport: Bounds<Pixels>,
    split: bool,
    focus: FocusHandle,
}

struct ReturnPaint {
    source: Rc<BranchCaller>,
    viewport: Bounds<Pixels>,
    split: bool,
    focus: FocusHandle,
}

impl Slot {
    pub(super) fn retire(&self) {
        self.retire_parent();
        self.retire_return();
    }

    fn retire_parent(&self) {
        if let Some(previous) = self.live.borrow_mut().take() {
            self.retired.replace(Some(previous.focus.clone()));
        }
    }

    fn retire_return(&self) {
        if let Some(previous) = self.return_live.borrow_mut().take() {
            self.return_retired.replace(Some(previous.focus.clone()));
        }
    }

    pub(super) fn take_retired_focus(&self) -> Option<FocusHandle> {
        self.retired.borrow_mut().take()
    }

    pub(super) fn take_retired_return_focus(&self) -> Option<FocusHandle> {
        self.return_retired.borrow_mut().take()
    }
}

fn parent_of(draft: &Draft, node: &Id) -> Option<Id> {
    // No label search or flattened index: the last exact branch step is
    // the innermost If that owns this authored child.
    draft
        .sequence_edge(node, false)?
        .scope
        .last()
        .map(|branch| branch.parent.clone())
}

fn branch_footer_button(
    theme: Theme,
    height: Pixels,
    width: Pixels,
    focus: &FocusHandle,
) -> Stateful<Div> {
    button(theme, ElementId::from(focus))
        .track_focus(focus)
        .h(height)
        .w(width)
        .min_w_0()
        .flex_none()
        .justify_center()
        .capture_any_mouse_down(|event, window, _| {
            if event.button == MouseButton::Left {
                // A merely held or retired press cannot steal focus.
                window.prevent_default();
            }
        })
}

impl Studio {
    pub(super) fn flow_parent_button(
        &self,
        enabled: bool,
        // One control of a column has room for an icon only.
        cell: Option<f32>,
        height: Pixels,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let slot = &self.navigation.parent_reveal;
        if !enabled
            || !self.camera_local_fit_available(cx)
            || self.navigation.pinch.is_some()
            || self.reorder.is_some()
        {
            slot.retire();
            return None;
        }
        let Some(viewport) = self.flow_bounds() else {
            slot.retire();
            return None;
        };
        let candidate_parent = self.fit_selection_paint(cx).and_then(|source| {
            let parent = parent_of(self.document.editable()?, &source.node)?;
            Some((source, parent))
        });
        let candidate_return = (!self.navigation.space)
            .then(|| self.current_branch_caller())
            .flatten();
        let split = candidate_parent.is_some() && candidate_return.is_some();
        let previous_parent = slot.live.borrow().clone();
        let parent = candidate_parent.map(|(source, parent)| {
            if let Some(previous) = previous_parent.filter(|previous| {
                previous.parent == parent
                    && previous.source.node == source.node
                    && previous.source.focus == source.focus
                    && previous.source.draft.matches(self)
                    && Rc::ptr_eq(&previous.source.visit, &source.visit)
                    && previous.viewport == viewport
                    && previous.split == split
            }) {
                previous
            } else {
                slot.retire_parent();
                let receipt = Rc::new(Paint {
                    source,
                    parent,
                    viewport,
                    split,
                    focus: cx.focus_handle().tab_stop(true),
                });
                slot.live.replace(Some(receipt.clone()));
                receipt
            }
        });
        if parent.is_none() {
            slot.retire_parent();
        }
        let previous_return = slot.return_live.borrow().clone();
        let back = candidate_return.map(|source| {
            if let Some(previous) = previous_return.filter(|previous| {
                Rc::ptr_eq(&previous.source, &source)
                    && previous.viewport == viewport
                    && previous.split == split
            }) {
                previous
            } else {
                slot.retire_return();
                let receipt = Rc::new(ReturnPaint {
                    source,
                    viewport,
                    split,
                    focus: cx.focus_handle().tab_stop(true),
                });
                slot.return_live.replace(Some(receipt.clone()));
                receipt
            }
        });
        if back.is_none() {
            slot.retire_return();
        }
        if parent.is_none() && back.is_none() {
            return None;
        }
        // The pair takes exactly the existing wide slot and leaves every
        // other camera control and compact fallback in its existing place.
        let width = px(match cell {
            Some(cell) => cell,
            None if split => CONTROL_WIDTH / 2.,
            None => CONTROL_WIDTH,
        });
        let in_loop = parent.as_ref().is_some_and(|paint| {
            self.document
                .editable()
                .is_some_and(|draft| draft.is_loop(&paint.parent))
        });
        let [label, short, expanded] = if in_loop {
            [
                Msg::Source("Go to loop", "Về vòng lặp"),
                Msg::Source("Loop", "Lặp"),
                Msg::Source("Go to enclosing loop", "Về vòng lặp chứa bước này"),
            ]
        } else {
            [
                Msg::Source("Go to If", "Về bước Nếu"),
                Msg::Source("If", "Nếu"),
                Msg::Source("Go to controlling If", "Về bước Nếu điều khiển"),
            ]
        }
        .map(|text| self.locale.label(text));
        let command = crate::studio::palette::Command::ReturnBranchCaller;
        let back_label = command.label(self.locale);
        let back_caption = self.locale.label(Msg::Source("Return", "Quay lại"));
        let tip = format!("{back_label} · {}", command.shortcut());
        Some(
            div()
                .flex()
                .flex_none()
                .when_else(
                    cell.is_some(),
                    |controls| controls.when(self.navigation.fit_button.get(), Styled::flex_col),
                    |controls| controls.w(px(CONTROL_WIDTH)),
                )
                .when_some(parent, |row, receipt| {
                    row.child(
                        branch_footer_button(theme, height, width, &receipt.focus)
                            .debug_selector(|| "view.flow-parent-if".into())
                            .aria_label(label)
                            .aria_description(expanded)
                            .tooltip(commands::tip(theme, expanded))
                            .map(|button| match cell {
                                Some(_) if in_loop => button.child(
                                    library::library_icon(&crate::catalog::LOOP).glyph(theme.ink),
                                ),
                                Some(_) => button.child(Icon::Branch.glyph(theme.ink)),
                                None => button.child(div().min_w_0().truncate().child(if split {
                                    short
                                } else {
                                    label
                                })),
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.show_flow_parent(&receipt, window, cx);
                            })),
                    )
                })
                .when_some(back, |row, receipt| {
                    row.child(
                        branch_footer_button(theme, height, width, &receipt.focus)
                            .debug_selector(|| "view.flow-branch-return".into())
                            .aria_label(back_label)
                            .aria_keyshortcuts("Alt+ArrowRight")
                            .tooltip(commands::tip(theme, &tip))
                            .map(|button| match cell {
                                Some(_) => button.child(Icon::Back.glyph(theme.ink)),
                                None => {
                                    button.child(div().min_w_0().truncate().child(back_caption))
                                }
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.show_flow_return(&receipt, window, cx);
                            })),
                    )
                }),
        )
    }

    fn show_flow_return(
        &mut self,
        painted: &Rc<ReturnPaint>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .navigation
            .parent_reveal
            .return_live
            .borrow()
            .as_ref()
            .is_some_and(|current| Rc::ptr_eq(current, painted))
            || !painted.focus.is_rendered(window)
            || self.flow_bounds() != Some(painted.viewport)
        {
            return;
        }
        self.return_to_branch_caller(&painted.source, window, cx);
    }

    fn show_flow_parent(
        &mut self,
        painted: &Rc<Paint>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .navigation
            .parent_reveal
            .live
            .borrow()
            .as_ref()
            .is_some_and(|active| Rc::ptr_eq(active, painted))
            || !painted.focus.is_rendered(window)
            || self.navigation.pinch.is_some()
            || self.reorder.is_some()
            || self.flow_bounds() != Some(painted.viewport)
            || self
                .current_fit_selection_bounds(&painted.source, window, cx)
                .is_none()
        {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        if parent_of(draft, &painted.source.node).as_ref() != Some(&painted.parent) {
            return;
        }
        let Some(target) = self
            .canvas_controls
            .borrow()
            .get(&format!("node-{}", painted.parent.as_str()))
            .filter(|target| {
                let bounds = target.bounds.get();
                target.drawn
                    && target.node.as_ref() == Some(&painted.parent)
                    && target.focus.is_rendered(window)
                    && f32::from(bounds.size.width).is_finite()
                    && bounds.size.width > px(0.)
                    && f32::from(bounds.size.height).is_finite()
                    && bounds.size.height > px(0.)
                    && f32::from(bounds.origin.x).is_finite()
                    && f32::from(bounds.origin.y).is_finite()
            })
            .cloned()
        else {
            return;
        };
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        // Like ordinary Left navigation, this only changes Studio selection
        // and invokes canonical focus/reveal. It never opens a drawer.
        draft.selected = Some(painted.parent.clone());
        self.remember_branch_caller(painted.source.node.clone(), painted.parent.clone());
        self.navigation.parent_reveal.retire();
        window.focus(&target.focus, cx);
        self.reveal(target.bounds.get(), window);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{KeyUpEvent, Keystroke, TestAppContext, VisualTestContext};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use serde_json::{Value, json};

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
    }

    #[gpui::test]
    fn controlling_if_is_a_real_flowchart_control_without_workflow_edits(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        let mut wire: Value =
            serde_json::from_str(include_str!("../../samples/route-request.lwflow")).unwrap();
        let mut inner = wire["body"][0].clone();
        let sample = inner["else"][0].clone();
        inner["id"] = json!("flow_parent_inner");
        inner["else"] = Value::Array(
            (0..30)
                .map(|n| {
                    let mut step = sample.clone();
                    step["id"] = json!(format!("flow_parent_step_{n:02}"));
                    step
                })
                .collect(),
        );
        // Give the nested If a distinct identifiable Then action too.
        inner["then"][0]["id"] = json!("flow_parent_inner_then");
        wire["body"][0]["else"] = json!([inner]);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("SETUP: editable nested If fixture");
        };
        cx.simulate_resize(size(px(1500.), px(800.)));
        studio.update_in(cx, |s, w, c| {
            w.activate_window();
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            w.focus(&s.focus, c);
            c.notify();
        });
        draw(cx);
        const TAIL: &str = "flow_parent_step_29";
        const PARENT: &str = "flow_parent_inner";
        for (locale, keyboard) in [(Locale::En, false), (Locale::Vi, true)] {
            studio.update(cx, |s, c| {
                s.locale = locale;
                s.apply_theme(keyboard, c);
                c.notify();
            });
            cx.simulate_keystrokes("end");
            draw(cx);
            let button = cx
                .debug_bounds("view.flow-parent-if")
                .expect("mounted Flowchart control");
            let (paint, wire, history, camera, target_before) = cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                let node = &s.canvas_controls.borrow()[&format!("node-{PARENT}")];
                assert!(w.is_window_active());
                assert_eq!(d.selected.as_ref().unwrap().as_str(), TAIL);
                assert!(!s.scroll.bounds().contains(&node.bounds.get().center()));
                assert!(button.left() >= s.scroll.bounds().left());
                assert!(button.right() <= s.scroll.bounds().right());
                let receipt = s.navigation.parent_reveal.live.borrow().clone().unwrap();
                (
                    receipt,
                    d.portable_test_wire().unwrap(),
                    d.editor().history_state(),
                    s.camera,
                    node.bounds.get(),
                )
            });
            if keyboard {
                cx.update(|w, c| w.focus(&paint.focus, c));
                draw(cx);
                let enter = Keystroke::parse("enter").unwrap();
                cx.simulate_event(KeyDownEvent {
                    keystroke: enter.clone(),
                    is_held: false,
                    prefer_character_input: false,
                });
                assert!(studio.read_with(cx, |s, _| {
                    s.document
                        .editable()
                        .unwrap()
                        .selected
                        .as_ref()
                        .unwrap()
                        .as_str()
                        == TAIL
                }));
                cx.simulate_event(KeyUpEvent { keystroke: enter });
            } else {
                cx.simulate_click(button.center(), Default::default());
            }
            draw(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                let node = &s.canvas_controls.borrow()[&format!("node-{PARENT}")];
                assert_eq!(d.selected.as_ref().unwrap().as_str(), PARENT);
                assert!(node.focus.is_focused(w));
                assert_ne!(node.bounds.get(), target_before);
                assert!(s.scroll.bounds().contains(&node.bounds.get().center()));
                assert!(s.camera == camera);
                assert!(s.workbench.drawer.is_none());
                assert_eq!(d.portable_test_wire().unwrap(), wire);
                assert_eq!(d.editor().history_state(), history);
            });
            // An old painted callback must not retarget even though the
            // same real branch is selected again.
            cx.simulate_keystrokes("end");
            draw(cx);
            studio.update_in(cx, |s, w, c| s.show_flow_parent(&paint, w, c));
            assert!(studio.read_with(cx, |s, _| {
                s.document
                    .editable()
                    .unwrap()
                    .selected
                    .as_ref()
                    .unwrap()
                    .as_str()
                    == TAIL
            }));
        }
        // At narrow sizes retain the existing camera controls and Left
        // navigation instead of clipping another HUD control.
        cx.simulate_resize(size(px(352.), px(320.)));
        draw(cx);
        assert!(cx.debug_bounds("view.flow-parent-if").is_none());
        cx.update(|w, c| {
            assert!(
                studio
                    .read(c)
                    .navigation
                    .zoom_reset
                    .get()
                    .is_some_and(|f| f.is_rendered(w))
            )
        });
        cx.simulate_keystrokes("left");
        draw(cx);
        assert!(studio.read_with(cx, |s, _| {
            s.document
                .editable()
                .unwrap()
                .selected
                .as_ref()
                .unwrap()
                .as_str()
                == PARENT
        }));
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "parent_pointer_test.rs"]
mod pointer_tests;
