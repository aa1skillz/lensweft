//! Stable, flat authored Steps row projection, independent of GPUI elements.
//! The native renderer retains all controls until the virtual-list reveal
//! contract is ready; each row has a canonical identity independent of index.
use super::{Branch, Node, Sequence, Target, steps_fold, steps_indent::Indent};
use crate::catalog::Msg;
use crate::graph::Folds;
use lensweft_editor::workflow::StepBlock;

pub(super) enum Row<'a> {
    Slot {
        target: Target,
        level: Indent,
        /// After the last step of its branch.
        last: bool,
        /// The step above ends with a branch.
        below_branch: bool,
        rails: Rails<'a>,
    },
    Node {
        node: &'a Node,
        scope: Msg,
        parent: Option<lensweft_editor::Id>,
        level: Indent,
        ordinal: usize,
        rails: Rails<'a>,
    },
    Heading {
        sequence: Sequence<'a>,
        level: Indent,
        rails: Rails<'a>,
    },
    /// The name of a block. Its steps follow, unless it is folded.
    Block {
        block: StepBlock,
        folded: bool,
        steps: &'a [Node],
        parent: Option<lensweft_editor::Id>,
        level: Indent,
        ordinal: usize,
        rails: Rails<'a>,
    },
}

/// What a rail says at one place.
#[derive(Clone, Copy)]
pub(super) enum Carries<'a> {
    /// What this step puts out, as on the canvas.
    From(&'a Node),
    Branch,
    /// It only passes a branch on the way to the next step.
    Nothing,
}

/// The rails beside one row, each from its outermost level inwards.
#[derive(Clone, Default)]
pub(super) struct Rails<'a> {
    /// Rails of the levels around this one that go on below it.
    pub(super) passing: Vec<Indent>,
    /// The rail of this level above and below the middle of the row.
    pub(super) above: Option<Carries<'a>>,
    pub(super) below: Option<Carries<'a>>,
}

impl Row<'_> {
    pub(super) fn level(&self) -> Indent {
        match self {
            Self::Slot { level, .. } | Self::Node { level, .. } | Self::Block { level, .. } => {
                *level
            }
            Self::Heading { level, .. } => level.child(),
        }
    }

    pub(super) fn key(&self) -> String {
        match self {
            Self::Slot { target, .. } => format!("steps-row-{}", target.key()),
            Self::Node { node, .. } => format!("steps-row-node-{}", node.id().as_str()),
            Self::Block { block, .. } => format!("steps-row-block-{}", block.id.as_str()),
            Self::Heading { sequence, .. } => {
                let step = sequence
                    .scope
                    .last()
                    .expect("branch heading has canonical parent");
                let arm = match step.branch {
                    Branch::Body => "body",
                    Branch::Then => "then",
                    Branch::Else => "else",
                    Branch::Try => "try",
                    Branch::Catch => "catch",
                };
                format!("steps-row-branch-{}-{arm}", step.parent.as_str())
            }
        }
    }
}

/// The steps inside a folded one keep their numbers, only their rows are away.
pub(super) fn rows<'a>(root: Sequence<'a>, folds: &Folds, level: Indent) -> Vec<Row<'a>> {
    fn collect<'a>(
        sequence: Sequence<'a>,
        folds: &Folds,
        level: Indent,
        passing: &[Indent],
        ordinal: &mut usize,
        out: &mut Vec<Row<'a>>,
    ) {
        let rails = |above, below| Rails {
            passing: passing.to_vec(),
            above,
            below,
        };
        let open = |node: &Node| steps_fold::holds_steps(node) && !folds.holds(node);
        // Inside a branch the rail keeps the colour of the branch.
        let within = !sequence.scope.is_empty();
        let mut incoming = within.then_some(Carries::Branch);
        let outer = (level, passing);
        let (mut level, mut inner) = (level, passing.to_vec());
        let mut until = usize::MAX;
        let mut next = 0;
        while let Some(node) = sequence.nodes.get(next) {
            let gap = next;
            next += 1;
            if gap == until {
                // The line goes on beside the block that ended.
                (level, inner, until) = (outer.0, outer.1.to_vec(), usize::MAX);
            }
            let rails = |above, below| Rails {
                passing: inner.clone(),
                above,
                below,
            };
            out.push(Row::Slot {
                target: sequence.target(gap),
                level,
                last: false,
                below_branch: gap > 0 && open(&sequence.nodes[gap - 1]),
                rails: rails(incoming, incoming),
            });
            if let Some((at, length, folded)) = folds.starts(node) {
                let steps = &sequence.nodes[gap..gap + length];
                let followed = gap + length < sequence.nodes.len();
                let leaves = if within {
                    Carries::Branch
                } else {
                    Carries::From(&steps[length - 1])
                };
                out.push(Row::Block {
                    block: folds.blocks[at].0.clone(),
                    folded,
                    steps,
                    parent: sequence.scope.last().map(|step| step.parent.clone()),
                    level,
                    ordinal: *ordinal + 1,
                    rails: rails(incoming, (followed || !folded).then_some(leaves)),
                });
                if folded {
                    *ordinal += super::step_blocks::all_steps(steps);
                    incoming = Some(leaves);
                    next = gap + length;
                    continue;
                }
                inner.extend(followed.then_some(level));
                level = level.child();
                until = gap + length;
            }
            let rails = |above, below| Rails {
                passing: inner.clone(),
                above,
                below,
            };
            *ordinal += 1;
            let number = *ordinal;
            let arms: Vec<_> = if open(node) {
                node.arms().collect()
            } else {
                *ordinal += steps_fold::steps_inside(node);
                Vec::new()
            };
            let followed = gap + 1 < sequence.nodes.len();
            let leaves = if within || steps_fold::holds_steps(node) {
                Carries::Branch
            } else {
                Carries::From(node)
            };
            out.push(Row::Node {
                node,
                scope: sequence.name(),
                parent: sequence.scope.last().map(|step| step.parent.clone()),
                level,
                ordinal: number,
                rails: rails(incoming, (followed || !arms.is_empty()).then_some(leaves)),
            });
            incoming = Some(if arms.is_empty() {
                leaves
            } else {
                Carries::Nothing
            });
            let count = arms.len();
            for (index, (arm, nodes)) in arms.into_iter().enumerate() {
                let on = followed || index + 1 < count;
                out.push(Row::Heading {
                    sequence: sequence.branch(node.id(), arm, nodes),
                    level,
                    rails: rails(
                        Some(if index == 0 {
                            Carries::Branch
                        } else {
                            Carries::Nothing
                        }),
                        on.then_some(Carries::Nothing),
                    ),
                });
                let mut passing = inner.clone();
                passing.extend(on.then_some(level));
                collect(
                    sequence.branch(node.id(), arm, nodes),
                    folds,
                    level.child(),
                    &passing,
                    ordinal,
                    out,
                );
            }
        }
        out.push(Row::Slot {
            target: sequence.target(sequence.nodes.len()),
            level: outer.0,
            last: true,
            below_branch: false,
            // An empty branch leads to the place for its first step.
            rails: rails(incoming.filter(|_| sequence.nodes.is_empty()), None),
        });
    }
    let mut out = Vec::new();
    collect(root, folds, level, &[], &mut 0, &mut out);
    out
}

/// The two real sentinel children retain the original 12-DIP top and
/// bottom Steps padding, more while the closed panel stands there. Each projected row is a direct measured scroll child.
pub(super) struct ScrollRows {
    draft: super::DraftPin,
    indices: std::collections::HashMap<lensweft_editor::Id, NodeIndex>,
    ordered: Vec<lensweft_editor::Id>,
    count: usize,
    painted: std::rc::Rc<std::cell::Cell<bool>>,
}

struct NodeIndex {
    measured: usize,
    authored: usize,
    parent: Option<lensweft_editor::Id>,
}

impl ScrollRows {
    pub(super) fn new(draft: super::DraftPin, rows: &[Row<'_>]) -> Self {
        let mut ordered = Vec::new();
        let indices = rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                let (node, parent): (&Node, _) = match row {
                    Row::Node { node, parent, .. } => (node, parent),
                    // Its first step stands for a folded block.
                    Row::Block {
                        steps,
                        folded: true,
                        parent,
                        ..
                    } => (steps.first()?, parent),
                    _ => return None,
                };
                let id = node.id().clone();
                let authored = ordered.len();
                ordered.push(id.clone());
                Some((
                    id,
                    NodeIndex {
                        measured: index + 1,
                        authored,
                        parent: parent.clone(),
                    },
                ))
            })
            .collect();
        Self {
            draft,
            indices,
            ordered,
            count: rows.len() + 2,
            painted: Default::default(),
        }
    }
    pub(super) fn paint_receipt(&self) -> std::rc::Rc<std::cell::Cell<bool>> {
        self.painted.clone()
    }
    pub(super) fn index(&self, studio: &super::Studio, id: &lensweft_editor::Id) -> Option<usize> {
        if !self.painted.get()
            || !self.draft.matches(studio)
            || studio.scroll.children_count() != self.count
        {
            return None;
        }
        self.indices.get(id).map(|entry| entry.measured)
    }

    /// Nested Option distinguishes an unqualified/stale row map (legacy
    /// fallback) from a real navigation boundary (no destination).
    pub(super) fn destination(
        &self,
        session: &std::rc::Rc<()>,
        draft: &super::Draft,
        child_count: usize,
        anchor: Option<&lensweft_editor::Id>,
        key: &str,
    ) -> Option<Option<lensweft_editor::Id>> {
        if draft.view != super::View::Steps
            || !self.painted.get()
            || !self.draft.matches_draft(session, draft)
            || child_count != self.count
        {
            return None;
        }
        let next = match (key, anchor) {
            ("home", _) | ("down", None) => self.ordered.first(),
            ("end", _) | ("up", None) => self.ordered.last(),
            (key, Some(id)) => self.indices.get(id).and_then(|entry| match key {
                "up" => entry
                    .authored
                    .checked_sub(1)
                    .and_then(|i| self.ordered.get(i)),
                "down" => self.ordered.get(entry.authored + 1),
                "left" => entry.parent.as_ref(),
                "right" => self.ordered.get(entry.authored + 1).filter(|next| {
                    self.indices
                        .get(*next)
                        .is_some_and(|n| n.parent.as_ref() == Some(id))
                }),
                _ => None,
            }),
            _ => None,
        };
        Some(next.cloned())
    }
}

impl super::Studio {
    /// Use actual GPUI layout child bounds, not an offscreen card's cached
    /// focus-control rectangle. Rows still stay mounted in this first seam.
    pub(super) fn reveal_indexed_steps_row(
        &self,
        id: &lensweft_editor::Id,
        window: &mut gpui::Window,
    ) -> bool {
        use gpui::{point, px};
        if !self
            .document
            .editable()
            .is_some_and(|d| d.view == super::View::Steps)
        {
            return false;
        }
        let map = self.steps_scroll_rows.borrow();
        let Some(index) = map.as_ref().and_then(|m| m.index(self, id)) else {
            return false;
        };
        let Some(bounds) = self.scroll.bounds_for_item(index) else {
            return false;
        };
        let viewport = self.scroll.bounds();
        if bounds.is_empty() || viewport.is_empty() {
            return false;
        }
        let offset = self.scroll.offset();
        // GPUI 0.3 child bounds are captured before applying scroll offset.
        let top = bounds.top() + offset.y;
        let bottom = bounds.bottom() + offset.y;
        let padding = px(8.);
        let dy = if top < viewport.top() + padding {
            viewport.top() + padding - top
        } else {
            (viewport.bottom() - padding - bottom).min(px(0.))
        };
        let next = (offset.y + dy).clamp(-self.scroll.max_offset().y, px(0.));
        if next != offset.y {
            self.retire_focus_camera_return();
            self.scroll.set_offset(point(offset.x, next));
            window.refresh();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Document, Draft, Studio, View, bind_keys};
    use super::*;
    use crate::catalog::Locale;
    use gpui::{TestAppContext, px, size};
    use lensweft_editor::{Action, EditorSession, Id, WorkflowDocument, workflow::WorkflowDraft};
    use std::collections::HashSet;

    #[gpui::test]
    fn r4_flat_steps_projection_keeps_all_large_authored_row_ids_and_live_reveal(
        cx: &mut TestAppContext,
    ) {
        cx.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let step = |i| Node::Action {
            id: Id::new(&format!("flat-step-{i:03}")).unwrap(),
            action: Action::Log {
                message: "Authored action".into(),
            },
        };
        let fixture = WorkflowDocument::new(
            Id::new("flat-large-steps").unwrap(),
            0,
            vec![Node::If {
                id: Id::new("flat-controller").unwrap(),
                condition: true,
                then_body: (0..83).map(step).collect(),
                else_body: (83..96).map(step).collect(),
            }],
        )
        .unwrap();
        for (locale, width, height) in [(Locale::En, 1440., 900.), (Locale::Vi, 640., 430.)] {
            let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            test.simulate_resize(size(px(width), px(height)));
            test.simulate_accessibility_activation();
            studio.update_in(test, |s, w, c| {
                let mut d = Draft::new(WorkflowDraft::new(
                    "Flat Steps",
                    EditorSession::new(fixture.clone()),
                ));
                d.select_view(View::Steps);
                d.selected = Some(Id::new("flat-controller").unwrap());
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                s.replace_document(Document::Editable(Box::new(d)), "Fixture", w, c);
                w.activate_window();
            });
            test.run_until_parked();
            test.update(|w, c| w.draw(c).clear(c));
            let before = studio.read_with(test, |s, _| {
                let d = s.document.editable().unwrap();
                let projected = rows(d.root(), &Folds::default(), Indent::root(528));
                let keys: HashSet<_> = projected.iter().map(Row::key).collect();
                assert_eq!(keys.len(), projected.len());
                let authored: Vec<_> = projected
                    .iter()
                    .filter_map(|row| match row {
                        Row::Node { node, ordinal, .. } => Some((node.id().clone(), *ordinal)),
                        _ => None,
                    })
                    .collect();
                assert_eq!(authored.len(), 97);
                assert_eq!(
                    authored.last(),
                    Some(&(Id::new("flat-step-095").unwrap(), 97))
                );
                assert!(keys.contains("steps-row-branch-flat-controller-then"));
                assert!(keys.contains("steps-row-branch-flat-controller-else"));
                assert_eq!(
                    projected
                        .iter()
                        .filter(|r| matches!(r, Row::Slot { .. }))
                        .count(),
                    100
                );
                (d.workflow_bytes(), d.editor().history_state())
            });
            test.simulate_keystrokes("end");
            test.run_until_parked();
            test.update(|w, c| {
                w.simulate_next_frame(c);
                w.draw(c).clear(c);
            });
            test.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert_eq!(
                    d.selected.as_ref(),
                    Some(&Id::new("flat-step-095").unwrap())
                );
                let map = s.steps_scroll_rows.borrow();
                let index = map
                    .as_ref()
                    .and_then(|m| m.index(s, &Id::new("flat-step-095").unwrap()))
                    .expect("actual indexed scroll child");
                let row = s.scroll.bounds_for_item(index).unwrap();
                assert!(
                    s.scroll
                        .bounds()
                        .contains(&(row.center() + s.scroll.offset()))
                );
                let controls = s.canvas_controls.borrow();
                let tail = &controls["node-flat-step-095"];
                assert!(
                    tail.focus.is_focused(w)
                        && s.scroll.bounds().contains(&tail.bounds.get().center())
                );
                assert_eq!((d.workflow_bytes(), d.editor().history_state()), before);
            });
            let projected = test
                .debug_bounds("steps-row-node-flat-step-095")
                .expect("native rendered stable flat row");
            assert!(
                test.debug_bounds("steps-number-flat-step-095")
                    .unwrap()
                    .center()
                    .y
                    <= projected.bottom()
            );
            test.simulate_keystrokes("home");
            test.run_until_parked();
            test.update(|w, c| {
                w.simulate_next_frame(c);
                w.draw(c).clear(c);
            });
            test.update(|w, c| {
                let s = studio.read(c);
                let d = s.document.editable().unwrap();
                assert_eq!(
                    d.selected.as_ref(),
                    Some(&Id::new("flat-controller").unwrap())
                );
                let map = s.steps_scroll_rows.borrow();
                let index = map
                    .as_ref()
                    .and_then(|m| m.index(s, &Id::new("flat-controller").unwrap()))
                    .unwrap();
                let row = s.scroll.bounds_for_item(index).unwrap();
                assert!(
                    s.scroll
                        .bounds()
                        .contains(&(row.center() + s.scroll.offset()))
                );
                assert!(
                    s.canvas_controls.borrow()["node-flat-controller"]
                        .focus
                        .is_focused(w)
                );
            });
            for (keys, expected) in [
                ("right", "flat-step-000"),
                ("down", "flat-step-001"),
                ("left", "flat-controller"),
                ("end", "flat-step-095"),
                ("left", "flat-controller"),
            ] {
                test.simulate_keystrokes(keys);
                test.run_until_parked();
                test.update(|w, c| {
                    w.simulate_next_frame(c);
                    w.draw(c).clear(c);
                });
                test.update(|w, c| {
                    let s = studio.read(c);
                    let d = s.document.editable().unwrap();
                    assert_eq!(d.selected.as_ref(), Some(&Id::new(expected).unwrap()));
                    let map = s.steps_scroll_rows.borrow();
                    assert!(
                        map.as_ref()
                            .unwrap()
                            .destination(
                                &s.document_session,
                                d,
                                s.scroll.children_count(),
                                d.selected.as_ref(),
                                "home"
                            )
                            .is_some()
                    );
                    let controls = s.canvas_controls.borrow();
                    let card = &controls[&format!("node-{expected}")];
                    assert!(
                        card.focus.is_focused(w)
                            && s.scroll.bounds().contains(&card.bounds.get().center())
                    );
                });
            }
        }
    }
}
