//! Presentation only. The primary selection anchors sibling ranges.
use super::*;

impl Draft {
    pub(super) fn step_selected(&self, id: &Id) -> bool {
        self.selected.as_ref() == Some(id) || self.additional_steps.contains(id)
    }

    pub(super) fn select_steps(&mut self, id: &Id, toggle: bool, range: bool) {
        if range && let Some(anchor) = &self.selected {
            let Some((sequence, end)) = self.root().locate(id) else {
                return;
            };
            let Some(start) = sequence.nodes.iter().position(|n| n.id() == anchor) else {
                return;
            };
            self.additional_steps = sequence.nodes[start.min(end)..=start.max(end)]
                .iter()
                .map(Node::id)
                .filter(|other| *other != anchor)
                .cloned()
                .collect();
        } else if toggle && self.selected.is_some() {
            if self.selected.as_ref() == Some(id) {
                self.selected = self.take_additional_step();
            } else if !self.additional_steps.remove(id) {
                self.additional_steps.insert(id.clone());
            }
        } else {
            self.additional_steps.clear();
            self.selected = Some(id.clone());
        }
        self.choose_folded_whole();
    }
}

impl Studio {
    pub(super) fn step_selection_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = &event.keystroke;
        let mods = key.modifiers;
        let toggle = mods.control && !mods.shift && key.key == "space";
        let extend = mods.shift && !mods.control && matches!(key.key.as_str(), "up" | "down");
        if !(toggle || extend)
            || mods.alt
            || mods.platform
            || self.blocked(cx)
            || self.property.is_some()
        {
            return false;
        }
        let Some(draft) = self
            .document
            .editable_mut()
            .filter(|d| d.view == View::Steps)
        else {
            return false;
        };
        let controls = self.canvas_controls.borrow();
        let Some(id) = controls
            .values()
            .find(|c| c.focus.is_focused(window))
            .and_then(|c| c.node.as_ref())
        else {
            return false;
        };
        if toggle {
            draft.select_steps(id, true, false);
        } else {
            let Some((seq, i)) = draft.root().locate(id) else {
                return false;
            };
            let Some(next) = i
                .checked_add_signed(if key.key == "up" { -1 } else { 1 })
                .and_then(|i| seq.nodes.get(i))
                .map(|n| n.id().clone())
            else {
                return true;
            };
            if !draft.step_selected(id) {
                draft.select_steps(id, false, false);
            }
            draft.select_steps(&next, false, true);
            if let Some(control) = controls.get(&format!("node-{}", next.as_str())) {
                window.focus(&control.focus, cx);
                if !self.reveal_indexed_steps_row(&next, window) {
                    self.reveal(control.bounds.get(), window);
                }
            }
        }
        cx.notify();
        true
    }
}
