//! The steps before which a run always stops. A mark belongs to this computer
//! and not to the workflow, so it is no edit: nothing is there to save or undo.
use super::*;
use std::collections::{HashMap, HashSet};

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

/// The marks of all files, as they are on this computer.
#[derive(Default)]
pub(super) struct Kept {
    store: Option<preferences::MarkStore>,
    known: HashMap<PathBuf, Vec<String>>,
    pending: Vec<(PathBuf, Vec<String>)>,
    writing: bool,
}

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
        self.keep_marks(cx);
        cx.notify();
    }

    /// The disk is read and written away from the window.
    pub(super) fn load_marks(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        let store = preferences::MarkStore::new(dir);
        self.marks_kept.store = Some(store.clone());
        let read = self.read_disk(&self.disk_readers.marks, cx, move || store.all());
        cx.spawn(async move |this, cx| {
            let Some(mut found) = read.await else {
                return;
            };
            let _ = this.update(cx, |s, c| {
                // What was marked in the meantime is newer.
                found.extend(s.marks_kept.known.drain());
                s.marks_kept.known = found;
                s.recall_marks();
                c.notify();
            });
        })
        .detach();
    }

    #[cfg(test)]
    pub(super) fn attach_marks(&mut self, dir: PathBuf) {
        let store = preferences::MarkStore::new(dir);
        self.marks_kept.known = store.all();
        self.marks_kept.store = Some(store);
    }

    /// For the file as it is saved. Before that they last as long as it is open.
    pub(super) fn keep_marks(&mut self, cx: &mut Context<Self>) {
        let (Some(path), Some(draft)) = (self.document.path(), self.document.editable()) else {
            return;
        };
        let steps = draft.marks_in_use().into_iter();
        let mut steps: Vec<_> = steps.map(|id| id.as_str().to_owned()).collect();
        steps.sort();
        let path = path.to_path_buf();
        let kept = &mut self.marks_kept;
        if kept
            .known
            .get(&path)
            .map_or(steps.is_empty(), |known| *known == steps)
        {
            return;
        }
        kept.known.insert(path.clone(), steps.clone());
        kept.pending.retain(|(one, _)| *one != path);
        kept.pending.push((path, steps));
        self.write_marks(cx);
    }

    fn write_marks(&mut self, cx: &mut Context<Self>) {
        let kept = &mut self.marks_kept;
        let Some(store) = kept.store.clone().filter(|_| !kept.writing) else {
            return;
        };
        if kept.pending.is_empty() {
            return;
        }
        kept.writing = true;
        let changes = std::mem::take(&mut kept.pending);
        let write = self.read_disk(&self.disk_readers.marks, cx, move || {
            changes
                .into_iter()
                .try_for_each(|(path, steps)| store.keep(&path, steps))
        });
        cx.spawn(async move |this, cx| {
            let result = write.await;
            let _ = this.update(cx, |s, c| {
                s.marks_kept.writing = false;
                if let Err(reason) = result.unwrap_or(Err(preferences::Access::Unavailable)) {
                    s.set_notice(reason.notice(), true);
                }
                s.write_marks(c);
                c.notify();
            });
        })
        .detach();
    }

    /// The marks of the file that is open now.
    pub(super) fn recall_marks(&mut self) {
        let marks = { self.document.path() }.and_then(|path| self.marks_kept.known.get(path));
        let marks = marks.cloned().unwrap_or_default();
        if let Some(draft) = self.document.editable_mut() {
            let marks = marks.iter().filter_map(|id| Id::new(id).ok());
            let marks: Vec<_> = marks.filter(|id| draft.node(id).is_some()).collect();
            draft.marks.extend(marks);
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
