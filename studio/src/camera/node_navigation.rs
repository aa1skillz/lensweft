//! Navigate in Steps order or reorder an action inside its own sequence.
use super::*;
use crate::graph::Folds;
use gpui::Modifiers;
use lensweft_editor::Id;

type Step<'a> = (&'a Id, Option<&'a Id>);

fn collect<'a>(nodes: &'a [Node], folds: &Folds, parent: Option<&'a Id>, out: &mut Vec<Step<'a>>) {
    let mut next = 0;
    while let Some(node) = nodes.get(next) {
        next += 1;
        out.push((node.id(), parent));
        if let Some((_, length, true)) = folds.starts(node) {
            next += length - 1;
            continue;
        }
        if folds.holds(node) {
            continue;
        }
        // This is the editor's structural order, not an execution trace.
        for (_, nodes) in node.arms() {
            collect(nodes, folds, Some(node.id()), out);
        }
    }
}

fn destination<'a>(
    nodes: &'a [Node],
    folds: &Folds,
    anchor: Option<&Id>,
    key: &str,
) -> Option<&'a Id> {
    let mut steps = Vec::new();
    collect(nodes, folds, None, &mut steps);
    match (key, anchor) {
        ("home", _) | ("down", None) => Some(steps.first()?.0),
        ("end", _) | ("up", None) => Some(steps.last()?.0),
        (key, Some(id)) => {
            let i = steps.iter().position(|step| step.0 == id)?;
            match key {
                "up" => Some(steps[i.checked_sub(1)?].0),
                "down" => Some(steps.get(i + 1)?.0),
                "left" => steps[i].1,
                "right" => steps
                    .get(i + 1)
                    .filter(|step| step.1 == Some(id))
                    .map(|step| step.0),
                _ => None,
            }
        }
        _ => None,
    }
}

fn sequence_peer(draft: &Draft, anchor: &Id, forward: bool) -> Option<Id> {
    let scope = draft.sequence_edge(anchor, false)?.scope;
    let seq = if scope.is_empty() {
        draft.root()
    } else {
        containing_block(draft, &scope)?
    };
    let item = seq.nodes.iter().position(|node| node.id() == anchor)?;
    let next = if forward {
        item + 1
    } else {
        item.checked_sub(1)?
    };
    Some(seq.nodes.get(next)?.id().clone())
}

/// The last step that a screen of the list reaches from this one.
fn page_away(
    controls: &HashMap<String, CanvasControl>,
    anchor: Option<&Id>,
    screen: Bounds<Pixels>,
    down: bool,
) -> Option<Id> {
    let from = controls
        .get(&format!("node-{}", anchor?.as_str()))?
        .bounds
        .get();
    // One row stays in view, to go on reading from.
    let page = (screen.size.height - from.size.height).max(from.size.height);
    let away = |card: &CanvasControl| {
        let way = card.bounds.get().top() - from.top();
        if down { way } else { -way }
    };
    controls
        .values()
        .filter(|card| card.drawn && card.node.is_some())
        .filter(|card| away(card) > px(0.) && away(card) <= page)
        .max_by(|a, b| f32::from(away(a)).total_cmp(&f32::from(away(b))))?
        .node
        .clone()
}

impl Studio {
    pub(super) fn navigate_nodes(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = e.keystroke.key.as_str();
        let modifiers = e.keystroke.modifiers;
        let edge = matches!(key, "home" | "end")
            && (modifiers == Modifiers::control() || modifiers == Modifiers::alt());
        let peer = matches!(key, "up" | "down") && modifiers == Modifiers::control();
        let page = matches!(key, "pageup" | "pagedown")
            && self
                .document
                .editable()
                .is_some_and(|draft| draft.view == View::Steps);
        if (!edge && !peer && modifiers != Modifiers::default())
            || !(page || matches!(key, "up" | "down" | "left" | "right" | "home" | "end"))
            || self.blocked(cx)
            || self.workbench.drawer.is_some()
            || self.workbench.drag.is_some()
            || self.navigation.pan.is_some()
            // An in-flight native gesture owns its viewport. Don't move
            // the selected card under a pose that the pinch can restore.
            || self.navigation.pinch.is_some()
            || self.navigation.space
            || self.library_pressed
            || self.reorder.is_some()
            || cx.has_active_drag()
            || (peer && !self.reveal_transfer_available(window, cx))
        {
            return false;
        }
        let can_remember_parent = key == "left"
            && modifiers == Modifiers::default()
            && self.reveal_transfer_available(window, cx);
        let Some(draft) = self.document.editable_mut() else {
            return false;
        };
        // Tab moves focus independently of selection. A gap, input, panel or
        // toolbar control must never navigate from a different selected node.
        let controls = self.canvas_controls.borrow();
        let anchor = if self.focus.is_focused(window) {
            // The peer shortcut is owned only by an actual focused card.
            if peer {
                return false;
            }
            draft.selected.as_ref()
        } else {
            let Some(id) = controls
                .values()
                .find(|item| {
                    item.drawn
                        && item.focus.is_focused(window)
                        && (!peer || item.focus.is_rendered(window))
                })
                .and_then(|item| item.node.as_ref())
            else {
                return false;
            };
            Some(id)
        };
        if modifiers == Modifiers::default()
            && let Some(id) = anchor.cloned()
            && let Some(fold) = draft.fold_key(&id, key)
        {
            drop(controls);
            // A key held down moves along. It does not fold its way out.
            if !e.is_held {
                self.fold_card(&id, fold, window, cx);
            }
            return true;
        }
        // Always resolve from the current document, including after Undo.
        let id = if edge {
            let at_end = key == "end";
            let Some(slot) = anchor.and_then(|id| draft.sequence_edge(id, at_end)) else {
                return false;
            };
            if modifiers == Modifiers::alt() {
                // Navigation may start from a tabbed-to node. Edits require
                // selection and focus to agree, just like Alt+Up/Down.
                if e.is_held || anchor != draft.selected.as_ref() {
                    return false;
                }
                let Some(action) = draft.action_target().filter(|t| t.accepts_gap(&slot)) else {
                    return false;
                };
                drop(controls);
                match draft.move_action(&action, &slot) {
                    Ok(()) => {
                        self.focus_selection(window, cx);
                        let label = if at_end {
                            Msg::MoveLater
                        } else {
                            Msg::MoveEarlier
                        };
                        self.set_status(format!("{} · Ctrl+Z", self.locale.label(label)), false);
                    }
                    Err(error) => self.report_step_edit_refusal(error),
                }
                cx.notify();
                return true;
            }
            // An outer gap has only one neighbor, even beside a nested If.
            slot.left.or(slot.right)
        } else if peer {
            window.prevent_default();
            anchor.and_then(|id| sequence_peer(draft, id, key == "down"))
        } else if page {
            page_away(&controls, anchor, self.scroll.bounds(), key == "pagedown")
        } else {
            self.steps_scroll_rows
                .borrow()
                .as_ref()
                .and_then(|rows| {
                    rows.destination(
                        &self.document_session,
                        draft,
                        self.scroll.children_count(),
                        anchor,
                        key,
                    )
                })
                .unwrap_or_else(|| {
                    destination(draft.document().body(), &draft.folds(), anchor, key).cloned()
                })
        };
        let Some(id) = id else {
            // An authored sequence boundary must not fall through to normal
            // traversal, an ancestor, a gap, or the opposite arm.
            return peer;
        };
        let Some(target) = controls
            .get(&format!("node-{}", id.as_str()))
            .filter(|item| {
                let bounds = item.bounds.get();
                item.drawn
                    && (!peer
                        || (item.node.as_ref() == Some(&id)
                            && item.focus.is_rendered(window)
                            && !bounds.is_empty()
                            && [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()]
                                .into_iter()
                                .all(|edge| f32::from(edge).is_finite())))
            })
            .cloned()
        else {
            return peer;
        };
        let return_child = (can_remember_parent && target.focus.is_rendered(window))
            .then(|| {
                let child = anchor?;
                let card = controls.get(&format!("node-{}", child.as_str()))?;
                (card.drawn && card.focus.is_focused(window) && card.focus.is_rendered(window))
                    .then(|| child.clone())
            })
            .flatten();
        draft.selected = Some(id.clone());
        draft.additional_steps.clear();
        draft.choose_folded_whole();
        drop(controls);
        if let Some(child) = return_child {
            self.remember_branch_caller(child, id.clone());
        } else {
            self.retire_branch_caller();
        }
        if peer {
            self.navigation.parent_reveal.retire();
            self.navigation.reveal_journey = None;
        }
        // No structural edit: like Tab, the current bounds are already valid.
        // Reveal now; a deferred scroll could lag behind repeated key presses.
        window.focus(&target.focus, cx);
        if !self.reveal_indexed_steps_row(&id, window) {
            self.reveal(target.bounds.get(), window);
        }
        cx.notify();
        true
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "sequence_peer_test.rs"]
mod peer_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[test]
    fn structural_order_includes_inactive_and_empty_branches() {
        fn id(s: &str) -> Id {
            Id::new(s).unwrap()
        }
        let leaf = |s| Node::Action {
            id: id(s),
            action: Action::Log {
                message: "same".into(),
            },
        };
        let nodes = [
            Node::If {
                id: id("outer"),
                condition: false,
                then_body: vec![Node::If {
                    id: id("inner"),
                    condition: true,
                    then_body: vec![],
                    else_body: vec![leaf("deep")],
                }],
                else_body: vec![leaf("alternative")],
            },
            leaf("after"),
        ];
        let go = |s: &str, key: &str| {
            destination(&nodes, &Folds::default(), Some(&id(s)), key).map(Id::as_str)
        };
        assert_eq!(go("outer", "right"), Some("inner"));
        assert_eq!(go("inner", "right"), Some("deep"));
        assert_eq!(go("deep", "down"), Some("alternative"));
        assert_eq!(go("alternative", "up"), Some("deep"));
        assert_eq!(go("alternative", "left"), Some("outer"));
        assert_eq!(go("deep", "left"), Some("inner"));
        assert_eq!(go("alternative", "down"), Some("after"));
        assert_eq!(go("alternative", "right"), None);
        assert_eq!(go("after", "left"), None);
        assert_eq!(go("after", "down"), None);
        assert_eq!(go("outer", "up"), None);
        assert_eq!(go("gone", "down"), None);
        assert_eq!(destination(&[], &Folds::default(), None, "end"), None);
        assert_eq!(
            destination(&nodes, &Folds::default(), None, "down"),
            Some(&id("outer"))
        );
        assert_eq!(
            destination(&nodes, &Folds::default(), None, "up"),
            Some(&id("after"))
        );
    }

    #[gpui::test]
    fn arrows_follow_steps_across_views_without_editing(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(640.), px(430.)));
        cx.run_until_parked();
        for view in ["alt-1", "alt-2", "alt-3"] {
            cx.simulate_keystrokes(view);
            let before = studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                (
                    d.document().clone(),
                    d.editor().history_state(),
                    d.is_dirty(),
                )
            });
            for (keys, expected) in [
                ("home", "intake"),
                ("down", "intake_valid"),
                ("right", "accepted"),
                ("down", "review"),
                ("left", "intake_valid"),
                ("end", "review"),
                ("up", "accepted"),
            ] {
                cx.simulate_keystrokes(keys);
                cx.run_until_parked();
                cx.update(|window, c| {
                    let s = studio.read(c);
                    let d = s.document.editable().unwrap();
                    assert_eq!(
                        d.selected.as_ref().unwrap().as_str(),
                        expected,
                        "{view} {keys}"
                    );
                    assert_eq!(d.document(), &before.0);
                    assert_eq!(d.editor().history_state(), before.1);
                    assert_eq!(d.is_dirty(), before.2);
                    assert_eq!(d.editor().undo_depth(), 0);
                    let controls = s.canvas_controls.borrow();
                    let item = &controls[&format!("node-{expected}")];
                    assert!(item.focus.is_focused(window));
                    assert!(
                        s.scroll.bounds().contains(&item.bounds.get().center()),
                        "{view} {keys}: {:?}, viewport {:?}, offset {:?}",
                        item.bounds.get(),
                        s.scroll.bounds(),
                        s.scroll.offset()
                    );
                });
            }
        }
    }

    #[gpui::test]
    fn sequence_edges_follow_the_focused_branch_in_all_views(cx: &mut TestAppContext) {
        cx.update(|app| {
            bind_keys(app);
            crate::input::bind_keys(app);
        });
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(800.), px(460.)));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("siblings.lwflow");
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/typed-provenance.lwflow");
        std::fs::copy(sample, &path).unwrap();
        studio.update_in(cx, |s, w, c| {
            s.load_fixture(path.clone(), w, c);
            c.notify();
        });
        cx.run_until_parked();
        // A structural If is a navigation destination, not a movable action.
        // The lone Else action is already at both edges.
        cx.simulate_keystrokes("alt-3 home ctrl-end alt-home");
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "review");
            assert!(!d.editor().can_undo());
        });
        cx.simulate_keystrokes("end alt-home alt-end");
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "sanitize");
            assert!(!d.editor().can_undo());
        });
        cx.simulate_keystrokes("a l o g enter x enter end a l o g enter y enter end");
        let (original, last) = studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.editor().undo_depth(), 2);
            (d.document().clone(), d.selected.clone().unwrap())
        });
        for view in ["alt-1", "alt-2", "alt-3"] {
            cx.simulate_keystrokes(view);
            cx.simulate_keystrokes("end ctrl-home");
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert_eq!(d.document(), &original);
                assert_eq!(d.selected.as_ref().unwrap().as_str(), "sanitize");
                let controls = s.canvas_controls.borrow();
                let target = &controls["node-sanitize"];
                assert!(target.focus.is_focused(w));
                assert!(s.scroll.bounds().contains(&target.bounds.get().center()));
            });
            cx.simulate_keystrokes("ctrl-end");
            studio.read_with(cx, |s, _| {
                let d = s.document.editable().unwrap();
                assert_eq!(d.selected.as_ref(), Some(&last));
                assert_eq!(d.editor().undo_depth(), 2);
            });
        }

        cx.simulate_keystrokes("ctrl-home alt-end alt-end");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            let mut expected = original.body().to_vec();
            let Node::If { else_body, .. } = &mut expected[1] else {
                panic!()
            };
            else_body.rotate_left(1);
            assert_eq!(d.document().body(), expected);
            assert_eq!(d.document().variables(), original.variables());
            assert_eq!(d.editor().undo_depth(), 3);
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "sanitize");
            let controls = s.canvas_controls.borrow();
            let target = &controls["node-sanitize"];
            assert!(target.focus.is_focused(w));
            assert!(s.scroll.bounds().contains(&target.bounds.get().center()));
        });
        cx.simulate_keystrokes("alt-2 ctrl-z");
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.document().body(), original.body());
            assert_eq!(d.document().revision(), original.revision() + 2);
            assert_eq!(d.editor().undo_depth(), 2);
        });
        cx.simulate_keystrokes("end alt-home ctrl-s");
        cx.run_until_parked();
        let reopened = Document::open(path).unwrap();
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            let mut expected = original.body().to_vec();
            let Node::If { else_body, .. } = &mut expected[1] else {
                panic!()
            };
            else_body.rotate_right(1);
            assert_eq!(d.document().body(), expected);
            assert_eq!(d.selected.as_ref(), Some(&last));
            assert_eq!(d.editor().undo_depth(), 3);
            assert!(!d.is_dirty());
            let saved = reopened.editable().unwrap();
            assert_eq!(saved.document(), d.document());
            assert_eq!(saved.editor().orientation(), Orientation::Horizontal);
            assert!(saved.selected.is_none() && !saved.editor().can_undo());
        });
    }

    #[gpui::test]
    fn sequence_edges_do_not_edit_from_stale_focus_or_an_overlay(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.run_until_parked();
        for key in ["node-accepted", "insert/intake_valid/then/~"] {
            cx.update(|w, c| {
                let focus = studio.read(c).canvas_controls.borrow()[key].focus.clone();
                w.focus(&focus, c);
            });
            cx.simulate_keystrokes("alt-end");
        }
        cx.simulate_keystrokes("ctrl-home ctrl-end");
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "intake");
            assert!(!d.editor().can_undo());
        });
        cx.update(|w, c| w.focus(&studio.read(c).focus.clone(), c));
        studio.update(cx, |s, _| s.file_busy = true);
        cx.simulate_keystrokes("alt-end");
        studio.update(cx, |s, _| s.file_busy = false);
        cx.simulate_keystrokes("ctrl-alt-end a alt-end ctrl-end");
        studio.read_with(cx, |s, _| {
            assert!(s.picker.is_some());
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "intake");
            assert!(!d.is_dirty() && !d.editor().can_undo());
        });
    }

    #[gpui::test]
    fn navigation_uses_focus_and_leaves_overlays_and_gaps_alone(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(1600.), px(1000.)));
        cx.run_until_parked();
        let focus = |cx: &mut gpui::VisualTestContext, key: &str| {
            cx.update(|w, c| {
                let f = studio.read(c).canvas_controls.borrow()[key].focus.clone();
                w.focus(&f, c);
            });
        };
        focus(cx, "insert/intake_valid/then/~");
        cx.simulate_keystrokes("end");
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "intake");
        });
        focus(cx, "node-accepted");
        cx.simulate_keystrokes("down");
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.document
                    .editable()
                    .unwrap()
                    .selected
                    .as_ref()
                    .unwrap()
                    .as_str(),
                "review"
            );
        });
        cx.simulate_keystrokes("a home down");
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.picker.as_ref().unwrap().target.key(),
                "insert/intake_valid/else/review"
            );
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "review");
            assert!(!d.is_dirty());
        });
        cx.simulate_keystrokes("escape delete");
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.editor().undo_depth(), 1);
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "intake_valid");
        });
        cx.simulate_keystrokes("end");
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.document
                    .editable()
                    .unwrap()
                    .selected
                    .as_ref()
                    .unwrap()
                    .as_str(),
                "accepted"
            );
        });
        cx.simulate_keystrokes("ctrl-z end");
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "review");
            assert_eq!(d.document().body(), Draft::sample().document().body());
            assert!(!d.is_dirty() && !d.editor().can_undo());
        });
    }
}
