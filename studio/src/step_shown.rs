//! The chosen step stands in the right panel in its own form: the same one, with
//! the same fields, that added it. Looking at it holds nothing up. A change in a
//! plain field is kept as soon as the user goes on to something else. Settings
//! that belong together wait for Apply.
use super::*;

/// The step that a form stands for, and all that the form was made from.
#[derive(Clone)]
struct Shown {
    session: Rc<()>,
    step: Id,
    revision: u64,
    look: (Locale, u32),
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.session, &other.session)
            && (&self.step, self.revision, self.look) == (&other.step, other.revision, other.look)
    }
}

#[derive(Default)]
pub(super) struct StepForm {
    /// Set while the open form is the one of the chosen step.
    of: Option<Shown>,
    /// The settings of this step do not fit in a form, so they are only shown.
    without: Option<Shown>,
    /// The form opens by itself: it takes no keyboard and closes nothing.
    quiet: bool,
    /// The keyboard goes to the first field when the form is there.
    enter: bool,
    /// Somebody is in the form, so the rows beside it may show.
    entered: bool,
    /// Where the keyboard was when the rows made room for the results. Any
    /// other field brings them back.
    left_at: Option<FocusHandle>,
    /// The field that has the keyboard: leaving it keeps what is in it.
    field: Option<usize>,
    /// The step, and the place in its form where the keyboard was when the form
    /// was applied or taken back. The form that comes for it goes on there.
    stay: Option<(Id, usize)>,
    scope: Option<FocusHandle>,
    /// The form that the search for an action lies over. It is only drawn.
    behind: Option<(Shown, Picker)>,
    bounds: Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
}

impl StepForm {
    pub(super) fn new(cx: &App) -> Self {
        #[cfg(test)]
        one_field_at_a_time::turn_off();
        Self {
            scope: Some(cx.focus_handle()),
            ..Self::default()
        }
    }
}

impl Picker {
    fn menu_open(&self) -> bool {
        self.family_menu_open
            || matches!(&self.phase, Phase::Bindings(form) if form.list_open())
            || self
                .table_form
                .as_ref()
                .is_some_and(|form| form.menu_open())
    }

    /// Each field of this form means something alone, so no Apply is needed.
    pub(super) fn keeps_itself(&self) -> bool {
        match &self.phase {
            Phase::Bindings(form) => form.of_step() && !form.entry().http_get(),
            Phase::Loop(form) => form.of_step(),
            Phase::Configure(_, form) => form.changes_step(),
            _ => false,
        }
    }

    /// Everything in the form that takes the keyboard, in the order it shows.
    pub(super) fn stops(&self, cx: &App) -> Vec<FocusHandle> {
        match (&self.table_form, &self.phase) {
            (Some(form), _) => form.stops(cx),
            (None, Phase::Bindings(form)) => form.controls(cx),
            (None, Phase::Loop(form)) => form.controls(cx),
            (None, Phase::Call(form)) => form.controls(cx),
            (None, Phase::Configure(_, form)) => form.editor.field_order(&form.input, cx),
            (None, Phase::Search(_)) => {
                let predicate = { self.predicate.as_ref() }.map(|form| form.focus_controls(cx));
                let grouping = { self.grouping.as_ref() }.map(|form| form.focus_controls());
                predicate.or(grouping).unwrap_or_default()
            }
        }
    }

    /// Where the keyboard starts. A message goes on at the words that can be
    /// typed in.
    fn first_stop(&self, cx: &App) -> Option<FocusHandle> {
        match (&self.table_form, &self.phase) {
            (None, Phase::Configure(_, form)) => Some(form.input.focus_handle(cx)),
            // Its tabs are only there in a small window.
            (Some(form), _) => form.first_field(cx),
            _ => self.stops(cx).into_iter().next(),
        }
    }

    /// Bring what has the keyboard into view.
    pub(super) fn reveal_focus(&self, window: &mut Window, cx: &App) {
        match (&self.table_form, &self.phase) {
            (Some(form), _) => form.reveal_focus(window, cx),
            (None, Phase::Bindings(form)) => form.reveal_focus(window, cx),
            (None, Phase::Loop(form)) => form.reveal_focus(window),
            (None, Phase::Call(form)) => form.reveal_focus(window, cx),
            (None, Phase::Configure(_, form)) => {
                form.editor.reveal_focus(&form.input, window, cx);
            }
            (None, Phase::Search(_)) => {
                if let Some(form) = &self.predicate {
                    form.reveal_focus(window, cx);
                } else if let Some(form) = &self.grouping {
                    form.reveal_focus(window);
                }
            }
        }
    }
}

impl Studio {
    /// The form in the right panel is the one of the chosen step.
    pub(super) fn shows_step_form(&self) -> bool {
        self.step_form.of.is_some() && self.picker.is_some()
    }

    /// Its settings do not fit in a form, so the panel only shows them.
    pub(super) fn only_shows_step(&self, draft: &Draft) -> bool {
        let look = self.step_form.without.as_ref();
        look.is_some_and(|look| {
            Rc::ptr_eq(&look.session, &self.document_session)
                && look.revision == draft.document().revision()
                && Some(&look.step) == draft.selected.as_ref()
        })
    }

    /// Nobody asks for a form in a window that is not in front. The one of the
    /// chosen step comes by itself, also there.
    pub(super) fn may_open_form(&self, window: &Window) -> bool {
        window.is_window_active() || self.opens_quietly()
    }

    /// It opens by itself now, beside whatever else is open.
    pub(super) fn opens_quietly(&self) -> bool {
        self.step_form.quiet
    }

    /// The open form asks for an answer before anything else can go on.
    pub(super) fn form_waits(&self, cx: &App) -> bool {
        self.picker.as_ref().is_some_and(|picker| {
            self.step_form.of.is_none()
                || picker.leaving.pending.is_some()
                || !picker.keeps_itself() && picker.changed(cx)
        })
    }

    /// The form of the chosen step holds something that the workflow does not.
    pub(super) fn step_form_changed(&self, cx: &App) -> bool {
        self.shows_step_form() && { self.picker.as_ref() }.is_some_and(|picker| picker.changed(cx))
    }

    pub(super) fn step_form_has_keys(&self, window: &Window, cx: &App) -> bool {
        self.shows_step_form() && { self.step_form.scope.as_ref() }
            .is_some_and(|scope| scope.contains_focused(window, cx))
    }

    pub(super) fn forget_step_form(&mut self) {
        self.step_form.of = None;
    }

    /// Something else is about to open in the place of the form.
    pub(super) fn leave_step_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shows_step_form() && self.keep_step_form(window, cx) && !self.form_waits(cx) {
            self.put_step_form_away(window, cx);
        }
    }

    /// The search for an action stands beside the chosen step, so the panel
    /// goes on showing the form of it.
    pub(super) fn leave_step_form_behind(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shows_step_form() && self.keep_step_form(window, cx) && !self.form_waits(cx) {
            // A field that was just kept leaves no form until the next frame.
            self.settle_step_form(window, cx);
            self.step_form.behind = self.take_step_form(cx);
        }
    }

    /// What the panel shows while the search is open. Nothing in it can be
    /// pressed: the search takes every press until it closes.
    pub(super) fn draw_form_behind(
        &mut self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let searches = { self.picker.as_ref() }.is_some_and(Picker::only_searches);
        let (of, form) = self.step_form.behind.take()?;
        if !searches || self.step_to_show(window).as_ref() != Some(&of) {
            return None;
        }
        let search = self.picker.replace(form);
        self.step_form.of = Some(of);
        self.step_form.entered = false;
        let theme = self.theme();
        let drawn = { self.picker.as_ref() }
            .map(|form| self.picker(form, theme, window, cx))
            // Its parts have the names of those of the search.
            .map(|form| div().id("form-behind").absolute().inset_0().child(form));
        let form = std::mem::replace(&mut self.picker, search);
        self.step_form.behind = self.step_form.of.take().zip(form);
        drawn.map(IntoElement::into_any_element)
    }

    /// The panel is empty under a form that lies over it.
    pub(super) fn form_lies_behind(&self) -> bool {
        self.step_form.behind.is_some()
    }

    /// The form gets as narrow as its fields until somebody goes into it again.
    pub(super) fn leave_rows_of_step(&mut self, window: &Window, cx: &App) {
        self.step_form.left_at = window.focused(cx);
        self.step_form.entered = false;
        self.step_form.enter = false;
        self.step_form.stay = None;
    }

    pub(super) fn shown_step(&self) -> Option<&Id> {
        self.step_form.of.as_ref().map(|of| &of.step)
    }

    /// The step whose form says what the workflow says.
    pub(super) fn unchanged_step(&self, cx: &App) -> Option<Id> {
        let of = self.step_form.of.as_ref()?;
        (!self.step_form_changed(cx)).then(|| of.step.clone())
    }

    pub(super) fn enter_rows_of_step(&mut self) {
        self.step_form.entered = true;
        self.step_form.left_at = None;
    }

    /// Rows and code show beside the fields once somebody is in the form.
    pub(super) fn step_form_entered(&self) -> bool {
        !self.shows_step_form() || self.step_form.entered
    }

    fn step_to_show(&self, window: &Window) -> Option<Shown> {
        #[cfg(test)]
        if one_field_at_a_time::is_on() {
            return None;
        }
        let other = self.check_open()
            || self.stepping_beside()
            || self.property.is_some()
            || self.typed_json_edit.is_some()
            || self.variables.is_some()
            || self.binding_lens.is_some();
        if other || !self.can_edit_step() || !self.show_panel(Panel::Properties, window) {
            return None;
        }
        let draft = self.document.editable()?;
        Some(Shown {
            session: self.document_session.clone(),
            step: draft.selected.clone()?,
            revision: draft.document().revision(),
            look: (self.locale, self.theme().workspace),
        })
    }

    /// The form follows the chosen step. A form with something in it that the
    /// workflow does not have yet is kept first.
    pub(super) fn settle_step_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.is_none() && self.variables.is_none() {
            self.step_form.of = None;
        }
        let mut shown = self.step_to_show(window);
        let mut place = None;
        if self.shows_step_form() {
            // A way to a field of another step waits for the form of that step.
            if self.step_form.of == shown {
                self.follow_the_keyboard(window, cx);
            }
            if self.field_was_left(window, cx) {
                shown = self.step_to_show(window);
            } else {
                if self.step_form.of == shown || self.form_waits(cx) {
                    self.enter_step_form(window, cx);
                    return;
                }
                if !self.keep_step_form(window, cx) {
                    return;
                }
                let had_keys = self.step_form_has_keys(window, cx);
                place = self.put_step_form_away(window, cx);
                if had_keys && !self.show_panel(Panel::Properties, window) {
                    // The window got too narrow for the panel.
                    window.focus(&self.trigger(Side::Right, window).clone(), cx);
                }
            }
        }
        let Some(shown) = shown else {
            // Columns can be defined there that the form was missing.
            self.step_form.without = None;
            return;
        };
        if self.picker.is_some()
            || self.file_busy
            || cx.has_active_drag()
            || self.step_form.without.as_ref() == Some(&shown)
        {
            return;
        }
        // A list of commands or a menu that just opened keeps the keyboard.
        let stay = { self.step_form.stay.take() }.filter(|_| !self.blocked_beside_form(cx));
        if let Some((step, at)) = stay
            && step == shown.step
        {
            place = place.or(Some(at));
        }
        let (keys, canvas) = (window.focused(cx), self.scroll.offset());
        self.step_form.quiet = true;
        let card = self.card_of_step();
        self.open_form_of_step(card, window, cx);
        self.step_form.quiet = false;
        self.scroll.set_offset(canvas);
        let there = |picker: &Picker| Some(picker.stops(cx).get(place?)?.clone());
        match self.picker.as_ref().and_then(there).or(keys) {
            Some(keys) => window.focus(&keys, cx),
            None => window.blur(cx),
        }
        self.step_form.entered = false;
        self.step_form.field = None;
        if self.picker.is_some() {
            self.step_form.of = Some(shown);
            self.enter_step_form(window, cx);
            self.follow_the_keyboard(window, cx);
        } else {
            self.step_form.without = Some(shown);
        }
    }

    /// The keyboard went from one plain field to the next: what was typed is
    /// kept, as one edit. A field that is still missing elsewhere does not get
    /// in the way. A value that cannot be keeps the keyboard, and says why.
    fn field_was_left(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let field_of = |studio: &Self, window: &Window, cx: &App| {
            let picker = studio.picker.as_ref()?;
            match &picker.phase {
                Phase::Bindings(form) if picker.keeps_itself() => form.row_with_keys(window, cx),
                _ => None,
            }
        };
        let now = field_of(self, window, cx);
        let left = std::mem::replace(&mut self.step_form.field, now);
        let (Some(left), Some(at)) = (left, now) else {
            return false;
        };
        if left == at || !self.step_form_changed(cx) {
            return false;
        }
        let keys = window.focused(cx);
        if self.keep_step_form(window, cx) {
            return true;
        }
        if field_of(self, window, cx) == Some(left) {
            self.step_form.field = Some(left);
        } else if let Some(picker) = &mut self.picker {
            picker.error = None;
            if let Phase::Bindings(form) = &picker.phase {
                form.forget_refusal();
            }
            if let Some(keys) = keys {
                window.focus(&keys, cx);
            }
        }
        false
    }

    /// The form closes and comes back with what the workflow holds now. Who
    /// was in it stays at the same field, but Escape without a change leaves.
    pub(super) fn stay_in_step_form(&mut self, cancelled: bool, window: &Window, cx: &App) {
        let Some(of) = self.step_form.of.as_ref() else {
            return;
        };
        self.step_form.stay = self.picker.as_ref().and_then(|picker| {
            if cancelled && !picker.changed(cx) {
                return None;
            }
            let stops = picker.stops(cx);
            let at = stops.iter().position(|stop| stop.is_focused(window))?;
            Some((of.step.clone(), at))
        });
    }

    /// "Edit step", Enter and a double click go to the first field.
    pub(super) fn go_into_step_form(&mut self) {
        self.step_form.enter = true;
    }

    fn enter_step_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.step_form.enter) {
            return;
        }
        let first = { self.picker.as_ref() }.and_then(|picker| picker.first_stop(cx));
        if let Some(first) = first {
            window.focus(&first, cx);
        }
    }

    /// The handles that stand for a field of the chosen step, with its place
    /// among the fields of the action.
    /// Tab goes through the fields of the chosen step and then on to the rest of
    /// the window: nothing waits for an answer, so nothing holds the keyboard.
    /// False when the keyboard is at the end of the form or not in it.
    pub(super) fn tab_in_step_form(
        &self,
        backward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.form_waits(cx) || !self.step_form_has_keys(window, cx) {
            return false;
        }
        let Some(picker) = &self.picker else {
            return false;
        };
        let mut stops = self.stops_in_head(window);
        stops.extend(picker.stops(cx));
        // A value has a button for variables only when there are some.
        stops.retain(|stop| stop.is_rendered(window));
        let at = stops.iter().position(|stop| stop.is_focused(window));
        let next = match (at, backward) {
            (Some(at), false) => at.checked_add(1),
            (Some(at), true) => at.checked_sub(1),
            (None, false) => Some(0),
            (None, true) => None,
        };
        let Some(next) = next.and_then(|next| stops.get(next)) else {
            return false;
        };
        window.focus(next, cx);
        if let Phase::Bindings(form) = &picker.phase {
            form.navigated(window, cx);
        }
        picker.reveal_focus(window, cx);
        if let Some(form) = &picker.table_form {
            form.navigated(window, cx);
        }
        cx.notify();
        true
    }

    /// The buttons in the head of the form, before its first field.
    pub(super) fn stops_in_head(&self, window: &Window) -> Vec<FocusHandle> {
        let mut stops = vec![
            self.properties_menu.clone(),
            self.open_subflow_focus.clone(),
        ];
        stops.extend(self.binding_scroll.ways_back());
        stops.retain(|stop| stop.is_rendered(window));
        stops
    }

    fn ways_in(&self) -> impl Iterator<Item = (&FocusHandle, usize)> {
        let whole = [
            &self.message_focus,
            &self.condition_focus,
            &self.edit_all_focus,
        ];
        let fields = self.file_focus.iter().enumerate();
        fields
            .map(|(at, way)| (way, at))
            .chain(whole.into_iter().map(|way| (way, 0)))
    }

    /// Tab stops at them where the panel shows the fields as rows. In the form
    /// they only lead on. All copies of a handle share this.
    pub(super) fn tab_stops_at_ways(&self, stops: bool) {
        for (way, _) in self.ways_in() {
            let _ = way.clone().tab_stop(stops);
        }
    }

    /// Only the chosen step shows its form, as it always does.
    #[cfg(test)]
    pub(super) fn no_open_form(&self) -> bool {
        self.picker.is_none() || self.shows_step_form()
    }

    #[cfg(test)]
    pub(super) fn step_row_with_keys(&self, window: &Window, cx: &App) -> Option<usize> {
        match &self.picker.as_ref()?.phase {
            Phase::Bindings(form) => form.row_with_keys(window, cx),
            _ => None,
        }
    }

    /// The keyboard went on from the way to a field to the field itself.
    #[cfg(test)]
    pub(super) fn reached(&self, way: &FocusHandle, window: &Window, cx: &App) -> bool {
        let field = { self.file_focus.iter() }.position(|focus| focus == way);
        self.at_field(field.expect("a way to a field"), window, cx)
    }

    /// Where the fields of the chosen step show.
    #[cfg(test)]
    pub(super) fn fields_area(&self) -> Bounds<Pixels> {
        match self.picker.as_ref().map(|picker| &picker.phase) {
            Some(Phase::Bindings(form)) => form.scroll.bounds(),
            _ => self.binding_scroll.scroll.bounds(),
        }
    }

    /// Where the whole form of the chosen step shows.
    #[cfg(test)]
    pub(super) fn form_area(&self) -> Bounds<Pixels> {
        self.step_form.bounds.get().expect("the form was drawn")
    }

    /// The keyboard is at this field of the chosen step.
    #[cfg(test)]
    pub(super) fn at_field(&self, field: usize, window: &Window, cx: &App) -> bool {
        self.file_focus[field].is_focused(window)
            || self
                .picker
                .as_ref()
                .is_some_and(|picker| match &picker.phase {
                    Phase::Bindings(form) => form.at_field(field, window, cx),
                    _ => {
                        let stops = picker.stops(cx);
                        stops.get(field).is_some_and(|stop| stop.is_focused(window))
                    }
                })
    }

    fn go_to_field(&self, field: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &self.picker else {
            return;
        };
        if let Phase::Bindings(form) = &picker.phase
            && form.focus_field(field, window, cx)
        {
            return;
        }
        if let Some(first) = picker.first_stop(cx) {
            window.focus(&first, cx);
        }
    }

    fn follow_the_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(scope) = self.step_form.scope.clone() else {
            return;
        };
        let way = { self.ways_in() }.find(|(way, _)| way.is_focused(window));
        if let Some((_, field)) = way {
            self.go_to_field(field, window, cx);
        }
        let inside = scope.contains_focused(window, cx);
        let waits = { self.step_form.left_at.as_ref() }.is_some_and(|at| at.is_focused(window));
        // A menu elsewhere gives the keyboard back to the same field, which is
        // no way into the form.
        if inside && !waits {
            self.step_form.left_at = None;
        }
        if inside && !waits && !scope.is_focused(window) && !self.step_form.entered {
            self.step_form.entered = true;
            self.refresh_preview(cx);
        }
    }

    /// The step that this form was for is not the chosen one any more, or it
    /// changed. Gives the place of the keyboard in it.
    fn put_step_form_away(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<usize> {
        let (_, picker) = self.take_step_form(cx)?;
        let stops = picker.stops(cx);
        stops.iter().position(|stop| stop.is_focused(window))
    }

    fn take_step_form(&mut self, cx: &mut Context<Self>) -> Option<(Shown, Picker)> {
        let of = self.step_form.of.take();
        let picker = self.picker.take()?;
        if let Some(form) = &picker.table_form {
            self.retire_table_form(form);
        }
        self.forget_look();
        cx.notify();
        of.zip(Some(picker))
    }

    /// Give the workflow what is in the plain fields. False when one of them
    /// cannot be kept: the form stays, and says why.
    pub(super) fn keep_step_form(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(of) = self.step_form.of.clone() else {
            return true;
        };
        let changed = |picker: &Picker| picker.keeps_itself() && picker.changed(cx);
        if !self.picker.as_ref().is_some_and(changed) {
            return true;
        }
        if let Some(Picker {
            phase: Phase::Bindings(form),
            ..
        }) = &self.picker
        {
            form.end_composition(window, cx);
        }
        let keys = window.focused(cx).filter(|_| {
            let scope = self.step_form.scope.as_ref();
            scope.is_some_and(|scope| !scope.contains_focused(window, cx))
        });
        // The step of the form, also when another one was just chosen.
        let Some(draft) = self.document.editable_mut() else {
            return true;
        };
        let chosen = draft.selected.replace(of.step);
        self.submit_form(window, cx);
        let kept = self.picker.is_none();
        if kept {
            self.step_form.of = None;
            if let Some(draft) = self.document.editable_mut() {
                draft.selected = chosen;
            }
            if let Some(keys) = keys {
                window.focus(&keys, cx);
            }
        }
        kept
    }

    /// A press beside the form keeps what is in it, and then does its own work.
    pub(super) fn press_beside_step_form(
        &mut self,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let beside = self.step_form.bounds.get();
        let beside = beside.is_some_and(|bounds| !bounds.contains(&event.position));
        let menu = self.picker.as_ref().is_some_and(Picker::menu_open);
        if !self.shows_step_form() || !beside || menu {
            return;
        }
        let kept = self.keep_step_form(window, cx);
        if kept && self.shows_step_form() {
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
        if kept {
            super::form_leaving::press_again(event, window, cx);
        }
    }

    /// The form of the chosen step takes the keyboard as one place, and knows
    /// where it stands.
    pub(super) fn step_form_scope<E>(&self, form: E) -> AnyElement
    where
        E: InteractiveElement + ParentElement + IntoElement,
    {
        let Some(scope) = { self.step_form.scope.as_ref() }.filter(|_| self.shows_step_form())
        else {
            return form.into_any_element();
        };
        let bounds = self.step_form.bounds.clone();
        // "Edit step", Check and Where used name a field of the step. The form
        // has it, so the keyboard goes on to it from here.
        self.tab_stops_at_ways(false);
        let ways = { self.ways_in() }.map(|(way, _)| div().absolute().size_0().track_focus(way));
        let form = form
            .track_focus(scope)
            // The form fills the panel as the rows of a step did.
            .child(
                div()
                    .absolute()
                    .size_full()
                    .debug_selector(|| "properties-scroll".into()),
            )
            .child(
                gpui::canvas(move |area, _, _| bounds.set(Some(area)), |_, (), _, _| {})
                    .absolute()
                    .size_full(),
            )
            .children(ways);
        TabPlace::Beside.wrap(form).into_any_element()
    }
}

/// For tests of the rows themselves. The form of one field is what the repair
/// guide and the edit of several steps open: these tests come to it through the
/// list of fields in Properties. In a form that adds a step the results start
/// at the values that are there, as "Use an existing value" does.
#[cfg(test)]
pub(crate) mod one_field_at_a_time {
    thread_local! {
        static ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        static READY: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    }

    pub(crate) fn is_on() -> bool {
        ON.get()
    }

    /// For the window of this test.
    pub(crate) fn turn_on() {
        ON.set(true);
        READY.set(false);
    }

    /// A new step makes the values for its results, as it does in the app.
    pub(crate) fn with_ready_results() {
        READY.set(true);
    }

    pub(crate) fn has_ready_results() -> bool {
        READY.get()
    }

    pub(in crate::studio) fn turn_off() {
        ON.set(false);
        READY.set(true);
    }
}
