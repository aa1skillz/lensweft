//! Going along a flowchart that is wider than its canvas: the plain wheel when
//! there is nothing above or below, and a bar that shows where the view is.

use super::*;
use crate::studio::palette::Command as Cmd;
use gpui::canvas;

// Reflow a straight lane in world coordinates so paint, hit testing and the
// overview agree. Zoom and pan still belong to the user. Keep the original
// geometry for forks, loops and framed blocks with independent horizontal axes.
fn fit_docked_lane(graph: &mut Graph<'_>, width: f32) {
    const INSET: f32 = 6.;
    if width >= graph.size.0
        || width < Graph::LAST_WORDS + 2. * INSET
        || !graph.arms.is_empty()
        || !graph.frames.is_empty()
        || !graph.returns.is_empty()
    {
        return;
    }
    let shift = (graph.size.0 - width) / 2.;
    graph.size.0 = width;
    for item in &mut graph.items {
        let card_width = item.size.0.min(width - 2. * INSET);
        item.origin.0 += (item.size.0 - card_width) / 2. - shift;
        item.size.0 = card_width;
    }
    for line in &mut graph.segments {
        line.from.0 -= shift;
        line.to.0 -= shift;
    }
    for arrow in &mut graph.arrows {
        arrow.tip.0 -= shift;
    }
}

// A graph borrows the nodes in its source. Keep one immutable document for
// its lifetime. Event handlers still validate against the live draft and visit.
self_cell::self_cell!(
    pub(in crate::studio) struct Layout {
        owner: Source,
        #[covariant]
        dependent: Graph,
    }
);

pub(in crate::studio) struct Source {
    snapshot: Draft,
    pub(in crate::studio) stops: faces::StopCache,
    pub(in crate::studio) flows: flowchart_node_output::Flows,
    pub(in crate::studio) conditions: HashMap<Id, bool>,
    pin: DraftPin,
    locale: Locale,
    rows: Option<f32>,
    lane: Option<f32>,
    margin: [f32; 4],
}

impl Studio {
    pub(in crate::studio) fn canvas_layout_graph(&self, draft: &Draft) -> Rc<Layout> {
        use crate::model::GapLabel;
        use lensweft_editor::{EditorSession, workflow::WorkflowDraft};
        let nav = &self.navigation;
        let mut saved = nav.layout.borrow_mut();
        let rows = nav.rows.get();
        let lane = nav
            .dock_lane
            .get()
            .filter(|_| draft.direction() == Orientation::Vertical);
        if let Some(layout) = saved.as_ref() {
            let source = layout.borrow_owner();
            let folds = &layout.borrow_dependent().folds;
            if source.pin.matches_draft(&self.document_session, draft)
                && source.snapshot.document().id() == draft.document().id()
                && source.locale == self.locale
                && source.rows == rows
                && source.lane == lane
                && source.margin == nav.direction_margin
                && folds.holders == draft.folded
                && source.snapshot.folded_blocks == draft.folded_blocks
                && folds.rooms == *nav.rooms.borrow()
                && folds.ghost.as_ref() == self.ghost_place()
                && folds.blocks == draft.folds().blocks
            {
                return layout.clone();
            }
        }
        #[cfg(test)]
        nav.layouts.update(|n| n + 1);
        let mut snapshot = Draft::new(WorkflowDraft::new(
            "",
            EditorSession::new(draft.document().clone()),
        ));
        snapshot.folded_blocks.clone_from(&draft.folded_blocks);
        let mut conditions = HashMap::new();
        Self::literal_conditions(draft.root().nodes, &mut conditions);
        let source = Source {
            stops: Default::default(),
            flows: flowchart_node_output::Flows::new(
                draft,
                subflow_steps::all(draft.root().nodes).into_iter(),
            ),
            conditions,
            snapshot,
            pin: DraftPin::for_draft(&self.document_session, draft),
            locale: self.locale,
            rows,
            lane,
            margin: nav.direction_margin,
        };
        let layout = Rc::new(Layout::new(source, |source| {
            let mut graph = self.layout_from(draft, &source.snapshot);
            // Labels live in workflow metadata, outside WorkflowDocument.
            for item in &mut graph.items {
                if let Kind::Slot(target) = &mut item.kind {
                    let slot = &target.slot;
                    target.label =
                        if let Some(n) = slot.right.as_ref().and_then(|id| draft.node(id)) {
                            GapLabel::Before(draft.anchor_title(n))
                        } else if let Some(n) = slot.left.as_ref().and_then(|id| draft.node(id)) {
                            GapLabel::After(draft.anchor_title(n))
                        } else {
                            GapLabel::First
                        };
                }
            }
            graph
        }));
        *saved = Some(layout.clone());
        layout
    }

    pub(super) fn direction_button(&self, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let down = self.flow_shape() == Some(Cmd::Vertical);
        let (next, word, cmd) = if down {
            (
                Orientation::Horizontal,
                Msg::Source("Across", "Ngang"),
                Cmd::OneLine,
            )
        } else {
            (
                Orientation::Vertical,
                Msg::Source("Down", "Dọc"),
                Cmd::Vertical,
            )
        };
        let label = self.locale.label(word);
        let tip = format!("{label} · {}", cmd.shortcut());
        button(theme, "canvas-direction")
            .debug_selector(|| "canvas-direction".into())
            .key_context("LayoutTrigger")
            .track_focus(&self.layout_trigger)
            .aria_label(label)
            .aria_keyshortcuts(cmd.shortcut())
            .tooltip(commands::tip(theme, &tip))
            .size(px(28.))
            .bg(rgb(theme.node))
            .rounded(px(crate::style::metrics::CONTROL_RADIUS))
            .p_0()
            .justify_center()
            .child(commands::direction_picture(down, theme.muted, 6.))
            .on_click(cx.listener(move |s, _, w, c| s.turn_canvas(next, w, c)))
    }

    pub(in crate::studio) fn turn_canvas(
        &mut self,
        direction: Orientation,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        if !self.navigable(c)
            || self.file_busy
            || self.form_waits(c)
            || self.property.is_some()
            || self.navigation.held.get().is_some()
        {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        if draft.direction() == direction && self.flow_shape() != Some(Cmd::Horizontal) {
            return;
        }
        let key = draft.document().id().as_str().to_owned();
        let view = self.clear_view();
        let anchor = draft.selected.as_ref().and_then(|id| {
            let controls = self.canvas_controls.borrow();
            let bounds = controls.get(&format!("node-{}", id.as_str()))?.bounds.get();
            view.contains(&bounds.center())
                .then(|| (id.clone(), bounds.center() - view.origin))
        });
        let zoom = self.flow_zoom();
        self.cancel_navigation();
        self.retire_focus_camera_return();
        c.stop_active_drag(w);
        self.navigation.direction_margin = [0.; 4];
        self.document.editable_mut().unwrap().canvas_direction = Some(direction);
        self.choose(|choices| choices.remember_direction(key, direction));
        let draft = self.document.editable().unwrap();
        let shell = self.measure_shell(w, c.text_scale_factor());
        self.navigation.rows.set(self.row_width(draft, &shell));
        let graph = self.flow_graph(draft);
        let mut offset = Point::default();
        if let Some((id, at)) = anchor
            && let Some(card) = graph
                .items
                .iter()
                .find(|item| matches!(item.kind, Kind::Node(node, _) if node.id() == &id))
        {
            // Keep the centre in screen coordinates. At an edge add only the
            // slack needed to make this a legal scroll position.
            let axis = |at: Pixels, span: Pixels, center: f32, extent: f32| {
                let start = f32::from(at) / zoom - center;
                let end = f32::from(span - at) / zoom - (extent - center);
                (start.max(0.), end.max(0.), px(start.min(0.) * zoom))
            };
            // Prefer the anchor but keep the first card whole whenever both fit.
            let mut at = at;
            if let Some(first) = graph
                .items
                .iter()
                .find(|i| matches!(i.kind, Kind::Node(..)))
            {
                let together = |a: Pixels, span: Pixels, first: f32, origin: f32, size: f32| {
                    let low = px((origin + size / 2. - first + 8.) * zoom);
                    let high = span - px((size / 2. + 8.) * zoom);
                    if low <= high { a.clamp(low, high) } else { a }
                };
                at.x = together(
                    at.x,
                    view.size.width,
                    first.origin.0,
                    card.origin.0,
                    card.size.0,
                );
                at.y = together(
                    at.y,
                    view.size.height,
                    first.origin.1,
                    card.origin.1,
                    card.size.1,
                );
            }
            let (left, right, x) = axis(
                at.x,
                view.size.width,
                card.origin.0 + card.size.0 / 2.,
                graph.size.0,
            );
            let (top, bottom, y) = axis(
                at.y,
                view.size.height,
                card.origin.1 + card.size.1 / 2.,
                graph.size.1,
            );
            self.navigation.direction_margin = [left, top, right, bottom];
            offset = point(x, y);
            self.camera = Camera::Manual(zoom);
        } else if !matches!(self.camera, Camera::Manual(_)) {
            // On the first turn, fit the width and leave long branches to pan.
            // A chosen card or an explicit zoom always takes precedence.
            self.camera =
                Camera::Manual((f32::from(view.size.width) / graph.size.0).clamp(INITIAL_MIN, 1.));
        }
        self.scroll.set_offset(offset);
        c.notify();
    }

    /// How wide a row of steps is. None: they stand on one line.
    pub(in super::super) fn row_width(&self, draft: &Draft, shell: &Shell) -> Option<f32> {
        (draft.direction() == Orientation::Horizontal
            && draft.canvas_direction.is_none()
            && !self.choices.one_line)
            .then(|| self.graph_viewport_with_overview(shell).0 - 1.)
    }

    /// The flowchart as it is painted.
    pub(in super::super) fn flow_graph<'a>(&self, draft: &'a Draft) -> Graph<'a> {
        self.layout_from(draft, draft)
    }

    fn layout_from<'a>(&self, draft: &Draft, source: &'a Draft) -> Graph<'a> {
        let mut folds = draft.folds();
        // Do not count an entire long flow on every pan.
        let nodes = draft.root().nodes;
        folds.values = nodes.len() <= 12 && step_blocks::all_steps(nodes) <= 12;
        if folds.values && self.navigation.rows.get().is_none() {
            folds.heights = flowchart_values::heights(draft, nodes, self.locale);
        }
        folds.rooms.clone_from(&self.navigation.rooms.borrow());
        folds.ghost = self.ghost_place().cloned();
        let folds = Rc::new(folds);
        let mut graph = match self.navigation.rows.get() {
            Some(width) => Graph::rows(source.root(), width, folds),
            None => {
                let orientation = draft.direction();
                let mut graph = Graph::folded(source.root(), orientation, folds);
                if orientation == Orientation::Vertical
                    && let Some(width) = self.navigation.dock_lane.get()
                {
                    fit_docked_lane(&mut graph, width);
                }
                graph
            }
        };
        graph.add_margin(self.navigation.direction_margin);
        graph
    }

    /// The command for the way the flowchart lies now.
    pub(in super::super) fn flow_shape(&self) -> Option<Cmd> {
        let draft = self.document.editable()?;
        Some(match draft.direction() {
            Orientation::Vertical => Cmd::Vertical,
            Orientation::Horizontal
                if draft.canvas_direction.is_some() || self.choices.one_line =>
            {
                Cmd::OneLine
            }
            Orientation::Horizontal => Cmd::Horizontal,
        })
    }

    pub(in super::super) fn lay_across(
        &mut self,
        one_line: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settled = !self.file_busy && !self.form_waits(cx) && self.property.is_none();
        if settled
            && !one_line
            && let Some(draft) = self.document.editable_mut()
            && draft.canvas_direction.take().is_some()
        {
            let key = draft.document().id().as_str().to_owned();
            self.choose(|choices| choices.forget_direction(&key));
            self.navigation.direction_margin = Default::default();
            self.scroll.set_offset(Default::default());
        }
        if settled && self.choices.one_line != one_line {
            self.choose(|choices| choices.one_line = one_line);
            // The old place means nothing in the new shape.
            self.cancel_navigation();
            self.retire_focus_camera_return();
            cx.stop_active_drag(window);
            self.scroll.set_offset(Default::default());
        }
        self.set_view(View::Flowchart, Orientation::Horizontal, window, cx);
    }

    /// A long workflow goes on below, not to the right.
    pub(super) fn flow_goes_down(&self, orientation: Orientation) -> bool {
        orientation == Orientation::Vertical || self.navigation.rows.get().is_some()
    }

    /// Shift always turns the wheel sideways. Without it the wheel goes along
    /// only when it has nowhere else to go, so a tall flowchart scrolls as before.
    pub(in super::super) fn wheel_sideways(
        &mut self,
        event: &gpui::ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let most = self.scroll.max_offset();
        let along = event.modifiers.shift || !event.modifiers.modified() && most.y < px(1.);
        let delta = event.delta.pixel_delta(px(36.));
        if along && most.x > px(0.) && delta.x == px(0.) {
            let from = self.scroll.offset();
            let x = (from.x + delta.y).clamp(-most.x, px(0.));
            self.scroll.set_offset(point(x, from.y));
            cx.stop_propagation();
            cx.notify();
        }
    }

    pub(in super::super) fn sideways_bar(&self, cx: &Context<Self>) -> gpui::Div {
        let scroll = self.scroll.clone();
        let held = self.navigation.held.get().is_some();
        let wide = !held && scroll.max_offset().x >= px(1.);
        let after_layout = scroll.clone();
        let owner = cx.entity().downgrade();
        div()
            .absolute()
            .left_0()
            .right(px(self.navigation.edges.get().0))
            .bottom_0()
            .h(px(ui::SCROLLBAR_GUTTER))
            .when(wide, |bar| {
                bar.child(
                    div()
                        .id("sideways-track")
                        .debug_selector(|| "sideways-track".into())
                        .size_full()
                        .block_mouse_except_scroll()
                        // The steps keep the keyboard while the bar is dragged.
                        .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                        .child(
                            ui::scrollbar(
                                "sideways-bar",
                                gpui_component::scroll::ScrollbarAxis::Horizontal,
                                &scroll,
                            )
                            .mode(gpui_component::scroll::ScrollbarMode::Scrolling)
                            .styles(|s| {
                                s.thumb(|t| t.width(px(4.)).inset(px(3.)))
                                    .thumb_hover(|t| t.width(px(5.)).inset(px(2.)))
                                    .thumb_active(|t| t.width(px(5.)).inset(px(2.)))
                            }),
                        ),
                )
            })
            .child(
                // The size of the graph is known only after its layout. Draw
                // once more when that changes whether the bar is needed.
                canvas(
                    move |_, w, _| {
                        if !held && (after_layout.max_offset().x >= px(1.)) != wide {
                            w.on_next_frame(move |_, app| {
                                let _ = owner.update(app, |_, cx| cx.notify());
                            });
                        }
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .size(px(0.)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext};
    use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

    fn open(
        cx: &mut TestAppContext,
        across: bool,
    ) -> (gpui::Entity<Studio>, &mut VisualTestContext) {
        cx.update(bind_keys);
        let (studio, cx) = cx.add_window_view(Studio::new);
        cx.simulate_resize(size(px(1280.), px(800.)));
        studio.update_in(cx, |s, w, c| {
            let nodes = (0..24)
                .map(|at| Node::Action {
                    id: Id::new(&format!("wide-{at}")).unwrap(),
                    action: Action::Log {
                        message: "One step".into(),
                    },
                })
                .collect();
            let workflow = WorkflowDocument::new(Id::new("wide").unwrap(), 0, nodes).unwrap();
            s.document = Document::Editable(Box::new(Draft::new(WorkflowDraft::new(
                "Wide",
                EditorSession::new(workflow),
            ))));
            if across {
                s.document
                    .editable_mut()
                    .unwrap()
                    .orient(lensweft_editor::Orientation::Horizontal);
            }
            s.choices.one_line = true;
            s.camera = Camera::Manual(1.);
            w.focus(&s.focus, c);
            c.notify();
        });
        cx.run_until_parked();
        cx.update(|w, c| w.draw(c).clear(c));
        (studio, cx)
    }

    #[gpui::test]
    fn canvas_direction_holds_the_chosen_card_without_editing(cx: &mut TestAppContext) {
        let (studio, cx) = open(cx, false);
        cx.simulate_resize(size(px(1600.), px(900.)));
        cx.update(|w, _| w.activate_window());
        cx.run_until_parked();
        studio.update(cx, |s, _| s.choices.one_line = false);
        let key = "node-wide-1";
        let center = |cx: &mut VisualTestContext| {
            studio.read_with(cx, |s, _| {
                s.canvas_controls.borrow()[key].bounds.get().center()
            })
        };
        let first = center(cx);
        cx.simulate_click(first, Default::default());
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.selected.as_ref().map(Id::as_str), Some("wide-1"));
        });
        let before = center(cx);
        for (button, direction) in [
            ("canvas-direction", Orientation::Horizontal),
            ("canvas-direction", Orientation::Vertical),
        ] {
            let target = cx.debug_bounds(button).unwrap().center();
            cx.simulate_click(target, Default::default());
            cx.run_until_parked();
            cx.update(|w, c| w.draw(c).clear(c));
            let at = center(cx);
            assert!(
                (at.x - before.x).abs() < px(2.) && (at.y - before.y).abs() < px(2.),
                "{before:?} -> {at:?}"
            );
            studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.direction(), direction);
                let first = s.canvas_controls.borrow()["node-wide-0"].bounds.get();
                let view = s.clear_view();
                assert!(
                    view.contains(&first.origin) && view.contains(&first.bottom_right()),
                    "{first:?} in {view:?}"
                );
                assert!(s.navigation.rows.get().is_none());
                assert_eq!(draft.editor().orientation(), Orientation::Vertical);
                assert_eq!(s.choices.direction("wide"), Some(direction));
                assert_eq!(draft.selected.as_ref().map(Id::as_str), Some("wide-1"));
                assert!(!draft.is_dirty() && !draft.editor().can_undo());
            });
        }
    }

    fn wheel(studio: &gpui::Entity<Studio>, cx: &mut VisualTestContext, modifiers: Modifiers) {
        let position = studio.read_with(cx, |s, _| s.scroll.bounds().center());
        cx.simulate_event(ScrollEvent {
            position,
            modifiers,
            delta: ScrollDelta::Lines(point(0., -2.)),
            ..Default::default()
        });
        cx.run_until_parked();
    }

    #[gpui::test]
    fn the_plain_wheel_goes_along_a_wide_flowchart(cx: &mut TestAppContext) {
        let (studio, cx) = open(cx, true);
        let most = studio.read_with(cx, |s, _| s.scroll.max_offset());
        assert!(most.x > px(1000.) && most.y < px(1.), "{most:?}");
        assert!(cx.debug_bounds("sideways-track").is_some());
        let start = studio.read_with(cx, |s, _| s.scroll.offset().x);
        wheel(&studio, cx, Modifiers::default());
        let plain = studio.read_with(cx, |s, _| s.scroll.offset().x);
        assert_eq!(plain, start - px(72.));
        wheel(&studio, cx, Modifiers::shift());
        let shifted = studio.read_with(cx, |s, _| s.scroll.offset().x);
        assert_eq!(shifted, plain - px(72.));
        for _ in 0..200 {
            wheel(&studio, cx, Modifiers::default());
        }
        studio.read_with(cx, |s, _| assert_eq!(s.scroll.offset().x, -most.x));
    }

    #[gpui::test]
    fn the_plain_wheel_still_goes_down_a_tall_flowchart(cx: &mut TestAppContext) {
        let (studio, cx) = open(cx, false);
        let before = studio.read_with(cx, |s, _| {
            assert!(s.scroll.max_offset().y > px(1000.), "tall graph mounted");
            s.scroll.offset()
        });
        wheel(&studio, cx, Modifiers::default());
        let after = studio.read_with(cx, |s, _| s.scroll.offset());
        assert_eq!(after.x, before.x);
        let most = studio.read_with(cx, |s, _| s.scroll.max_offset());
        assert!(
            after.y < before.y,
            "{before:?} -> {after:?}, extent {most:?}"
        );
        assert!(cx.debug_bounds("sideways-track").is_none());
        studio.update(cx, |s, c| {
            s.scroll.set_offset(point(px(0.), -most.y));
            c.notify();
        });
        cx.run_until_parked();
        cx.update(|w, c| w.draw(c).clear(c));
        let bar = cx.debug_bounds("canvas-direction").unwrap();
        studio.read_with(cx, |s, _| {
            let last = s.canvas_controls.borrow()["node-wide-23"].bounds.get();
            assert!(
                last.top() >= s.clear_view().top() && last.bottom() < bar.top(),
                "{last:?} vs {bar:?}"
            );
        });
    }

    #[gpui::test]
    fn the_layout_menu_changes_between_one_line_rows_and_down(cx: &mut TestAppContext) {
        let (studio, cx) = open(cx, true);
        cx.simulate_resize(size(px(1600.), px(900.)));
        cx.run_until_parked();
        let mut press = |command: Cmd| {
            if command == Cmd::Horizontal {
                cx.simulate_keystrokes("alt-2");
                cx.run_until_parked();
            } else {
                for id in ["zoom-reset", command.id()] {
                    let at = cx.debug_bounds(id).unwrap().center();
                    cx.simulate_click(at, Default::default());
                    cx.run_until_parked();
                    cx.update(|w, c| w.draw(c).clear(c));
                }
            }
            studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                (
                    s.flow_shape().unwrap(),
                    draft.editor().orientation(),
                    s.scroll.max_offset(),
                    draft.editor().can_undo(),
                )
            })
        };
        let (shape, orientation, most, undo) = press(Cmd::Horizontal);
        assert!(shape == Cmd::Horizontal && orientation == Orientation::Horizontal);
        assert!(most.x < px(1.) && most.y > px(0.), "{most:?}");
        assert!(!undo);
        let (shape, orientation, most, _) = press(Cmd::OneLine);
        assert!(shape == Cmd::OneLine && orientation == Orientation::Horizontal);
        assert!(most.x > px(1000.), "{most:?}");
        let (shape, orientation, ..) = press(Cmd::Vertical);
        assert!(shape == Cmd::Vertical && orientation == Orientation::Vertical);
        // The keys and the menu go back to rows.
        cx.simulate_keystrokes("alt-2");
        studio.read_with(cx, |s, _| assert!(s.flow_shape() == Some(Cmd::Horizontal)));
    }

    #[gpui::test]
    fn the_buttons_of_closed_panels_stand_above_the_steps(cx: &mut TestAppContext) {
        let (_studio, cx) = open(cx, true);
        cx.simulate_resize(size(px(1024.), px(700.)));
        cx.simulate_keystrokes("alt-3");
        cx.run_until_parked();
        cx.update(|w, c| w.draw(c).clear(c));
        let toggle = cx.debug_bounds("toggle-actions").unwrap();
        let steps = cx.debug_bounds("designer-scroll").unwrap();
        assert!(steps.top() >= toggle.bottom(), "{steps:?} {toggle:?}");
        assert!(steps.bottom() <= px(700.), "{steps:?}");
    }
}
