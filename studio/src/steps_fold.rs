//! Folding in Steps: an If or a loop can put away the steps inside it.
//! It is only a way to look at the list. The workflow, Undo and the saved file
//! know nothing of it, and a step that gets selected is always shown.
use super::*;
use palette::Command as Cmd;
use std::{borrow::Cow, collections::HashSet};

const BUTTON: f32 = 24.;

/// An If or a loop: a step that holds other steps.
pub(super) fn holds_steps(node: &Node) -> bool {
    node.arms().next().is_some()
}

pub(super) fn steps_inside(node: &Node) -> usize {
    node.arms()
        .flat_map(|(_, nodes)| nodes)
        .map(|child| 1 + steps_inside(child))
        .sum()
}

fn holders<'a>(nodes: &'a [Node], out: &mut Vec<&'a Id>) {
    for node in nodes.iter().filter(|node| holds_steps(node)) {
        out.push(node.id());
        for (_, nodes) in node.arms() {
            holders(nodes, out);
        }
    }
}

impl Draft {
    /// The steps that hold others around this one, from the outside inwards.
    fn around(&self, id: &Id) -> Vec<Id> {
        self.sequence_edge(id, false)
            .map(|edge| edge.scope.into_iter().map(|step| step.parent).collect())
            .unwrap_or_default()
    }

    fn holder(&self, id: &Id) -> bool {
        self.root()
            .locate(id)
            .is_some_and(|(sequence, at)| holds_steps(&sequence.nodes[at]))
    }

    /// Left puts the steps of this one away, Right brings them back. Pressed
    /// once more they go out to the step around it and in to its first step.
    pub(super) fn folds(&self, id: &Id, key: &str) -> Option<bool> {
        if self.view != View::Steps || !self.holder(id) {
            return None;
        }
        match (key, self.folded.contains(id)) {
            ("left", false) => Some(true),
            ("right", true) => Some(false),
            _ => None,
        }
    }

    /// What folding everything but the way to the selected step puts away.
    fn others_folded(&self) -> Option<HashSet<Id>> {
        let selected = self.selected.as_ref()?;
        let mut keep = self.around(selected);
        keep.push(selected.clone());
        let mut all = Vec::new();
        holders(self.root().nodes, &mut all);
        Some(
            all.into_iter()
                .filter(|id| !keep.contains(id))
                .cloned()
                .collect(),
        )
    }

    /// The commands that would change something for the selected step now.
    pub(super) fn fold_commands(&self) -> impl Iterator<Item = Cmd> + use<> {
        let steps = self.view == View::Steps;
        let selected = self.selected.as_ref().filter(|id| self.holder(id));
        let folded = selected.is_some_and(|id| self.folded.contains(id));
        [
            (Cmd::Fold, selected.is_some() && !folded),
            (Cmd::Unfold, folded),
            (
                Cmd::FoldOthers,
                self.others_folded()
                    .is_some_and(|others| !others.is_subset(&self.folded)),
            ),
            (Cmd::UnfoldAll, !self.folded.is_empty()),
        ]
        .into_iter()
        .filter_map(move |(command, useful)| (steps && useful).then_some(command))
    }

    /// The folded step around this one that keeps its row away.
    pub(super) fn put_away_by(&self, id: &Id) -> Option<Id> {
        if self.view != View::Steps {
            return None;
        }
        let around = self.around(id);
        around.into_iter().find(|step| self.folded.contains(step))
    }

    /// Folded steps show nothing that is selected, so the selection moves out.
    fn select_only_shown(&mut self) {
        if let Some(outer) = self.selected.as_ref().and_then(|id| self.put_away_by(id)) {
            self.selected = Some(outer);
        }
        let shown: HashSet<_> = self
            .additional_steps
            .iter()
            .filter(|id| self.put_away_by(id).is_none() && Some(*id) != self.selected.as_ref())
            .cloned()
            .collect();
        self.additional_steps = shown;
    }
}

impl Studio {
    /// A step can be selected from anywhere: a problem, a result, Undo, the
    /// search. Settled before each draw, so that its row is there to be seen.
    pub(super) fn settle_folds(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.picker.as_ref().map(|picker| {
            let scope = picker.target.slot.scope.iter();
            scope.map(|step| step.parent.clone()).collect::<Vec<_>>()
        });
        let Some(draft) = self
            .document
            .editable_mut()
            .filter(|draft| !draft.folded.is_empty())
        else {
            return;
        };
        let mut folded = std::mem::take(&mut draft.folded);
        folded.retain(|id| draft.holder(id));
        let selected = draft.selected.as_ref().map(|id| draft.around(id));
        let shown = |folded: &mut HashSet<Id>, around: Option<Vec<Id>>| {
            let before = folded.len();
            for id in around.into_iter().flatten() {
                folded.remove(&id);
            }
            folded.len() != before
        };
        let unfolded = shown(&mut folded, selected);
        shown(&mut folded, place);
        draft.folded = folded;
        if unfolded && draft.view == View::Steps {
            // The row gets its place in this draw. The keyboard was on the list
            // as a whole while the row was away.
            cx.on_next_frame(window, |studio, window, cx| {
                if studio.focus.is_focused(window) {
                    studio.focus_selection(window, cx);
                } else {
                    studio.reveal_selected_step(window);
                }
            });
        }
    }

    fn reveal_selected_step(&self, window: &mut Window) {
        let Some(id) = self.document.editable().and_then(|d| d.selected.as_ref()) else {
            return;
        };
        if self.reveal_indexed_steps_row(id, window) {
            return;
        }
        let controls = self.canvas_controls.borrow();
        if let Some(card) = controls.get(&format!("node-{}", id.as_str())) {
            self.reveal(card.bounds.get(), window);
        }
    }

    pub(super) fn fold_step(
        &mut self,
        id: &Id,
        fold: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) {
            return;
        }
        let Some(draft) = self.document.editable_mut().filter(|d| d.holder(id)) else {
            return;
        };
        if fold {
            draft.folded.insert(id.clone());
            draft.select_only_shown();
        } else {
            draft.folded.remove(id);
        }
        // What held the keyboard may have gone with the rows.
        if let Some(card) = self
            .canvas_controls
            .borrow()
            .get(&format!("node-{}", id.as_str()))
        {
            window.focus(&card.focus, cx);
        }
        cx.notify();
    }

    pub(super) fn fold_command(
        &mut self,
        command: Cmd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(draft) = self.document.editable_mut() else {
            return;
        };
        if !draft.fold_commands().any(|useful| useful == command) {
            return;
        }
        match command {
            Cmd::Fold | Cmd::Unfold => {
                if let Some(id) = draft.selected.clone() {
                    self.fold_step(&id, command == Cmd::Fold, window, cx);
                }
                return;
            }
            Cmd::FoldOthers => {
                draft.folded = draft.others_folded().unwrap_or_default();
                draft.select_only_shown();
            }
            _ => draft.folded.clear(),
        }
        self.focus_selection(window, cx);
        // The rows above it came or went.
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |studio, window, _| {
                studio.reveal_selected_step(window);
            });
        });
        cx.notify();
    }

    /// While a run shows, every step does: it can stop at any of them.
    pub(super) fn shown_folds<'a>(&self, draft: &'a Draft) -> Cow<'a, HashSet<Id>> {
        if self.in_memory.is_some() {
            Cow::Owned(HashSet::new())
        } else {
            Cow::Borrowed(&draft.folded)
        }
    }

    pub(super) fn puts_away(&self, draft: &Draft, id: &Id) -> bool {
        self.in_memory.is_none() && draft.folded.contains(id)
    }

    /// The words that stand for the steps that are away.
    pub(super) fn folded_words(&self, draft: &Draft, node: &Node) -> Option<String> {
        if draft.view != View::Steps || !self.puts_away(draft, node.id()) {
            return None;
        }
        Some(match (self.locale, steps_inside(node)) {
            (Locale::En, 0) => "No steps inside".into(),
            (Locale::En, 1) => "1 step inside".into(),
            (Locale::En, count) => format!("{count} steps inside"),
            (Locale::Vi, 0) => "Chưa có bước bên trong".into(),
            (Locale::Vi, count) => format!("{count} bước bên trong"),
        })
    }

    /// Stands on the line in place of the dot of the step.
    pub(super) fn fold_button(
        &self,
        draft: &Draft,
        node: &Node,
        (rail, quiet): (f32, bool),
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let id = node.id().clone();
        let folded = self.puts_away(draft, &id);
        let selected = draft.step_selected(&id);
        let words = self.locale.label(if folded {
            Msg::Source("Unfold", "Mở ra")
        } else {
            Msg::Source("Fold", "Gập lại")
        });
        let label = format!("{words}: {}", draft.localized_title(node, self.locale));
        let key = if folded { "Right" } else { "Left" };
        let selector = format!("steps-fold-{}", id.as_str());
        let logic = theme.tone(crate::style::Family::Logic).ink;
        let ink = match (selected, quiet) {
            (true, _) => theme.accent,
            (false, true) => theme.muted,
            (false, false) => logic,
        };
        let icon = if folded {
            Icon::Collapsed
        } else {
            Icon::Expanded
        };
        div()
            .absolute()
            .left(px(rail - BUTTON / 2.))
            .top_0()
            .bottom_0()
            .flex()
            .items_center()
            .child(
                button_base(theme, selector.clone())
                    .debug_selector(move || selector)
                    // The step itself holds the keyboard: Left and Right.
                    .tab_stop(false)
                    .size(px(BUTTON))
                    .p_0()
                    .justify_center()
                    .aria_label(label)
                    .aria_expanded(!folded)
                    .tooltip(commands::tip(theme, &format!("{words} ({key})")))
                    .when(self.blocked(cx), |button| button.cursor_default())
                    .child(
                        div()
                            .size(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(ink))
                            .bg(rgb(theme.workspace))
                            .child(icon.glyph(ink).size(px(12.))),
                    )
                    .on_click(cx.listener(move |studio, _, window, cx| {
                        cx.stop_propagation();
                        studio.fold_step(&id, !folded, window, cx);
                    })),
            )
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "steps_fold_test.rs"]
mod tests;
