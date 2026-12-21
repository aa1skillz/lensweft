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
    pub(super) const NUMBER_GUTTER: f32 = 24.;

    // Reserve space for the existing row padding, number, icon and title.
    // This caps only the extra indent; the row's own flex layout is unchanged.
    const ROW_RESERVE: f32 = 132.;

    pub(super) fn root(pane_width: i32) -> Self {
        Self {
            offset: 0.,
            depth: 0,
            step: if pane_width > 520 { 16. } else { 12. },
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

    pub(super) fn guides(self) -> impl Iterator<Item = f32> {
        (0..self.depth)
            .map(move |depth| (depth as f32 + 0.5) * self.step)
            .take_while(move |position| *position < self.offset)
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
        for (width, expected) in [(519, 96.), (520, 96.), (521, 128.)] {
            assert_eq!(at(width, 0), 0.);
            assert_eq!(at(width, 8), expected);
        }
        assert_eq!(at(352, 30), 180.);
        assert_eq!(at(172, 30), 0.);
        assert_eq!(at(0, 30), 0.);
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
mod mounted {
    use super::super::{Document, Draft, Studio, View, bind_keys};
    use super::Indent;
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
            [(1155., 519, 96.), (1156., 520, 96.), (1157., 521, 128.)]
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
            assert_eq!(first.left(), nested.left(), "R3 fixed number gutter");
            assert_eq!(first.size.width, px(Indent::NUMBER_GUTTER));
            assert_eq!(first.size.height, nested.size.height);
            test.update(|w, c| {
                let s = studio.read(c);
                let shell = s.measure_shell(w, c.text_scale_factor(), "");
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
}
