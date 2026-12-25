//! A box drawn with the left button from an empty place of the workflow chooses
//! the steps that it touches. Presentation only: nothing in the draft changes.
use super::*;
use std::collections::HashSet;

/// Below this a press is a click, and a click on an empty place chooses nothing.
const DRAG: f32 = 4.;

pub(super) struct StepBox {
    /// Where it began, on the canvas and not on the screen, which can scroll.
    start: Point<Pixels>,
    at: Point<Pixels>,
    drawn: bool,
    adds: bool,
    before: (Option<Id>, HashSet<Id>),
    hit: HashSet<Id>,
    scheduled: bool,
}

impl StepBox {
    fn area(&self, offset: Point<Pixels>) -> Bounds<Pixels> {
        let start = self.start + offset;
        Bounds::from_corners(
            point(start.x.min(self.at.x), start.y.min(self.at.y)),
            point(start.x.max(self.at.x), start.y.max(self.at.y)),
        )
    }
}

impl Draft {
    /// Those that are inside another chosen step go along with it.
    fn choose_steps(&mut self, mut steps: HashSet<Id>) {
        let inside: Vec<_> = { steps.iter() }
            .filter(|id| {
                let scope = self.root().locate(id).map(|(sequence, _)| sequence.scope);
                scope.is_none_or(|scope| scope.iter().any(|step| steps.contains(&step.parent)))
            })
            .cloned()
            .collect();
        for id in inside {
            steps.remove(&id);
        }
        // The first one in the workflow leads the group.
        let mut pending: Vec<_> = self.document().body().iter().rev().collect();
        let mut first = None;
        while let Some(node) = pending.pop() {
            if steps.contains(node.id()) {
                first = Some(node.id().clone());
                break;
            }
            let arms: Vec<_> = node.arms().flat_map(|(_, nodes)| nodes).collect();
            pending.extend(arms.into_iter().rev());
        }
        if let Some(first) = &first {
            steps.remove(first);
        }
        self.selected = first;
        self.additional_steps = steps;
    }
}

impl Studio {
    pub(super) fn step_box_start(
        &mut self,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx)
            || self.property.is_some()
            || self.workbench.drawer.is_some()
            || cx.has_active_drag()
            || !window.is_window_active()
            // A button inside the canvas has taken the press.
            || window.default_prevented()
            || self.over_a_control(event.position)
        {
            return;
        }
        let Some(draft) = self.document.editable() else {
            return;
        };
        self.step_box = Some(StepBox {
            start: event.position - self.scroll.offset(),
            at: event.position,
            drawn: false,
            adds: event.modifiers.control || event.modifiers.shift,
            before: (draft.selected.clone(), draft.additional_steps.clone()),
            hit: HashSet::new(),
            scheduled: false,
        });
        self.reorder = None;
    }

    pub(super) fn over_a_control(&self, at: Point<Pixels>) -> bool {
        let controls = self.canvas_controls.borrow();
        let mut drawn = controls.values().filter(|control| control.drawn);
        self.over_buttons(at) || drawn.any(|control| control.bounds.get().contains(&at))
    }

    /// True while the pointer belongs to the box.
    pub(super) fn step_box_move(
        &mut self,
        event: &gpui::MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let offset = self.scroll.offset();
        let Some(area) = &mut self.step_box else {
            return false;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            // The button came up outside the window.
            self.step_box = None;
            cx.notify();
            return false;
        }
        area.at = event.position;
        let far = area.at - (area.start + offset);
        area.drawn |= f32::from(far.x).hypot(f32::from(far.y)) > DRAG;
        if area.drawn {
            self.step_box_choose(cx);
            self.step_box_schedule(window, cx);
        }
        cx.stop_propagation();
        true
    }

    fn step_box_choose(&mut self, cx: &mut Context<Self>) {
        let offset = self.scroll.offset();
        let (Some(area), Some(draft)) = (&mut self.step_box, self.document.editable_mut()) else {
            return;
        };
        let bounds = area.area(offset);
        // A row that scrolled away keeps what the box found when it was there.
        for control in self.canvas_controls.borrow().values() {
            if let Some(id) = control.node.as_ref().filter(|_| control.drawn) {
                if control.bounds.get().intersects(&bounds) {
                    area.hit.insert(id.clone());
                } else {
                    area.hit.remove(id);
                }
            }
        }
        let mut steps = area.hit.clone();
        if area.adds {
            steps.extend(area.before.0.iter().chain(&area.before.1).cloned());
        }
        draft.choose_steps(steps);
        cx.notify();
    }

    fn step_box_schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(area) = self.step_box.as_mut().filter(|area| !area.scheduled) {
            area.scheduled = true;
            cx.on_next_frame(window, Self::step_box_tick);
        }
    }

    /// At an edge the canvas goes on under the box.
    fn step_box_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(area) = &mut self.step_box else {
            return;
        };
        area.scheduled = false;
        let view = self.scroll.bounds();
        let at = point(
            area.at.x.clamp(view.left(), view.right()),
            area.at.y.clamp(view.top(), view.bottom()),
        );
        let speed = camera::edge_speed;
        let delta = point(
            speed(at.x - view.left()) - speed(view.right() - at.x),
            speed(at.y - view.top()) - speed(view.bottom() - at.y),
        );
        let (old, max) = (self.scroll.offset(), self.scroll.max_offset());
        let next = old + delta;
        let next = point(next.x.clamp(-max.x, px(0.)), next.y.clamp(-max.y, px(0.)));
        if next != old {
            self.scroll.set_offset(next);
            window.refresh();
            self.step_box_choose(cx);
            self.step_box_schedule(window, cx);
        }
    }

    pub(super) fn step_box_end(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(area) = self.step_box.take() else {
            return false;
        };
        if area.drawn {
            cx.stop_propagation();
        } else if !area.adds
            && let Some(draft) = self.document.editable_mut()
        {
            draft.choose_steps(HashSet::new());
        }
        self.retire_branch_caller();
        let first = self.document.editable().and_then(|d| d.selected.clone());
        let controls = self.canvas_controls.borrow();
        let card = first.and_then(|id| controls.get(&format!("node-{}", id.as_str())));
        window.focus(card.map_or(&self.focus, |card| &card.focus), cx);
        cx.notify();
        area.drawn
    }

    /// Escape gives back what was chosen before.
    pub(super) fn step_box_cancel(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(area) = self.step_box.take() else {
            return false;
        };
        if let Some(draft) = self.document.editable_mut() {
            (draft.selected, draft.additional_steps) = area.before;
        }
        cx.notify();
        true
    }

    pub(super) fn step_box_view(&self, theme: Theme) -> Option<impl IntoElement + use<>> {
        let area = self.step_box.as_ref().filter(|area| area.drawn)?;
        let view = self.scroll.bounds();
        let bounds = area.area(self.scroll.offset()).intersect(&view);
        Some(
            canvas(
                |_, _, _| (),
                move |_, (), window, _| {
                    window.paint_quad(gpui::quad(
                        bounds,
                        px(2.),
                        gpui::Hsla::from(rgb(theme.accent)).opacity(0.08),
                        px(1.),
                        rgb(theme.accent),
                        gpui::BorderStyle::Solid,
                    ));
                },
            )
            .absolute()
            .inset_0(),
        )
    }
}
