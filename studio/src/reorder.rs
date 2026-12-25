use super::*;
use crate::catalog::Msg;
use crate::model::ActionTarget;
use lensweft_editor::{Id, InsertionSlot};
use std::collections::HashSet;

pub(super) struct Press {
    pub(super) source: ActionTarget,
    selection: Option<Id>,
    steps: Option<StepsHold>,
}

struct StepsHold {
    pin: DraftPin,
    started: bool,
    sequence: String,
    nodes: HashSet<Id>,
    gaps: Vec<String>,
}

impl StepsHold {
    fn capture(draft: &Draft, pin: DraftPin, source: &ActionTarget) -> Option<Self> {
        if draft.view != View::Steps {
            return None;
        }
        // Either neighbor gives the canonical sequence. An action with no
        // siblings has nowhere to move, so it never arms edge scrolling.
        let old = source.earlier.as_ref().or(source.later.as_ref())?;
        let rows = old.scope.iter().try_fold(draft.root(), |rows, step| {
            let parent = rows.nodes.iter().find(|node| node.id() == &step.parent)?;
            Some(rows.branch(&step.parent, step.branch, parent.branch(step.branch)?))
        })?;
        let gaps: Vec<_> = (0..=rows.nodes.len())
            .map(|gap| rows.target(gap))
            .filter(|target| source.accepts_gap(&target.slot))
            .map(|target| target.key())
            .collect();
        let sequence = gaps.first()?.rsplit_once('/')?.0.to_owned();
        Some(Self {
            pin,
            started: false,
            sequence,
            nodes: rows.nodes.iter().map(|node| node.id().clone()).collect(),
            gaps,
        })
    }
}

impl Press {
    fn current_steps(&self, studio: &Studio) -> bool {
        self.steps
            .as_ref()
            .is_some_and(|steps| steps.pin.matches(studio))
            && studio.document.editable().is_some_and(|draft| {
                draft.view == View::Steps
                    && draft.selected == self.selection
                    && draft.action_target_for(&self.source.node_id).as_ref() == Some(&self.source)
            })
    }
}

struct DragNode(Id);
struct Ghost {
    theme: Theme,
    icon: Icon,
    title: String,
    grab_y: Pixels,
}

impl Render for Ghost {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        // Keep the hovered gap visible even when the source was grabbed at its center.
        let shift = if window.mouse_position().y + px(56.) < window.viewport_size().height {
            px(20.)
        } else {
            px(-56.)
        };
        div()
            .relative()
            .top(self.grab_y + shift)
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .h(px(36.))
            .rounded(px(metrics::CONTROL_RADIUS))
            .border_1()
            .border_color(rgb(theme.accent))
            .bg(rgb(theme.selection))
            .text_color(rgb(theme.ink))
            .text_size(px(metrics::BODY))
            .child(self.icon.glyph(theme.accent))
            .child(self.title.clone())
    }
}

impl Studio {
    pub(super) fn reorder_source(
        &self,
        element: Stateful<Div>,
        node: &Node,
        title: &str,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        if self.blocked(cx) || !Draft::supports_step_edits(node) {
            return element;
        }
        let id = node.id().clone();
        let title = title.to_owned();
        let icon = node_icon(node);
        let studio = cx.entity();
        element
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, _, _, c| {
                    if !s.blocked(c)
                        && let Some(d) = s.document.editable()
                    {
                        s.reorder = d.action_target_for(&id).map(|source| {
                            let steps = DraftPin::current(s)
                                .and_then(|pin| StepsHold::capture(d, pin, &source));
                            Press {
                                source,
                                selection: d.selected.clone(),
                                steps,
                            }
                        });
                    }
                }),
            )
            .on_drag(DragNode(node.id().clone()), move |drag, offset, w, c| {
                // GPUI starts dragging on threshold crossing, even after a lost button.
                let (valid, steps) = {
                    let s = studio.read(c);
                    let press = s.reorder.as_ref().filter(|p| p.source.node_id == drag.0);
                    (press.is_some(), press.is_some_and(|p| p.current_steps(s)))
                };
                if !valid {
                    w.defer(c, |w, c| {
                        c.stop_active_drag(w);
                    });
                } else if steps {
                    // This private DragNode's real GPUI threshold, not a
                    // pending press or another active payload, arms Steps.
                    studio.update(c, |s, _| {
                        if let Some(steps) =
                            s.reorder.as_mut().and_then(|press| press.steps.as_mut())
                        {
                            steps.started = true;
                        }
                    });
                }
                c.new(|_| Ghost {
                    theme,
                    icon,
                    title: title.clone(),
                    grab_y: offset.y,
                })
            })
    }

    pub(super) fn steps_reorder_edge(
        &self,
        p: Point<Pixels>,
        viewport: Bounds<Pixels>,
        delta: Pixels,
    ) -> Option<Pixels> {
        let press = self.reorder.as_ref()?;
        let hold = press.steps.as_ref()?;
        if !hold.started || !press.current_steps(self) || delta == px(0.) {
            return None;
        }
        let controls = self.canvas_controls.borrow();
        // Never activate over a painted step or insertion gap in another
        // sequence. The canonical drop validation still owns all mutation.
        if controls.iter().any(|(key, control)| {
            control.drawn
                && control.bounds.get().contains(&p)
                && match &control.node {
                    Some(id) => !hold.nodes.contains(id),
                    None => {
                        key.starts_with("insert/")
                            && key
                                .rsplit_once('/')
                                .is_some_and(|(sequence, _)| sequence != hold.sequence)
                    }
                }
        }) {
            return None;
        }
        // Stop at the last eligible gap, even if another arm makes the full
        // document taller. Bounds already account for scroll and row layout.
        let remaining = hold
            .gaps
            .iter()
            .filter_map(|key| controls.get(key).filter(|control| control.drawn))
            .map(|control| {
                let gap = control.bounds.get();
                if delta < px(0.) {
                    gap.bottom() - viewport.bottom()
                } else {
                    viewport.top() - gap.top()
                }
            })
            .fold(px(0.), |remaining, distance| remaining.max(distance));
        (remaining > px(0.)).then(|| delta.clamp(-remaining, remaining))
    }

    fn valid_reorder(&self, drag: &DragNode, slot: &InsertionSlot, cx: &App) -> bool {
        !self.blocked(cx)
            && self.reorder.as_ref().is_some_and(|p| {
                p.source.node_id == drag.0
                    && p.source.accepts_gap(slot)
                    && self.document.editable().is_some_and(|d| {
                        d.selected == p.selection
                            && d.document().revision() == slot.revision
                            && d.document().id() == &slot.workflow
                    })
            })
    }

    pub(super) fn reorder_gap(
        &self,
        element: Stateful<Div>,
        target: &Target,
        lands: Option<steps_place::Lands>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        // The slot hitbox already includes the camera transform, centering and scroll.
        let studio = cx.entity();
        let slot = target.slot.clone();
        let drop_slot = slot.clone();
        element
            .drag_over::<DragNode>(move |style, drag, _, c| {
                if !studio.read(c).valid_reorder(drag, &slot, c) {
                    return style;
                }
                if let Some(lands) = &lands {
                    lands.set(true);
                    return style;
                }
                style
                    .bg(rgb(theme.selection))
                    .border_color(rgb(theme.accent))
            })
            .on_drop(cx.listener(move |s, drag: &DragNode, w, c| {
                if w.is_window_active() {
                    s.finish_reorder(drag, &drop_slot, w, c);
                }
            }))
    }

    fn finish_reorder(
        &mut self,
        drag: &DragNode,
        slot: &InsertionSlot,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !self.valid_reorder(drag, slot, c) {
            return;
        }
        let Some(press) = self.reorder.take() else {
            return;
        };
        let Some(d) = self.document.editable_mut() else {
            return;
        };
        // Keep selection unchanged until a real drop, including when dragging an unselected node.
        // A card of the chosen group takes the whole group along.
        if d.step_selected(&drag.0) && !d.additional_steps.is_empty() {
            let steps = d.additional_steps.len() + 1;
            let before = d.document().revision();
            let done = d.move_chosen(slot);
            if done.is_ok() && d.document().revision() == before {
                return;
            }
            let says = match self.locale {
                Locale::En => format!("{steps} steps moved · Ctrl+Z to undo"),
                Locale::Vi => format!("Đã chuyển {steps} bước · Ctrl+Z để hoàn tác"),
            };
            self.end_group_edit(done, says, w, c);
            return;
        }
        d.selected = Some(press.source.node_id.clone());
        if let Err(error) = d.move_action(&press.source, slot) {
            d.selected = press.selection;
            self.report_step_edit_refusal(error);
        } else {
            // Only the step that moved is chosen now, not a group beside it.
            d.additional_steps.clear();
            self.focus_selection(w, c);
            self.set_notice(Msg::ActionMoved, false);
        }
        c.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn reorder_transformed_gaps_share_steps_and_one_undo(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.update(|w, _| w.activate_window());
        for view in ["alt-1 f", "alt-2 f", "alt-1", "alt-2", "alt-3"] {
            let fit = view.ends_with(" f");
            cx.simulate_resize(if fit {
                size(px(911.), px(512.))
            } else {
                size(px(1600.), px(1000.))
            });
            cx.run_until_parked();
            cx.simulate_keystrokes(view);
            if !fit && view != "alt-3" {
                cx.dispatch_action(ResetZoom);
                cx.dispatch_action(ZoomOut);
                cx.dispatch_action(ZoomOut);
                assert!(studio.read_with(cx, |s, _| matches!(s.camera, Camera::Manual(0.8))));
            }
            let (start, gap, slot) = studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                let end = d.root().target(2);
                let controls = s.canvas_controls.borrow();
                let start = controls["node-intake"].bounds.get().center();
                let gap = controls[&end.key()].bounds.get().center();
                assert!(
                    s.scroll.bounds().contains(&start) && s.scroll.bounds().contains(&gap),
                    "{view}: {:?} {start:?} {gap:?}",
                    s.scroll.bounds()
                );
                (start, gap, end.slot)
            });
            cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
            cx.simulate_mouse_move(
                start + point(px(12.), px(0.)),
                MouseButton::Left,
                Default::default(),
            );
            cx.simulate_mouse_move(gap, MouseButton::Left, Default::default());
            cx.update(|w, c| {
                studio.update(c, |s, c| {
                    let d = s.document.editable().unwrap();
                    let drag = DragNode(Id::new("intake").unwrap());
                    assert!(c.has_active_drag() && s.valid_reorder(&drag, &slot, c));
                    assert!(!s.valid_reorder(&drag, &d.root().target(1).slot, c));
                    assert!(!d.editor().can_undo());
                    assert!(w.is_window_active());
                })
            });
            cx.simulate_mouse_up(gap, MouseButton::Left, Default::default());
            cx.simulate_keystrokes("alt-3");
            studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                assert_eq!(d.document().body()[1].id().as_str(), "intake");
                assert_eq!(d.selected.as_ref(), Some(d.document().body()[1].id()));
                assert_eq!(d.editor().undo_depth(), 1);
            });
            cx.simulate_keystrokes("ctrl-z");
            studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                assert_eq!(d.document().body(), Draft::sample().document().body());
                assert!(!d.editor().can_undo());
            });
        }
    }

    #[gpui::test]
    fn reorder_cancel_or_lost_button_keeps_selection_and_history(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_keystrokes("alt-3");
        let start = studio.read_with(cx, |s, _| {
            s.canvas_controls.borrow()["node-accepted"]
                .bounds
                .get()
                .center()
        });
        for cancel in ["escape", "lost", "wrong", "inactive"] {
            cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
            let pos = start + point(px(14.), px(0.));
            cx.simulate_mouse_move(pos, MouseButton::Left, Default::default());
            assert!(studio.read_with(cx, |s, c| s.reorder.is_some() && c.has_active_drag()));
            match cancel {
                "escape" => cx.simulate_keystrokes("escape"),
                "lost" => cx.simulate_mouse_move(pos, None, Default::default()),
                "wrong" => cx.simulate_mouse_up(pos, MouseButton::Right, Default::default()),
                _ => {}
            }
            if cancel != "inactive" {
                assert!(!studio.read_with(cx, |_, c| c.has_active_drag()));
            }
            cx.simulate_mouse_up(pos, MouseButton::Left, Default::default());
            studio.read_with(cx, |s, c| {
                assert!(s.reorder.is_none() && !c.has_active_drag());
                let d = s.document.editable().unwrap();
                assert_eq!(d.selected.as_ref().unwrap().as_str(), "intake");
                assert!(!d.is_dirty() && !d.editor().can_undo());
            });
        }
    }

    #[gpui::test]
    fn reorder_unselected_source_rejects_cross_scope_and_stale_gaps(cx: &mut TestAppContext) {
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.update(|w, c| {
            studio.update(c, |s, c| {
                let d = s.document.editable_mut().unwrap();
                let drag = DragNode(Id::new("intake").unwrap());
                d.selected = Some(Id::new("review").unwrap());
                let slot = d.root().target(2).slot;
                s.reorder = Some(Press {
                    source: d.action_target_for(&drag.0).unwrap(),
                    selection: d.selected.clone(),
                    steps: None,
                });
                let branch = d.target_after_selection().slot;
                assert!(!s.valid_reorder(&drag, &branch, c));
                s.file_busy = true;
                assert!(!s.valid_reorder(&drag, &slot, c));
                s.file_busy = false;
                s.finish_reorder(&drag, &slot, w, c);
                let d = s.document.editable_mut().unwrap();
                assert_eq!(d.selected.as_ref(), Some(&drag.0));
                s.reorder = Some(Press {
                    source: d.action_target().unwrap(),
                    selection: d.selected.clone(),
                    steps: None,
                });
                d.undo().unwrap();
                let fresh = d.root().target(2).slot;
                assert!(!s.valid_reorder(&drag, &fresh, c));
                assert!(!s.valid_reorder(&drag, &slot, c));
                assert!(!s.document.editable().unwrap().is_dirty());
            })
        });
    }
}
