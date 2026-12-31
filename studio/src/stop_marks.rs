//! The steps before which a run always stops. A mark belongs to this computer
//! and not to the workflow, so it is no edit: nothing is there to save or undo.
use super::*;
use std::collections::HashSet;

/// Where the pointer finds the dot, and how large it is.
const ZONE: (f32, f32) = (18., 28.);
const DOT: f32 = 11.;
const RING: f32 = 2.;

pub(super) const STOP: Msg = Msg::Source("Stop before this step", "Dừng trước bước này");
pub(super) const NO_STOP: Msg = Msg::Source(
    "Do not stop before this step",
    "Không dừng trước bước này nữa",
);
pub(super) const STOPS: Msg = Msg::Source("A run stops here", "Lần chạy dừng ở đây");

impl Draft {
    /// A step that is gone keeps its mark, so that Undo brings back both.
    pub(super) fn stops_before(&self, step: &Id) -> bool {
        self.marks.contains(step)
    }

    fn marks_in_use(&self) -> HashSet<Id> {
        let marks = self.marks.iter();
        let marks = marks.filter(|id| self.node(id).is_some());
        marks.cloned().collect()
    }
}

impl Studio {
    pub(super) fn stop_marks(&self, draft: &Draft) -> HashSet<Id> {
        draft.marks_in_use()
    }

    /// The chosen steps, and whether all of them are marked.
    pub(super) fn mark_target(&self) -> Option<(Vec<Id>, bool)> {
        let draft = self.document.editable().filter(|_| !self.editing_child())?;
        let mut steps: Vec<_> = draft.selected.iter().cloned().collect();
        steps.extend(draft.additional_steps.iter().cloned());
        steps.retain(|id| draft.node(id).is_some());
        let marked = steps.iter().all(|id| draft.stops_before(id));
        (!steps.is_empty()).then_some((steps, marked))
    }

    /// Whether this command says something new for the chosen steps.
    pub(super) fn can_mark(&self, stop: bool) -> bool {
        self.mark_target().is_some_and(|(_, marked)| marked != stop)
    }

    /// F9 and the menu of a step.
    pub(super) fn mark_chosen(&mut self, stop: bool, cx: &mut Context<Self>) {
        let Some((steps, _)) = self.mark_target() else {
            self.set_notice(commands::CHOOSE_ONE, false);
            cx.notify();
            return;
        };
        self.mark_steps(&steps, stop, cx);
    }

    pub(super) fn mark_steps(&mut self, steps: &[Id], stop: bool, cx: &mut Context<Self>) {
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        for step in steps {
            match stop {
                true => draft.marks.insert(step.clone()),
                false => draft.marks.remove(step),
            };
        }
        let marks = draft.marks_in_use();
        self.stops_changed(marks);
        self.keep_marks();
        cx.notify();
    }

    /// For the file as it is saved. Before that they last as long as it is open.
    pub(super) fn keep_marks(&mut self) {
        let (Some(store), Some(path)) = (&self.mark_store, self.document.path()) else {
            return;
        };
        let Some(draft) = self.document.editable() else {
            return;
        };
        let steps = draft.marks_in_use().into_iter();
        let mut steps: Vec<_> = steps.map(|id| id.as_str().to_owned()).collect();
        steps.sort();
        if store.of(path) != steps
            && let Err(reason) = store.keep(path, steps)
        {
            self.set_notice(reason.notice(), true);
        }
    }

    pub(super) fn recall_marks(&mut self) {
        let (Some(store), Some(path)) = (&self.mark_store, self.document.path()) else {
            return;
        };
        let marks = store.of(path);
        if let Some(draft) = self.document.editable_mut() {
            let marks = marks.iter().filter_map(|id| Id::new(id).ok());
            draft.marks = marks.filter(|id| draft.node(id).is_some()).collect();
        }
    }

    /// The dot on the left edge of a card. Without a mark it shows only under
    /// the pointer.
    pub(super) fn stop_dot(
        &self,
        draft: &Draft,
        step: &Id,
        (x, y): (f32, f32),
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let marked = draft.stops_before(step);
        let selector = format!("flowchart-stop-{}", step.as_str());
        let words = self.locale.label(if marked { NO_STOP } else { STOP });
        let group = SharedString::from(selector.clone());
        let id = step.clone();
        let dot = div()
            .size(px(DOT + 2. * RING))
            .rounded_full()
            .border_2()
            .border_color(rgb(theme.canvas))
            .bg(rgb(theme.accent));
        let dot = match marked {
            true => dot,
            false => dot
                .opacity(0.)
                .group_hover(group.clone(), |dot| dot.opacity(0.45)),
        };
        div()
            .id(group.clone())
            .group(group)
            .debug_selector(move || selector)
            // The card itself holds the keyboard: F9.
            .role(Role::Button)
            .aria_label(words)
            .aria_toggled(toggled(marked))
            .aria_keyshortcuts("F9")
            .tooltip(commands::tip(theme, &format!("{words} · F9")))
            .absolute()
            .left(px(x - ZONE.0 / 2.))
            .top(px(y - ZONE.1 / 2.))
            .w(px(ZONE.0))
            .h(px(ZONE.1))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .block_mouse_except_scroll()
            .on_mouse_down(MouseButton::Left, |_, w, c| {
                w.prevent_default();
                c.stop_propagation();
            })
            .on_click(cx.listener(move |s, _, _, c| {
                c.stop_propagation();
                s.mark_steps(std::slice::from_ref(&id), !marked, c);
            }))
            .child(dot)
            .into_any_element()
    }

    /// The step whose dot is at this place, while a cover lies on the canvas.
    pub(super) fn stop_dot_at(&self, at: Point<Pixels>) -> Option<Id> {
        let draft = self.document.editable()?;
        let zoom = self.flow_zoom();
        self.navigation.held.get()?;
        let graph = self.flow_graph(draft);
        graph.items.iter().find_map(|item| {
            let Kind::Node(node, _) = item.kind else {
                return None;
            };
            let edge = (item.origin.0, item.origin.1 + item.size.1 / 2.);
            let edge = self.world_to_screen(edge)?;
            let near = (
                f32::from(at.x - edge.x).abs(),
                f32::from(at.y - edge.y).abs(),
            );
            (near.0 <= ZONE.0 / 2. && near.1 <= (ZONE.1 / 2.).min(30. * zoom))
                .then(|| node.id().clone())
        })
    }
}
