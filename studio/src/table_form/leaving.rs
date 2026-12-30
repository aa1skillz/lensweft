//! Leaving a docked form keeps its draft until the user has decided what to do.
use super::*;
use lensweft_editor::workflow::{
    typed_join::JoinCompare,
    typed_table::{CellCompare, MatchingRows, RuleMatch, RuleOperator, RuleValue},
};

#[derive(Clone, Eq, PartialEq)]
pub(super) enum Destination {
    Step(Id),
    Canvas,
}

/// Compare the settings used by Apply, excluding focus, preview and file
/// inspection state. Invalid settings still need protection after user input.
#[derive(PartialEq)]
struct Settings {
    input: DraftInput,
    sources: Vec<Id>,
}

#[derive(PartialEq)]
enum DraftInput {
    Script(script::DraftInputs),
    Formula(RuleValue),
    Read(RuleValue),
    Filter(RuleMatch, MatchingRows, Vec<FilterRule>),
    Compare(
        join::compare::DraftInputs,
        Vec<([Option<ColumnRef>; 2], JoinCompare)>,
    ),
    Other(Option<Config>),
}

#[derive(PartialEq)]
struct FilterRule {
    column: Option<ColumnRef>,
    compare: CellCompare,
    operator: RuleOperator,
    values: Vec<RuleValue>,
}

impl Settings {
    fn of(form: &TableForm, cx: &App) -> Self {
        let sources = if let Some(join) = form.join() {
            join.sources().into_iter().cloned().collect()
        } else {
            form.place.known.iter().map(|(id, _)| id.clone()).collect()
        };
        let input = match &form.kind {
            Kind::Script(script) => DraftInput::Script(script.draft_inputs(cx)),
            Kind::Formula(formula) => DraftInput::Formula(formula.text.value(cx)),
            Kind::Read(read) => DraftInput::Read(match read.typed_path(cx) {
                Some(path) => RuleValue::Literal(path),
                None => read.path.value(cx),
            }),
            Kind::Filter(filter) => DraftInput::Filter(
                filter.rule_match,
                filter.rows,
                filter
                    .rules
                    .iter()
                    .map(|rule| FilterRule {
                        column: rule.chosen.column.clone(),
                        compare: rule.compare,
                        operator: rule.operator,
                        values: rule.values.iter().map(|field| field.value(cx)).collect(),
                    })
                    .collect(),
            ),
            Kind::Join(join) if join.comparison.is_some() => {
                let compare = join.comparison.as_ref().expect("the form compares tables");
                let keys = join
                    .pairs
                    .iter()
                    .map(|pair| (pair.columns.clone(), pair.compare))
                    .collect();
                DraftInput::Compare(compare.draft_inputs(cx), keys)
            }
            kind => DraftInput::Other(kind.config(form.place.locale, cx).ok()),
        };
        Self { input, sources }
    }
}

type PointerPress = std::cell::Cell<Option<(Point<Pixels>, bool)>>;

#[derive(Default)]
pub(super) struct Leaving {
    initial: Option<Settings>,
    results: Vec<RuleValue>,
    read_options: [Option<usize>; 2],
    pub(super) edited: bool,
    pub(super) pending: Option<Destination>,
    pub(super) blocked_press: bool,
    pub(super) discard: Option<FocusHandle>,
    previous: Option<FocusHandle>,
    pub(super) pointer: Rc<PointerPress>,
}

impl Leaving {
    pub(super) fn start(form: &TableForm, cx: &App) -> Self {
        Self {
            initial: Some(Settings::of(form, cx)),
            results: results(&form.result, cx),
            ..Self::default()
        }
    }

    pub(super) fn result_changed(&self, fields: &[ValueField], cx: &App) -> bool {
        self.results != results(fields, cx)
    }

    pub(super) fn choose_read_option(&mut self, at: usize, before: usize, now: usize) {
        let selection = &mut self.read_options[at];
        let initial = selection.unwrap_or(before);
        *selection = (now != initial).then_some(initial);
    }

    fn changed(&self, form: &TableForm, cx: &App) -> bool {
        if form.is_composing(cx)
            || self.result_changed(&form.result, cx)
            || self.read_options.iter().any(Option::is_some)
        {
            return true;
        }
        let now = Settings::of(form, cx);
        self.initial.as_ref() != Some(&now)
            || matches!(now.input, DraftInput::Other(None)) && self.edited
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
    fn form_canvas(&self, window: &Window) -> Option<(Bounds<Pixels>, bool)> {
        self.beside_table_form(window)?;
        let steps = self.document.editable()?.view == View::Steps;
        let bounds = if steps {
            self.scroll.bounds()
        } else {
            self.clear_view()
        };
        Some((bounds, steps))
    }

    pub(super) fn scroll_beside_table_form(
        &mut self,
        event: &gpui::ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((bounds, steps)) = self.form_canvas(window) else {
            return;
        };
        if event.modifiers.control
            || !bounds.contains(&event.position)
            || (!steps && self.over_buttons(event.position))
        {
            return;
        }
        let before = self.scroll.offset();
        if !steps {
            self.wheel_sideways(event, window, cx);
            if self.scroll.offset() != before {
                self.retire_focus_camera_return();
                return;
            }
        }
        let delta = event.delta.pixel_delta(px(metrics::ROW_COMFORTABLE));
        let max = self.scroll.max_offset();
        let next = before + delta;
        self.scroll.set_offset(point(
            next.x.clamp(-max.x, px(0.)),
            next.y.clamp(-max.y, px(0.)),
        ));
        self.retire_focus_camera_return();
        cx.stop_propagation();
        cx.notify();
    }

    fn connection_at(&self, point: Point<Pixels>) -> bool {
        let Some(draft) = self.document.editable() else {
            return false;
        };
        let Some(origin) = self.world_to_screen((0., 0.)) else {
            return false;
        };
        let Some(unit) = self.world_to_screen((1., 1.)) else {
            return false;
        };
        let scale = f32::from(unit.x - origin.x);
        let p = point - origin;
        let (px, py) = (f32::from(p.x), f32::from(p.y));
        self.flow_graph(draft).segments.iter().any(|line| {
            let ((ax, ay), (bx, by)) = (line.from, line.to);
            let (ax, ay, bx, by) = (ax * scale, ay * scale, bx * scale, by * scale);
            let (dx, dy) = (bx - ax, by - ay);
            let length = dx * dx + dy * dy;
            let t = if length == 0. {
                0.
            } else {
                (((px - ax) * dx + (py - ay) * dy) / length).clamp(0., 1.)
            };
            (px - ax - dx * t).hypot(py - ay - dy * t) <= 4.
        })
    }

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
        let destination = if let Some((bounds, steps)) = self.form_canvas(window)
            && bounds.contains(&position)
            && (steps || !self.over_buttons(position))
        {
            let controls = self.canvas_controls.borrow();
            let hit = |control: &&CanvasControl| {
                control.drawn
                    && control.focus.is_rendered(window)
                    && control.bounds.get().contains(&position)
            };
            let mut hits = controls.values().filter(hit).peekable();
            let empty = hits.peek().is_none();
            hits.find_map(|control| control.node.clone())
                .map(Destination::Step)
                .or_else(|| {
                    (!steps && empty && !self.connection_at(position))
                        .then_some(Destination::Canvas)
                })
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
        let Some(picker) = self.picker.as_mut() else {
            return;
        };
        let Some(form) = picker.table_form.as_mut() else {
            return;
        };
        form.leaving.pending = None;
        form.leaving.discard = None;
        form.leaving.blocked_press = false;
        let focus = form
            .leaving
            .previous
            .take()
            .filter(|f| f.is_rendered(window))
            .or_else(|| form.stops(cx).into_iter().find(|f| f.is_rendered(window)))
            .unwrap_or_else(|| picker.cancel.clone());
        window.focus(&focus, cx);
        form.reveal_focus(window, cx);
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
