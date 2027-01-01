//! One control for each field: the text itself, with a small button in it that
//! takes data from an earlier step, or a list to choose from.
use super::*;
use crate::ui::menu::{self, Choice};

/// The one unit that a date can be moved by.
const DAY: &str = "day";

/// The list of units beside a duration.
pub(super) const UNITS: usize = usize::MAX;

/// Room for the button at the right of the text.
const ROOM: f32 = 36.;

const FROM_DATA: Msg = Msg::Source("Use data from a step", "Lấy dữ liệu từ bước trước");
const TYPE_AGAIN: Msg = Msg::Source("Type it instead", "Tự nhập");

/// What a list can put into a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Picked {
    Typed,
    Fixed(usize),
    Data(usize),
}

/// The guide that repairs a step still goes through the choices one by one.
#[cfg(test)]
pub(super) fn lists() -> bool {
    !crate::studio::step_shown::one_field_at_a_time::is_on()
}

#[cfg(not(test))]
pub(super) fn lists() -> bool {
    true
}

impl Row {
    pub(super) fn fixed_choices(&self) -> usize {
        if !self.options.is_empty() {
            self.options.len()
        } else if month_boundary_field(self.field) {
            MONTH_BOUNDARIES.len()
        } else {
            usize::from(
                self.collision.is_some()
                    || saved_file_write_text_path::is_encoding_field(self.field)
                    || self.closes_workbook(),
            )
        }
    }

    /// What a choice says before one is made.
    pub(super) fn nothing_chosen(&self) -> Msg {
        match self.field.required && lists() {
            true => Msg::Source("Choose", "Chọn"),
            false => Msg::NotSet,
        }
    }

    fn closes_workbook(&self) -> bool {
        let close = lensweft_catalog::resolve(crate::catalog::EXCEL_SESSION_CLOSE_ID, Some(1));
        let Ok(lensweft_catalog::Kind::Action(close)) = close.map(|entry| &entry.kind) else {
            return false;
        };
        self.field.key == "save" && { close.fields.iter() }
            .any(|field| std::ptr::eq(field, self.field))
    }

    /// Text is typed here. Data can take its place.
    pub(super) fn is_typed(&self) -> bool {
        self.input.is_some()
            && self.fixed_choices() == 0
            && match &self.text_modes {
                Some(mode) => mode.mode != TextMode::Variable,
                None => self.index == 0,
            }
    }

    /// An optional field that is not set is an empty one.
    pub(super) fn shown_input(&self) -> Option<&Entity<TextInput>> {
        let empty = || { self.input.as_ref() }.filter(|_| lists() && self.is_typed());
        self.literal()
            .or_else(|| empty().map(LiteralEditor::entity))
    }

    pub(super) fn picked(&self) -> Picked {
        if let Some((id, _)) = self.selected() {
            let at = { self.choices.iter() }.position(|(known, _)| known == id);
            return at.map_or(Picked::Typed, Picked::Data);
        }
        match self.fixed_choices() {
            0 => Picked::Typed,
            _ => Picked::Fixed(self.index),
        }
    }

    /// A new step starts with the usual answer where there is one.
    pub(super) fn start_with_usual(&mut self, cx: &mut Context<Studio>) {
        if self.says_days() {
            let input = self.input.as_ref().map(|input| input.entity().clone());
            if let Some(input) = input.filter(|input| input.read(cx).value().is_empty()) {
                input.update(cx, |input, _| input.start_with(DAY));
            }
        }
        let asks = self.field.required && self.field.ty != FieldType::Boolean;
        if asks && self.index == 0 && self.choices.is_empty() && self.fixed_choices() > 0 {
            self.index = 1;
        }
    }

    /// The name of the field before this one says it already: "Days to add".
    fn says_days(&self) -> bool {
        crate::catalog::date_add_v1_fields()
            .is_some_and(|[_, _, unit, _]| std::ptr::eq(unit, self.field))
    }

    /// Nothing to show and nothing to choose.
    pub(super) fn goes_without_saying(&self, cx: &App) -> bool {
        let days = || { self.literal() }.is_some_and(|input| input.read(cx).value() == DAY);
        // "Count characters" counts characters.
        let counts = self.options == ["unicode_scalar"] && self.index == 1;
        lists() && (counts || self.says_days() && days())
    }

    /// The one possible answer, which is not a choice.
    pub(super) fn only_answer(&self, id: &str, locale: Locale) -> Option<SharedString> {
        let encoding = saved_file_write_text_path::is_encoding_field(self.field);
        let one = self.fixed_choices() == 1 && self.choices.is_empty();
        (lists() && one && (encoding || self.index == 1)).then(|| self.fixed_title(id, 1, locale))
    }

    pub(super) fn fixed_title(&self, id: &str, at: usize, locale: Locale) -> SharedString {
        if let Some(option) = CsvReadOption::exact(self.field).filter(|_| !self.options.is_empty())
        {
            return option.choice_label(at, locale).into();
        }
        if at == 0 {
            return locale.label(self.nothing_chosen()).into();
        }
        if let Some(value) = self.options.get(at - 1) {
            return match (id, *value) {
                _ if browser_wait_condition(self.field) => browser_condition_title(value, locale),
                ("date.compare", "lt") => locale.label(Msg::Source("Is before", "Trước")),
                ("date.compare", "le") => {
                    locale.label(Msg::Source("Is on or before", "Trước hoặc đúng"))
                }
                ("date.compare", "gt") => locale.label(Msg::Source("Is after", "Sau")),
                ("date.compare", "ge") => {
                    locale.label(Msg::Source("Is on or after", "Sau hoặc đúng"))
                }
                _ => pure::choice_title(value, locale),
            }
            .into();
        }
        let words = if let Some(collision) = self.collision {
            collision.label(at)
        } else if let Some(boundary) =
            { MONTH_BOUNDARIES.get(at - 1) }.filter(|_| month_boundary_field(self.field))
        {
            month_boundary_label(*boundary)
        } else if self.closes_workbook() {
            excel_session_insert::CLOSE_WITHOUT_SAVING
        } else {
            saved_file_write_text_path::encoding_label(true)
        };
        locale.label(words).into()
    }

    /// Put in what was chosen. Typed text stays for the way back.
    pub(super) fn pick(&mut self, picked: Picked) {
        let id = match picked {
            Picked::Data(at) => self.choices.get(at).map(|(id, _)| id.clone()),
            _ => None,
        };
        if let Some(mode) = &mut self.text_modes {
            mode.mode = match id {
                Some(_) => TextMode::Variable,
                None => TextMode::Value,
            };
            mode.variable_id = id.or(mode.variable_id.take());
            return;
        }
        self.index = match picked {
            Picked::Typed => 0,
            Picked::Fixed(at) => at,
            Picked::Data(at) => self.options.len() + at + 1,
        };
    }

    /// Typing sets an optional field, and an empty one is not set.
    pub(super) fn follow_typing(&mut self, empty: bool) {
        if let Some(mode) = self.text_modes.as_mut().filter(|mode| mode.allow_unset) {
            mode.mode = match (mode.mode, empty) {
                (TextMode::Variable, _) => TextMode::Variable,
                (_, true) => TextMode::Unset,
                (_, false) => TextMode::Value,
            };
        }
    }
}

impl BindingForm {
    /// Leave room in the text for the button that is drawn over it.
    pub(super) fn make_room_for_data(&self, cx: &mut Context<Studio>) {
        for row in &self.rows {
            let data = !row.choices.is_empty() && row.fixed_choices() == 0;
            let room = if data { ROOM } else { 8. };
            if let Some(editor) = &row.input {
                editor
                    .entity()
                    .update(cx, |input, _| input.leave_room(room));
            }
        }
    }

    pub(in crate::studio) fn list_open(&self) -> bool {
        self.open.is_some()
    }

    pub(super) fn list_is_open(&self, at: usize) -> bool {
        self.open == Some(at)
    }
}

impl Studio {
    /// What the list of this field holds now.
    pub(super) fn offered(
        &self,
        form: &BindingForm,
        at: usize,
        locale: Locale,
    ) -> Vec<(Picked, SharedString)> {
        let Some(row) = form.rows.get(at) else {
            return Vec::new();
        };
        let mut offered = Vec::new();
        let fixed = row.fixed_choices();
        let empty = CsvReadOption::exact(row.field).is_some() || !row.field.required;
        if fixed > 0 {
            let first = usize::from(!empty);
            let fixed = first..=fixed;
            offered.extend(fixed.map(|at| {
                (
                    Picked::Fixed(at),
                    row.fixed_title(form.entry.id, at, locale),
                )
            }));
        }
        let own = form.saved_text_destination(row);
        let other = form.read_text_other_choice(at);
        let eligible = (!form.editing() && prior_text_picker::source(form.entry, row.field))
            .then(|| {
                let draft = self.document.editable()?;
                let picker = self.picker.as_ref()?;
                prior_text_picker::eligible_indices(draft, &picker.target, form, at).ok()
            })
            .map(Option::unwrap_or_default);
        let known = |index: &usize| eligible.as_ref().is_none_or(|some| some.contains(index));
        let data = { row.choices.iter().enumerate() }
            .filter(|(index, (id, _))| known(index) && Some(id) != own && Some(id) != other);
        let data: Vec<_> = data.collect();
        let short = |label: &str| {
            let name = field_anatomy::bare(label);
            name.split(" · ").next().unwrap_or(name).to_owned()
        };
        offered.extend(data.iter().map(|(index, (_, label))| {
            let name = short(label);
            let same = data.iter().filter(|(_, (_, other))| short(other) == name);
            let words = if same.count() > 1 {
                field_anatomy::bare(label).to_owned()
            } else {
                name
            };
            (Picked::Data(*index), words.into())
        }));
        if row.input.is_some() && fixed == 0 && !row.is_typed() {
            offered.push((Picked::Typed, locale.label(TYPE_AGAIN).into()));
        }
        offered
    }

    /// The field with its list: a whole field, or the small button in a text.
    pub(super) fn field_list(
        &self,
        form: &BindingForm,
        at: usize,
        trigger: Stateful<Div>,
        offered: Vec<(Picked, SharedString)>,
        cx: &Context<Self>,
    ) -> Div {
        let small = form.rows[at].is_typed();
        let picked = form.rows[at].picked();
        let chosen = offered.iter().position(|(one, _)| *one == picked);
        let items = { offered.iter().enumerate() }
            .map(|(at, (_, words))| {
                Some(Choice {
                    key: at.to_string().into(),
                    label: words.clone(),
                    checked: chosen == Some(at),
                })
            })
            .collect();
        let focus = form.rows[at].focus.clone();
        let studio = cx.entity().downgrade();
        let toggled = studio.clone();
        let opener = focus.clone();
        div()
            .when(!small, |frame| frame.w_full())
            .key_context(crate::ui::KIT_SURFACE)
            .child(menu::choices(
                format!("field-list-{at}"),
                (trigger, &opener),
                match small {
                    true => gpui::Anchor::TopRight,
                    false => gpui::Anchor::TopLeft,
                },
                form.open == Some(at),
                items,
                move |open, window, cx| {
                    let _ = toggled.update(cx, |studio, cx| {
                        studio.open_field_list(at, *open, window, cx)
                    });
                },
                move |key, window, cx| {
                    let picked = { key.parse::<usize>().ok() }.and_then(|key| offered.get(key));
                    let Some((picked, _)) = picked.cloned() else {
                        return;
                    };
                    let (studio, focus) = (studio.clone(), focus.clone());
                    // The list goes with the press, so its end asks for no focus.
                    let _ = studio.update(cx, |studio, _| studio.field_list_is_done());
                    // The stock menu moves the keyboard while it closes. It goes back
                    // to the field afterwards.
                    window.defer(cx, move |window, cx| {
                        let _ = studio.update(cx, |studio, cx| {
                            let intent = BindingChoiceIntent::Pick(picked);
                            studio.stage_binding_choice(at, &focus, intent, window, cx);
                        });
                    });
                },
            ))
    }

    /// An answer was chosen. What it does next gives the focus its place.
    pub(super) fn field_list_is_done(&mut self) {
        if let Some(Phase::Bindings(form)) = self.picker.as_mut().map(|picker| &mut picker.phase) {
            form.open = None;
        }
    }

    /// Escape and Tab close an open list first. The form stays.
    pub(in crate::studio) fn dismiss_field_list(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let open = match self.picker.as_ref().map(|picker| &picker.phase) {
            Some(Phase::Bindings(form)) => form.open,
            _ => None,
        };
        let Some(at) = open else { return false };
        self.open_field_list(at, false, window, cx);
        true
    }

    pub(super) fn open_field_list(
        &mut self,
        at: usize,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let busy = self.file_busy;
        let Some(Phase::Bindings(form)) = self.picker.as_mut().map(|picker| &mut picker.phase)
        else {
            return;
        };
        if open {
            if busy || form.composing(cx) {
                return;
            }
            form.open = Some(at);
        } else if form.open == Some(at) {
            form.open = None;
            let units = { form.wait_display_units.as_ref() }.filter(|_| at == UNITS);
            let focus = match units {
                Some(units) => units.list_focus().clone(),
                None => form.rows[at]
                    .active_local()
                    .and_then(|own| own.direct_focus.clone())
                    .unwrap_or_else(|| form.rows[at].focus.clone()),
            };
            // After the list has given the keyboard to its own button.
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        cx.notify();
    }

    /// The small button at the end of a text that data can take the place of.
    pub(in crate::studio) fn data_button(
        trigger: Stateful<Div>,
        theme: Theme,
        locale: Locale,
    ) -> Stateful<Div> {
        let words = locale.label(FROM_DATA);
        trigger
            .aria_label(words)
            .tooltip(crate::studio::commands::tip(theme, words))
            .flex()
            .items_center()
            .justify_center()
            .size(px(26.))
            .min_h(px(26.))
            .p_0()
            .border_color(gpui::transparent_black())
            .bg(gpui::transparent_black())
            .text_color(rgb(theme.accent))
            .child("{+}")
    }
}
