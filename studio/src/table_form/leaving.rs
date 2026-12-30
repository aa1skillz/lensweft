//! Leaving a docked form keeps its draft until the user has decided what to do.
use super::*;
use lensweft_editor::workflow::typed_table::RuleValue;

#[derive(Clone, Eq, PartialEq)]
pub(super) enum Destination {
    Step(Id),
    Canvas,
}

/// Compare the settings used by Apply, excluding focus, preview and file
/// inspection state. Invalid settings still need protection after user input.
#[derive(PartialEq)]
struct Settings {
    config: Config,
    sources: Vec<String>,
}

impl Settings {
    fn of(form: &TableForm, cx: &App) -> Option<Self> {
        let sources = if let Some(join) = form.join() {
            join.sources()
                .into_iter()
                .map(|id| id.as_str().to_owned())
                .collect()
        } else {
            form.place
                .known
                .iter()
                .map(|(id, _)| id.as_str().to_owned())
                .collect()
        };
        Some(Self {
            config: form.kind.config(form.place.locale, cx).ok()?,
            sources,
        })
    }
}

#[derive(Default)]
pub(super) struct Leaving {
    initial: Option<Settings>,
    saved: bool,
    results: Vec<RuleValue>,
    pub(super) edited: bool,
    pub(super) pending: Option<Destination>,
    pub(super) blocked_press: bool,
    pub(super) discard: Option<FocusHandle>,
    previous: Option<FocusHandle>,
}

impl Leaving {
    pub(super) fn start(form: &TableForm, saved: bool, cx: &App) -> Self {
        Self {
            initial: Settings::of(form, cx),
            saved,
            results: results(&form.result, cx),
            ..Self::default()
        }
    }

    pub(super) fn result_changed(&self, fields: &[ValueField], cx: &App) -> bool {
        self.results != results(fields, cx)
    }

    fn changed(&self, form: &TableForm, cx: &App) -> bool {
        if form.is_composing(cx) || self.result_changed(&form.result, cx) {
            return true;
        }
        match (&self.initial, Settings::of(form, cx)) {
            (Some(before), Some(now)) => before != &now || (!self.saved && self.edited),
            (None, Some(_)) => true,
            (_, None) => self.edited,
        }
    }
}

fn results(fields: &[ValueField], cx: &App) -> Vec<RuleValue> {
    fields
        .iter()
        .map(|field| match field.value(cx) {
            RuleValue::Literal(text) => RuleValue::Literal(text.trim().to_owned()),
            value => value,
        })
        .collect()
}

impl Studio {
    pub(super) fn press_beside_table_form(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.table_form() else {
            return;
        };
        if !window.is_window_active() || !form.place.pin.matches(self) {
            return;
        }
        let steps = self
            .document
            .editable()
            .is_some_and(|d| d.view == View::Steps);
        let bounds = if steps {
            self.scroll.bounds()
        } else {
            self.clear_view()
        };
        let destination = if self.beside_table_form(window).is_some()
            && bounds.contains(&position)
            && (steps || !self.over_buttons(position))
        {
            let controls = self.canvas_controls.borrow();
            let hit = |control: &&CanvasControl| {
                control.drawn
                    && control.focus.is_rendered(window)
                    && control.bounds.get().contains(&position)
            };
            let step = controls
                .values()
                .filter(hit)
                .find_map(|control| control.node.clone());
            if let Some(step) = step {
                Some(Destination::Step(step))
            } else if !steps && controls.values().find(hit).is_none() {
                Some(Destination::Canvas)
            } else {
                None
            }
        } else {
            None
        };
        if let Some(destination) = destination {
            self.leave_table_form(destination, window, cx);
        } else if let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) {
            form.leaving.blocked_press = true;
            cx.notify();
        }
    }

    pub(super) fn leave_table_form(
        &mut self,
        destination: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.picker.as_ref() else {
            return;
        };
        let Some(form) = picker.table_form.as_ref() else {
            return;
        };
        if matches!(&destination, Destination::Step(id)
            if picker.saved_table.as_ref().is_some_and(|saved| &saved.node_id == id))
        {
            return;
        }
        if !form.leaving.changed(form, cx) {
            self.close_picker(window, cx);
            self.finish_table_form_leave(destination, window, cx);
            return;
        }
        // Keep the original field as the return point if another step is
        // pressed while the question is showing.
        let picker = self.picker.as_mut().expect("the form is open");
        let form = picker.table_form.as_mut().expect("the form is open");
        if form.leaving.pending.is_none() {
            form.leaving.previous = window.focused(cx);
            form.leaving.discard = Some(cx.focus_handle().tab_stop(true));
        }
        form.leaving.pending = Some(destination);
        form.leaving.blocked_press = false;
        if !form.is_composing(cx) {
            window.focus(&picker.cancel, cx);
        }
        cx.notify();
    }

    pub(super) fn keep_table_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) else {
            return;
        };
        form.leaving.pending = None;
        form.leaving.discard = None;
        form.leaving.blocked_press = false;
        if let Some(focus) = form
            .leaving
            .previous
            .take()
            .filter(|f| f.is_rendered(window))
        {
            window.focus(&focus, cx);
            form.reveal_focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn discard_table_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(destination) = self.table_form().and_then(|f| f.leaving.pending.clone()) {
            self.close_picker(window, cx);
            self.finish_table_form_leave(destination, window, cx);
        }
    }

    pub(super) fn finish_table_form_leave(
        &mut self,
        destination: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match destination {
            Destination::Step(id) => self.switch_to_step_form(&id, window, cx),
            Destination::Canvas => window.focus(&self.focus, cx),
        }
    }
}
