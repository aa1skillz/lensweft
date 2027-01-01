//! Going along a flowchart that is wider than its canvas: the plain wheel when
//! there is nothing above or below, and a bar that shows where the view is.

use super::*;
use crate::studio::palette::Command as Cmd;
use gpui::canvas;

const BAR: f32 = 8.;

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

impl Studio {
    /// How wide a row of steps is. None: they stand on one line.
    pub(in super::super) fn row_width(&self, draft: &Draft, shell: &Shell) -> Option<f32> {
        let rows =
            draft.editor().orientation() == Orientation::Horizontal && !self.choices.one_line;
        // A little less than the canvas, so a full row never asks for a bar.
        rows.then(|| self.graph_viewport_with_overview(shell).0 - 1.)
    }

    /// The flowchart as it is painted.
    pub(in super::super) fn flow_graph<'a>(&self, draft: &'a Draft) -> Graph<'a> {
        let mut folds = draft.folds();
        folds.rooms.clone_from(&self.navigation.rooms.borrow());
        folds.ghost = self.ghost_place().cloned();
        let folds = Rc::new(folds);
        match self.navigation.rows.get() {
            Some(width) => Graph::rows(draft.root(), width, folds),
            None => {
                let orientation = draft.editor().orientation();
                let mut graph = Graph::folded(draft.root(), orientation, folds);
                if orientation == Orientation::Vertical
                    && let Some(width) = self.navigation.dock_lane.get()
                {
                    fit_docked_lane(&mut graph, width);
                }
                graph
            }
        }
    }

    /// The command for the way the flowchart lies now.
    pub(in super::super) fn flow_shape(&self) -> Option<Cmd> {
        let draft = self.document.editable()?;
        Some(match draft.editor().orientation() {
            Orientation::Vertical => Cmd::Vertical,
            Orientation::Horizontal if self.choices.one_line => Cmd::OneLine,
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
        window: &mut Window,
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
            window.refresh();
        }
    }

    pub(in super::super) fn sideways_bar(&self, theme: Theme, cx: &Context<Self>) -> gpui::Div {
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
            .h(px(BAR))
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
                            herogpui_components::scrollbar::Scrollbar::new("sideways-bar", scroll)
                                .orientation(herogpui_components::Orientation::Horizontal)
                                .track(px(BAR))
                                .inset(px(1.))
                                .thumb_color(rgb(theme.muted))
                                .auto_hide(false),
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
        let before = studio.read_with(cx, |s, _| s.scroll.offset());
        wheel(&studio, cx, Modifiers::default());
        let after = studio.read_with(cx, |s, _| s.scroll.offset());
        assert_eq!(after.x, before.x);
        assert!(after.y < before.y);
        assert!(cx.debug_bounds("sideways-track").is_none());
    }

    #[gpui::test]
    fn the_layout_menu_changes_between_one_line_rows_and_down(cx: &mut TestAppContext) {
        let (studio, cx) = open(cx, true);
        cx.simulate_resize(size(px(1600.), px(900.)));
        cx.run_until_parked();
        let mut press = |command: Cmd| {
            for id in ["canvas-layout", command.id()] {
                let at = cx.debug_bounds(id).unwrap().center();
                cx.simulate_click(at, Default::default());
                cx.run_until_parked();
                cx.update(|w, c| w.draw(c).clear(c));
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
