//! Session-only navigation in Steps order, independent of layout and zoom.
use super::*;
use lensweft_editor::Id;

type Step<'a> = (&'a Id, Option<&'a Id>);

fn collect<'a>(nodes: &'a [Node], parent: Option<&'a Id>, out: &mut Vec<Step<'a>>) {
    for node in nodes {
        out.push((node.id(), parent));
        if let Node::If {
            id,
            then_body,
            else_body,
            ..
        } = node
        {
            // This is the editor's structural order, not an execution trace.
            collect(then_body, Some(id), out);
            collect(else_body, Some(id), out);
        }
    }
}

fn destination<'a>(nodes: &'a [Node], anchor: Option<&Id>, key: &str) -> Option<&'a Id> {
    let mut steps = Vec::new();
    collect(nodes, None, &mut steps);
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

impl Studio {
    pub(super) fn navigate_nodes(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = e.keystroke.key.as_str();
        if e.keystroke.modifiers != Default::default()
            || !matches!(key, "up" | "down" | "left" | "right" | "home" | "end")
            || self.blocked(cx)
            || self.workbench.drawer.is_some()
            || self.workbench.drag.is_some()
            || self.navigation.pan.is_some()
            || self.navigation.space
            || self.library_pressed
            || self.reorder.is_some()
            || cx.has_active_drag()
        {
            return false;
        }
        let Some(draft) = self.document.editable_mut() else {
            return false;
        };
        // Tab moves focus independently of selection. A gap, input, panel or
        // toolbar control must never navigate from a different selected node.
        let controls = self.canvas_controls.borrow();
        let anchor = if self.focus.is_focused(window) {
            draft.selected.as_ref()
        } else {
            let Some(id) = controls
                .values()
                .find(|item| item.drawn && item.focus.is_focused(window))
                .and_then(|item| item.node.as_ref())
            else {
                return false;
            };
            Some(id)
        };
        // Always resolve from the current document, including after Undo.
        let Some(id) = destination(draft.document().body(), anchor, key) else {
            return false;
        };
        let Some(target) = controls
            .get(&format!("node-{}", id.as_str()))
            .filter(|item| item.drawn)
            .cloned()
        else {
            return false;
        };
        draft.selected = Some(id.clone());
        drop(controls);
        // No structural edit: like Tab, the current bounds are already valid.
        // Reveal now; a deferred scroll could lag behind repeated key presses.
        window.focus(&target.focus, cx);
        self.reveal(target.bounds.get(), window);
        cx.notify();
        true
    }
}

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
        let go = |s: &str, key: &str| destination(&nodes, Some(&id(s)), key).map(Id::as_str);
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
        assert_eq!(destination(&[], None, "end"), None);
        assert_eq!(destination(&nodes, None, "down"), Some(&id("outer")));
        assert_eq!(destination(&nodes, None, "up"), Some(&id("after")));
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
