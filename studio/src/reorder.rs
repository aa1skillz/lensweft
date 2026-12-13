use super::*;
use crate::model::ActionTarget;
use lensweft_editor::{Id, InsertionSlot};

pub(super) struct Press {
    source: ActionTarget,
    selection: Option<Id>,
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
        if self.blocked(cx) || !matches!(node, Node::Action { .. }) {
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
                        s.reorder = d.action_target_for(&id).map(|source| Press {
                            source,
                            selection: d.selected.clone(),
                        });
                    }
                }),
            )
            .on_drag(DragNode(node.id().clone()), move |drag, offset, w, c| {
                // GPUI starts dragging on threshold crossing, even after a lost button.
                if studio
                    .read(c)
                    .reorder
                    .as_ref()
                    .is_none_or(|p| p.source.node_id != drag.0)
                {
                    w.defer(c, |w, c| {
                        c.stop_active_drag(w);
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

    // Capture before GPUI's bubble-phase drop, which does not expose the release button.
    pub(super) fn reorder_events(cx: &Context<Self>) -> impl IntoElement + use<> {
        let moved = cx.listener(|s, e: &gpui::MouseMoveEvent, w, c| {
            if e.pressed_button != Some(MouseButton::Left) && s.reorder.take().is_some() {
                c.stop_active_drag(w);
            }
        });
        let released = cx.listener(|s, e: &gpui::MouseUpEvent, w, c| {
            if s.reorder.is_some() {
                if e.button != MouseButton::Left {
                    s.reorder = None;
                    c.stop_active_drag(w);
                } else {
                    c.defer_in(w, |s, _, _| s.reorder = None);
                }
            }
        });
        canvas(
            |_, _, _| (),
            move |_, (), w, _| {
                w.on_mouse_event(move |e, phase, w, c| {
                    if phase.capture() {
                        moved(e, w, c)
                    }
                });
                w.on_mouse_event(move |e, phase, w, c| {
                    if phase.capture() {
                        released(e, w, c)
                    }
                });
            },
        )
        .absolute()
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
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        // The slot hitbox already includes the camera transform, centering and scroll.
        let studio = cx.entity();
        let slot = target.slot.clone();
        let drop_slot = slot.clone();
        element
            .drag_over::<DragNode>(move |style, drag, _, c| {
                if studio.read(c).valid_reorder(drag, &slot, c) {
                    style
                        .bg(rgb(theme.selection))
                        .border_color(rgb(theme.accent))
                } else {
                    style
                }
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
        d.selected = Some(press.source.node_id.clone());
        if let Err(error) = d.move_action(&press.source, slot) {
            d.selected = press.selection;
            self.set_status(error, true);
        } else {
            self.focus_selection(w, c);
            self.set_status(
                self.locale
                    .label(["Moved action · Ctrl+Z", "Đã di chuyển hành động · Ctrl+Z"]),
                false,
            );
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
        for view in ["alt-1 f", "alt-2 f", "alt-3"] {
            cx.simulate_resize(size(
                px(911.),
                px(if view == "alt-3" { 768. } else { 512. }),
            ));
            cx.run_until_parked();
            cx.simulate_keystrokes(view);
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
                    // GPUI test windows are inactive. Exercise the active drop path directly.
                    s.finish_reorder(&drag, &slot, w, c);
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
