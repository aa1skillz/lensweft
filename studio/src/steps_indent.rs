//! Responsive visual offset for the incumbent Steps tree, independent of its AST.

#[derive(Clone, Copy)]
pub(super) struct Indent {
    offset: f32,
    depth: usize,
    step: f32,
    limit: f32,
}

impl Indent {
    pub(super) const SIDE_INSET: f32 = 20.;
    /// Left of a row of the main way: its rail and some air.
    pub(super) const GUTTER: f32 = 28.;
    /// Where the rail of the main way lies.
    const RAIL: f32 = 12.;
    const STEP: f32 = 24.;

    // Reserve space for the existing row padding, number, icon and title.
    // This caps only the extra indent; the row's own flex layout is unchanged.
    const ROW_RESERVE: f32 = 188.;

    pub(super) fn root(pane_width: i32) -> Self {
        Self {
            offset: 0.,
            depth: 0,
            step: Self::STEP,
            limit: (pane_width as f32 - 2. * Self::SIDE_INSET - Self::ROW_RESERVE).max(0.),
        }
    }

    pub(super) fn child(self) -> Self {
        Self {
            offset: (self.offset + self.step).min(self.limit),
            depth: self.depth + 1,
            ..self
        }
    }

    pub(super) fn depth(self) -> usize {
        self.depth
    }

    /// Where the rail of this level lies, from the left edge of the list.
    pub(super) fn rail(self) -> f32 {
        Self::RAIL + self.offset
    }

    /// Where the rows of this level start.
    pub(super) fn start(self) -> f32 {
        Self::GUTTER + self.offset
    }

    pub(super) fn offset(self) -> f32 {
        self.offset
    }
}

#[cfg(test)]
mod tests {
    use super::Indent;

    #[test]
    fn r3_steps_indent_uses_physical_band_and_preserves_row_space() {
        let at = |width, depth| {
            (0..depth)
                .fold(Indent::root(width), |indent, _| indent.child())
                .offset()
        };
        for (width, expected) in [(519, 192.), (520, 192.), (521, 192.)] {
            assert_eq!(at(width, 0), 0.);
            assert_eq!(at(width, 8), expected);
        }
        assert_eq!(at(352, 30), 124.);
        assert_eq!(at(172, 30), 0.);
        assert_eq!(at(0, 30), 0.);
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
mod mounted {
    use super::super::{Document, Draft, Studio, View, bind_keys};
    use crate::catalog::Locale;
    use gpui::{TestAppContext, px, size};
    use lensweft_editor::{
        Action, EditorSession, Id, Node, WorkflowDocument, workflow::WorkflowDraft,
    };

    #[gpui::test]
    fn r3_steps_indents_existing_rows_at_519_520_and_521_dip(cx: &mut TestAppContext) {
        cx.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
        });
        let make_step = |name: &str| Node::Action {
            id: Id::new(name).unwrap(),
            action: Action::Log {
                message: "Kiểm tra tình trạng chứng từ của quy trình".into(),
            },
        };
        let mut deep = make_step("steps-indent-deep");
        for n in (0..8).rev() {
            deep = Node::If {
                id: Id::new(&format!("steps-indent-if-{n}")).unwrap(),
                condition: true,
                then_body: vec![deep],
                else_body: vec![],
            };
        }
        let doc = WorkflowDocument::new(
            Id::new("steps-indent-r3").unwrap(),
            0,
            vec![make_step("steps-indent-shallow"), deep],
        )
        .unwrap();
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        studio.update_in(test, |s, w, c| {
            let mut draft = Draft::new(WorkflowDraft::new(
                "Bố cục các bước",
                EditorSession::new(doc),
            ));
            draft.select_view(View::Steps);
            s.locale = Locale::Vi;
            s.apply_theme(true, c);
            s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
            w.activate_window();
        });
        let snapshot = |s: &Studio| {
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                draft.selected.clone(),
                draft.is_dirty(),
            )
        };
        test.simulate_accessibility_activation();
        let original = studio.read_with(test, |s, _| snapshot(s));
        for (outer, pane_width, indent) in
            [(1109., 519, 192.), (1110., 520, 192.), (1111., 521, 192.)]
        {
            test.simulate_resize(size(px(outer), px(1240.)));
            test.run_until_parked();
            test.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
            let first = test
                .debug_bounds("steps-number-steps-indent-shallow")
                .unwrap();
            let nested = test.debug_bounds("steps-number-steps-indent-deep").unwrap();
            // The number stands in its row, so it moves in with the branch.
            assert_eq!(nested.left() - first.left(), px(indent));
            assert_eq!(first.size.height, nested.size.height);
            test.update(|w, c| {
                let s = studio.read(c);
                let shell = s.measure_shell(w, c.text_scale_factor());
                let pane = s.scroll.bounds();
                assert_eq!(shell.layout.canvas.w, pane_width);
                assert_eq!(pane.size.width, px(pane_width as f32));
                assert_eq!(s.scroll.max_offset().x, px(0.));
                let rows = s.canvas_controls.borrow();
                let shallow = rows["node-steps-indent-shallow"].bounds.get();
                let deep = rows["node-steps-indent-deep"].bounds.get();
                assert!(shallow.size.width > px(0.) && deep.size.width >= px(132.));
                assert!(deep.right() <= pane.right());
                assert_eq!(deep.left() - shallow.left(), px(indent));
                assert!(s.document.editable().unwrap().view == View::Steps);
                assert_eq!(snapshot(s), original);
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = tree["nodes"].as_object().unwrap();
                for (row, depth) in [(1, 1), (10, 9)] {
                    let start = s
                        .locale
                        .format(crate::catalog::Pattern::StepPosition { row });
                    assert!(
                        nodes.values().any(|node| {
                            node["aria"]["label"]
                                .as_str()
                                .is_some_and(|label| label.starts_with(&format!("{start}.")))
                                && node["aria"]["level"] == depth
                        }),
                        "accessible Steps level {depth}"
                    );
                }
            });
        }
    }

    #[gpui::test]
    fn r3_steps_long_authored_titles_wrap_without_moving_compact_geometry(cx: &mut TestAppContext) {
        use lensweft_editor::workflow::{OpenedWorkflow, decode};

        cx.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
        });
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        for (locale, title) in [
            (
                Locale::En,
                "Compare the purchase order quantities with the latest supplier confirmation before approving the exception",
            ),
            (
                Locale::Vi,
                "Đối chiếu số lượng trên đơn mua hàng với xác nhận mới nhất của nhà cung cấp trước khi duyệt ngoại lệ",
            ),
        ] {
            let action = |name: &str| Node::Action {
                id: Id::new(name).unwrap(),
                action: Action::Log {
                    message: "Synthetic fixture".into(),
                },
            };
            let doc = WorkflowDocument::new(
                Id::new("wrapped-step-titles").unwrap(),
                0,
                vec![Node::If {
                    id: Id::new("condition").unwrap(),
                    condition: true,
                    then_body: vec![action("long-title"), action("next-step")],
                    else_body: vec![],
                }],
            )
            .unwrap();
            let source = WorkflowDraft::new("Fixture", EditorSession::new(doc));
            let mut wire: serde_json::Value =
                serde_json::from_slice(&source.to_bytes().unwrap()).unwrap();
            wire["body"][0]["then"][0]["label"] = serde_json::json!(title);
            let OpenedWorkflow::Editable(source) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("expected editable synthetic workflow");
            };
            studio.update_in(test, |s, w, c| {
                let mut draft = Draft::new(source);
                draft.select_view(View::Steps);
                s.locale = locale;
                s.comfortable = true;
                s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
                w.activate_window();
            });
            test.simulate_resize(size(px(1155.), px(960.)));
            test.simulate_accessibility_activation();
            let before = studio.read_with(test, |s, _| {
                let draft = s.document.editable().unwrap();
                (draft.workflow_bytes(), draft.editor().history_state())
            });
            let measure = |test: &mut gpui::VisualTestContext| {
                test.run_until_parked();
                test.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
                let title = test.debug_bounds("steps-title-long-title").unwrap();
                let row = studio.read_with(test, |s, _| {
                    s.canvas_controls.borrow()["node-long-title"].bounds.get()
                });
                assert!(title.top() >= row.top() && title.bottom() <= row.bottom());
                (title.size.height, row.size.height)
            };
            assert_eq!(measure(test), (px(32.), px(46.)));

            test.simulate_keystrokes("alt-1 alt-3 home right");
            studio.read_with(test, |s, _| {
                assert_eq!(
                    s.document
                        .editable()
                        .unwrap()
                        .selected
                        .as_ref()
                        .map(Id::as_str),
                    Some("long-title")
                );
            });
            test.simulate_keystrokes("ctrl-down");
            studio.read_with(test, |s, _| {
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.selected.as_ref().map(Id::as_str), Some("next-step"));
                assert_eq!(
                    before,
                    (draft.workflow_bytes(), draft.editor().history_state())
                );
            });

            studio.update_in(test, |s, _, c| {
                s.comfortable = false;
                c.notify();
            });
            let (title, gutter) = measure(test);
            assert_eq!(title, px(18.));
            assert_eq!(gutter, px(38.));
        }
    }
}
