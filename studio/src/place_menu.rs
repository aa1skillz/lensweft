//! The menu of a place without a step: the empty canvas, and the line between
//! two steps. Every entry is on a key or a button as well.
use super::*;
use crate::catalog::Msg;
use palette::Command as Cmd;

pub(super) struct PlaceMenu {
    pub(super) at: Bounds<Pixels>,
    /// The place on the line. None on the empty canvas.
    gap: Option<(Target, FocusHandle)>,
}

impl Studio {
    pub(super) fn open_canvas_menu(
        &mut self,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.default_prevented() || self.over_a_control(event.position) {
            return;
        }
        let at = Bounds::new(event.position, Default::default());
        self.open_place_menu(at, None, window, cx);
    }

    pub(super) fn open_gap_menu(
        &mut self,
        place: &str,
        pointer: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let gap = { self.canvas_controls.borrow() }.get(place).cloned();
        let Some(gap) = gap else { return };
        let Some(target) = gap.target else { return };
        let at = pointer.map_or(gap.bounds.get(), |at| Bounds::new(at, Default::default()));
        self.open_place_menu(at, Some((target, gap.focus)), window, cx);
    }

    fn open_place_menu(
        &mut self,
        at: Bounds<Pixels>,
        gap: Option<(Target, FocusHandle)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) || self.in_memory.is_some() || self.document.editable().is_none() {
            return;
        }
        self.place_menu = Some(PlaceMenu { at, gap });
        self.open_menu(Menu::Place, window, cx);
    }

    pub(super) fn place_menu_entries(&self) -> Vec<Cmd> {
        let mut entries = vec![Cmd::Insert, Cmd::PasteSteps];
        if self
            .place_menu
            .as_ref()
            .is_some_and(|menu| menu.gap.is_none())
        {
            entries.push(Cmd::SelectAll);
            let draft = self.document.editable();
            if draft.is_some_and(|draft| draft.view == View::Flowchart) {
                entries.push(Cmd::Fit);
            }
        }
        entries
    }

    pub(super) fn place_menu_words(&self, cmd: Cmd) -> Option<&'static str> {
        let here = self.place_menu.as_ref()?.gap.is_some();
        let words = match (cmd, here) {
            (Cmd::Insert, true) => Msg::Source("Add a step here", "Thêm bước vào đây"),
            (Cmd::Insert, false) => Msg::Source("Add a step", "Thêm bước"),
            (Cmd::PasteSteps, true) => Msg::Source("Paste here", "Dán vào đây"),
            _ => return None,
        };
        Some(self.locale.label(words))
    }

    /// True when the command goes to the place on the line.
    pub(super) fn choose_in_gap(
        &mut self,
        cmd: Cmd,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let gap = self.place_menu.as_mut().and_then(|menu| menu.gap.take());
        let Some((target, focus)) = gap else {
            return false;
        };
        self.close_menu(window, cx);
        if cmd == Cmd::PasteSteps {
            self.paste_copied(Some(target.slot), window, cx);
        } else {
            self.open_picker(target, Some(focus), true, window, cx);
        }
        true
    }

    /// Closing gives the keyboard back to the place on the line.
    pub(super) fn place_menu_closed(&mut self) -> FocusHandle {
        let gap = self.place_menu.take().and_then(|menu| menu.gap);
        gap.map_or_else(|| self.focus.clone(), |(_, focus)| focus)
    }
}
