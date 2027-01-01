//! Lossless display-unit switching for the exact Wait and saved Request Input literals.
use super::*;
use crate::ui::menu::{self, Choice};
use lensweft_editor::workflow::{DurationLiteral, RequestInputTimeoutMillis, WaitDurationMillis};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Profile {
    WaitInsert,
    RequestSaved,
}

impl Profile {
    fn group_id(self) -> &'static str {
        match self {
            Self::WaitInsert => "wait-v2-display-unit",
            Self::RequestSaved => "request-timeout-v2-display-unit",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Unit {
    Milliseconds,
    Seconds,
    Minutes,
    Hours,
}

/// The largest unit that says it without a fraction: 90000 is 90 s.
pub(super) fn words(milliseconds: i64) -> String {
    let unit = Unit::ALL
        .into_iter()
        .rev()
        .find(|unit| milliseconds != 0 && milliseconds % i64::from(unit.factor()) == 0)
        .unwrap_or(Unit::Milliseconds);
    format!(
        "{} {}",
        milliseconds / i64::from(unit.factor()),
        unit.suffix()
    )
}

impl Unit {
    const ALL: [Self; 4] = [
        Self::Milliseconds,
        Self::Seconds,
        Self::Minutes,
        Self::Hours,
    ];

    const fn factor(self) -> u32 {
        match self {
            Self::Milliseconds => 1,
            Self::Seconds => 1_000,
            Self::Minutes => 60_000,
            Self::Hours => 3_600_000,
        }
    }

    const fn suffix(self) -> &'static str {
        match self {
            Self::Milliseconds => "ms",
            Self::Seconds => "s",
            Self::Minutes => "min",
            Self::Hours => "h",
        }
    }

    const fn selector(self, profile: Profile) -> &'static str {
        match (profile, self) {
            (Profile::WaitInsert, Self::Milliseconds) => "wait-v2-unit-ms",
            (Profile::WaitInsert, Self::Seconds) => "wait-v2-unit-s",
            (Profile::WaitInsert, Self::Minutes) => "wait-v2-unit-min",
            (Profile::WaitInsert, Self::Hours) => "wait-v2-unit-h",
            (Profile::RequestSaved, Self::Milliseconds) => "request-timeout-v2-unit-ms",
            (Profile::RequestSaved, Self::Seconds) => "request-timeout-v2-unit-s",
            (Profile::RequestSaved, Self::Minutes) => "request-timeout-v2-unit-min",
            (Profile::RequestSaved, Self::Hours) => "request-timeout-v2-unit-h",
        }
    }

    pub(super) fn request_label(self, locale: Locale) -> Option<&'static str> {
        Some(locale.label(match self {
            Self::Milliseconds => return None, // Keep the canonical milliseconds label.
            Self::Seconds => Msg::Source("Timeout (s)", "Thời gian chờ (giây)"),
            Self::Minutes => Msg::Source("Timeout (min)", "Thời gian chờ (phút)"),
            Self::Hours => Msg::Source("Timeout (h)", "Thời gian chờ (giờ)"),
        }))
    }

    pub(super) fn field_label(self, locale: Locale) -> &'static str {
        locale.label(match self {
            Self::Milliseconds => crate::catalog::WAIT_MILLISECONDS_LABEL,
            Self::Seconds => Msg::Source("Duration (s)", "Thời lượng (s)"),
            Self::Minutes => Msg::Source("Duration (min)", "Thời lượng (phút)"),
            Self::Hours => Msg::Source("Duration (h)", "Thời lượng (giờ)"),
        })
    }

    fn compact_name(self, locale: Locale) -> String {
        if self == Self::Milliseconds {
            return "ms".to_owned();
        }
        self.description(locale).to_lowercase()
    }

    fn description(self, locale: Locale) -> &'static str {
        locale.label(match self {
            Self::Milliseconds => Msg::Source("Milliseconds", "Mili giây"),
            Self::Seconds => Msg::Source("Seconds", "Giây"),
            Self::Minutes => Msg::Source("Minutes", "Phút"),
            Self::Hours => Msg::Source("Hours", "Giờ"),
        })
    }

    fn scale(self, whole: u32) -> Option<u32> {
        whole.checked_mul(self.factor())
    }

    fn whole_value(self, millis: u32) -> Option<String> {
        let scale = self.factor();
        millis
            .is_multiple_of(scale)
            .then(|| (millis / scale).to_string())
    }

    pub(super) fn parse(self, value: &str) -> Option<WaitDurationMillis> {
        let whole = WaitDurationMillis::from_wire(value)?.millis();
        WaitDurationMillis::new(self.scale(whole)?)
    }

    /// Request uses its original canonical decimal lexeme and positive typed
    /// bound, not the zero-inclusive Wait type.
    pub(super) fn parse_request(self, raw: &str) -> Option<RequestInputTimeoutMillis> {
        let decimal = (raw.len() <= 8).then(|| DurationLiteral::from_wire(raw))??;
        RequestInputTimeoutMillis::new(self.scale(decimal.as_wire().parse().ok()?)?)
    }

    pub(super) fn change(self, value: &str, next: Self) -> Option<String> {
        if value.is_empty() {
            return Some(String::new());
        }
        next.whole_value(self.parse(value)?.millis())
    }

    pub(super) fn change_request(self, value: &str, next: Self) -> Option<String> {
        if value.is_empty() {
            return Some(String::new());
        }
        next.whole_value(self.parse_request(value)?.millis())
    }
}

pub(super) const REQUIRED: Msg = Msg::Source(
    "Enter a whole duration from zero to 24 hours in the selected unit.",
    "Nhập thời lượng nguyên từ 0 đến 24 giờ theo đơn vị đã chọn.",
);

pub(super) const REQUEST_REQUIRED: Msg = Msg::Source(
    "Enter a positive whole timeout up to 24 hours in the selected unit.",
    "Nhập thời gian chờ nguyên dương không quá 24 giờ theo đơn vị đã chọn.",
);

const LOSSLESS_ONLY: Msg = Msg::Source(
    "This value cannot be shown as a whole number in that unit. Change or clear the value first.",
    "Không thể hiển thị giá trị này dưới dạng số nguyên theo đơn vị đó. Hãy đổi hoặc xóa giá trị trước.",
);

pub(super) struct Visit {
    profile: Profile,
    field: &'static Field,
    focuses: [FocusHandle; 4],
}

impl Visit {
    pub(super) fn new(
        entry: &Entry,
        mode: FormMode,
        rows: &[Row],
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        if one_field::lists()
            && matches!(mode, FormMode::Insert)
            && matches!(
                (entry.id, entry.version),
                ("system.confirm" | "system.request_input", 2)
            )
        {
            let row = rows.iter().find(|r| r.field.key == "timeout")?;
            row.input.as_ref()?.display_unit(Profile::RequestSaved)?;
            return Some(Self {
                profile: Profile::RequestSaved,
                field: row.field,
                focuses: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            });
        }
        let [row] = rows else {
            return None;
        };
        let (profile, field) = match saved_all::layout(entry, mode) {
            FormMode::Insert if entry.wait_v2_insert() => (
                Profile::WaitInsert,
                crate::catalog::wait_v2_authoring_field()?,
            ),
            FormMode::Single(selected) => {
                let [_, timeout, _] = crate::catalog::request_input_v2_fields()?;
                if !std::ptr::eq(selected, timeout)
                    || saved_request_input::selected_field(entry, mode).is_none()
                {
                    return None;
                }
                (Profile::RequestSaved, timeout)
            }
            _ => return None,
        };
        if !std::ptr::eq(field, row.field) {
            return None;
        }
        row.input.as_ref()?.display_unit(profile)?;
        Some(Self {
            profile,
            field,
            focuses: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
        })
    }

    pub(super) fn controls(&self, row: &Row) -> Option<&[FocusHandle]> {
        let shown = match one_field::lists() {
            true => &self.focuses[..1],
            false => &self.focuses[..],
        };
        (std::ptr::eq(self.field, row.field) && row.literal().is_some()).then_some(shown)
    }

    /// A new wait counts seconds. A saved one shows the largest unit that says
    /// it in a whole number.
    pub(super) fn start_plainly(
        &self,
        row: &mut Row,
        theme: Theme,
        locale: Locale,
        cx: &mut Context<Studio>,
    ) {
        let Some(editor) = &row.input else { return };
        let raw = editor.entity().read(cx).value().to_owned();
        let units = match raw.is_empty() {
            true => vec![Unit::Seconds],
            false => Unit::ALL.into_iter().rev().collect(),
        };
        let plain = { units.into_iter() }
            .find_map(|unit| editor.with_display_unit(self.profile, unit, theme, locale, cx));
        if plain.is_some() && raw != "0" {
            row.input = plain;
        }
    }

    pub(super) fn list_focus(&self) -> &FocusHandle {
        &self.focuses[0]
    }

    /// The unit beside the number. Another unit keeps the number: five seconds
    /// become five minutes.
    pub(super) fn amount_stage(
        &self,
        studio: &Studio,
        form: &BindingForm,
        locale: Locale,
        theme: Theme,
        cx: &Context<Studio>,
    ) -> Option<AnyElement> {
        use gpui_component::{
            Sizable,
            button::{Button, ButtonVariants},
        };
        let [row] = form.rows.as_slice() else {
            return None;
        };
        let literal = row.literal()?;
        let active = row.input.as_ref()?.display_unit(self.profile)?;
        let pin = Rc::new(DraftPin::current(studio)?);
        let painted = |unit| PaintedUnit {
            unit,
            pin: pin.clone(),
            literal: literal.clone(),
            focus: self.list_focus().clone(),
        };
        let step = |delta: i64| {
            let target = literal.clone();
            let label = if delta < 0 {
                Msg::Source("Decrease", "Giảm")
            } else {
                Msg::Source("Increase", "Tăng")
            };
            Button::new(("wait-step", usize::from(delta > 0)))
                .ghost()
                .rounded_full()
                .size(px(32.))
                .bg(rgb(theme.panel))
                .text_color(rgb(theme.muted))
                .small()
                .accessibility_label(locale.label(label))
                .child(if delta < 0 { "−" } else { "+" })
                .on_click(move |_, w, c| {
                    target.update(c, |input, c| {
                        let raw = input.value();
                        let Some(value) = raw
                            .parse::<u32>()
                            .ok()
                            .or_else(|| raw.is_empty().then_some(0))
                        else {
                            return;
                        };
                        let next = (i64::from(value) + delta).to_string();
                        if active.parse(&next).is_some() {
                            input.restore_value(&next, w, c);
                        }
                    })
                })
        };
        let mut menu = Some(self.unit_list(studio, form, row, locale, theme, cx)?);
        let units = Unit::ALL.into_iter().enumerate().map(|(i, unit)| {
            if unit == active {
                return div().flex_1().child(menu.take().unwrap());
            }
            let choice = painted(unit);
            div().flex_1().child(
                Button::new(("unit", i))
                    .ghost()
                    .small()
                    .w_full()
                    .accessibility_label(unit.description(locale))
                    .px_1()
                    .child(
                        div()
                            .text_size(px(metrics::CAPTION))
                            .child(unit.compact_name(locale)),
                    )
                    .on_click(cx.listener(move |s, _, w, c| choice.stage(s, theme, w, c))),
            )
        });
        let presets = [
            (1, Unit::Seconds),
            (10, Unit::Seconds),
            (30, Unit::Seconds),
            (1, Unit::Minutes),
            (5, Unit::Minutes),
        ];
        Some(
            div()
                .id("wait-stage")
                .debug_selector(|| "wait-stage".into())
                .flex_none()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .py_4()
                        .child(step(-1))
                        .child(
                            div()
                                .debug_selector(|| "wait-v2-duration".into())
                                .w(px(104.))
                                .child(literal.clone()),
                        )
                        .child(step(1)),
                )
                .child(
                    crate::ui::form_controls::field::segment_track(
                        theme,
                        div().flex().items_center(),
                    )
                    .children(units),
                )
                .child(div().flex().justify_between().children(
                    presets.into_iter().enumerate().map(|(i, (n, unit))| {
                        let choice = painted(unit);
                        Button::new(("wait-preset", i))
                            .ghost()
                            .small()
                            .accessibility_label(format!("{n} {}", unit.description(locale)))
                            .child(format!("{n} {}", unit.suffix()))
                            .on_click(cx.listener(move |s, _, w, c| {
                                choice.stage(s, theme, w, c);
                                if let Some(Picker {
                                    phase: Phase::Bindings(current),
                                    ..
                                }) = &s.picker
                                    && current
                                        .wait_display_units
                                        .as_ref()
                                        .is_some_and(|v| v.list_focus() == &choice.focus)
                                    && !s.file_busy
                                    && choice.pin.matches(s)
                                    && !current.composing(c)
                                    && let Some(editor) = &current.rows[0].input
                                    && editor.display_unit(Profile::WaitInsert) == Some(unit)
                                {
                                    editor.entity().update(c, |input, c| {
                                        input.restore_value(&n.to_string(), w, c)
                                    });
                                    c.notify();
                                }
                            }))
                    }),
                ))
                .into_any_element(),
        )
    }

    pub(super) fn unit_list(
        &self,
        studio: &Studio,
        form: &BindingForm,
        row: &Row,
        locale: Locale,
        theme: Theme,
        cx: &Context<Studio>,
    ) -> Option<AnyElement> {
        self.controls(row)?;
        let active = row.input.as_ref()?.display_unit(self.profile)?;
        let painted = |unit| {
            Some(PaintedUnit {
                unit,
                pin: Rc::new(DraftPin::current(studio)?),
                literal: row.literal()?.clone(),
                focus: self.list_focus().clone(),
            })
        };
        let units: Vec<_> = Unit::ALL.into_iter().filter_map(painted).collect();
        let items = { units.iter().enumerate() }
            .map(|(at, unit)| {
                Some(Choice {
                    key: at.to_string().into(),
                    label: unit.unit.description(locale).into(),
                    checked: unit.unit == active,
                })
            })
            .collect();
        let profile = self.profile;
        let trigger = button(theme, self.list_focus())
            .debug_selector(move || active.selector(profile).into())
            .track_focus(self.list_focus())
            .aria_label(locale.label(Msg::Source("Unit", "Đơn vị")))
            .w(px(if self.profile == Profile::WaitInsert {
                74.
            } else {
                105.
            }))
            .h(px(metrics::FIELD))
            .px_2()
            .bg(rgb(theme.workspace))
            .border_color(gpui::transparent_black())
            .when_else(
                self.profile == Profile::WaitInsert,
                |el| {
                    crate::ui::form_controls::field::segment(el, theme, true)
                        .w_full()
                        .px_1()
                        .justify_center()
                        .child(
                            div()
                                .text_size(px(metrics::CAPTION))
                                .font_weight(FontWeight::BOLD)
                                .child(active.compact_name(locale)),
                        )
                },
                |el| {
                    let one = row
                        .literal()
                        .is_some_and(|input| input.read(cx).value() == "1");
                    let label = match (locale, one, active) {
                        (Locale::En, true, Unit::Hours) => "hour",
                        (Locale::En, true, Unit::Minutes) => "minute",
                        (Locale::En, true, Unit::Seconds) => "second",
                        (Locale::En, true, Unit::Milliseconds) => "millisecond",
                        _ => active.description(locale),
                    };
                    el.child(div().flex_1().child(label))
                        .child(field_anatomy::value_mark(true, theme))
                },
            )
            .on_click(|_, _, _| {});
        let studio = cx.entity().downgrade();
        let toggled = studio.clone();
        let open = form.list_is_open(one_field::UNITS);
        Some(
            div()
                .key_context(crate::ui::KIT_SURFACE)
                .child(menu::choices(
                    "duration-units",
                    (trigger, self.list_focus()),
                    gpui::Anchor::TopLeft,
                    open,
                    items,
                    move |open, window, cx| {
                        let _ = toggled.update(cx, |studio, cx| {
                            studio.open_field_list(one_field::UNITS, *open, window, cx);
                        });
                    },
                    move |key, window, cx| {
                        let unit = { key.parse::<usize>().ok() }.and_then(|key| units.get(key));
                        let Some(unit) = unit.cloned() else { return };
                        let studio = studio.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = studio.update(cx, |studio, cx| {
                                studio.open_field_list(one_field::UNITS, false, window, cx);
                                unit.stage(studio, theme, window, cx);
                            });
                        });
                    },
                ))
                .into_any_element(),
        )
    }

    pub(super) fn field_label(&self, row: &Row, locale: Locale) -> Option<&'static str> {
        self.controls(row)?;
        if one_field::lists() {
            return matches!(self.profile, Profile::RequestSaved)
                .then(|| locale.label(Msg::Source("Wait up to", "Chờ tối đa")));
        }
        let unit = row.input.as_ref()?.display_unit(self.profile)?;
        match self.profile {
            Profile::WaitInsert => Some(unit.field_label(locale)),
            Profile::RequestSaved => unit.request_label(locale),
        }
    }

    fn current(&self, studio: &Studio, form: &BindingForm, row: &Row) -> bool {
        match self.profile {
            Profile::WaitInsert => {
                form.insertion_rows()
                    && form.entry.wait_v2_insert()
                    && form
                        .inert_insert_pin
                        .as_ref()
                        .is_some_and(|pin| pin.matches(studio))
            }
            Profile::RequestSaved if form.insertion_rows() => {
                matches!(
                    (form.entry.id, form.entry.version),
                    ("system.confirm" | "system.request_input", 2)
                ) && form
                    .inert_insert_pin
                    .as_ref()
                    .is_some_and(|pin| pin.matches(studio))
            }
            Profile::RequestSaved => {
                form.editing()
                    && form
                        .saved_field_pin
                        .as_ref()
                        .is_some_and(|pin| pin.matches(studio))
                    && studio.document.editable().is_some_and(|draft| {
                        draft.binding_target().as_ref() == form.edit.as_ref()
                            && saved_request_input::editable(draft, form.entry, row.field)
                    })
            }
        }
    }

    pub(super) fn render(
        &self,
        studio: &Studio,
        row: &Row,
        locale: Locale,
        theme: Theme,
        cx: &Context<Studio>,
    ) -> Option<AnyElement> {
        let focuses = self.controls(row)?;
        let literal = row.literal()?;
        let profile = self.profile;
        let active = row.input.as_ref()?.display_unit(profile)?;
        let pin = Rc::new(DraftPin::current(studio)?);
        let label = locale.label(Msg::Source("Display unit", "Đơn vị hiển thị"));
        let selected = locale.label(Msg::Source("Selected", "Đã chọn"));
        Some(
            div()
                .id(profile.group_id())
                .role(Role::Group)
                .aria_label(label)
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_size(px(metrics::CAPTION)).child(label))
                .child(div().flex().flex_wrap().gap_1().children(
                    Unit::ALL.into_iter().zip(focuses).map(|(unit, focus)| {
                        let painted = PaintedUnit {
                            unit,
                            pin: pin.clone(),
                            literal: literal.clone(),
                            focus: focus.clone(),
                        };
                        let title = unit.description(locale);
                        let title = if unit == active {
                            format!("{title} · {selected}")
                        } else {
                            title.to_owned()
                        };
                        button(theme, focus)
                            .debug_selector(move || unit.selector(profile).into())
                            .track_focus(focus)
                            .aria_label(title)
                            .when(unit == active, |chip| chip.border_color(rgb(theme.accent)))
                            .px_2()
                            .child(unit.suffix())
                            .on_click(cx.listener(move |studio, _, window, cx| {
                                painted.stage(studio, theme, window, cx);
                            }))
                    }),
                ))
                .into_any_element(),
        )
    }
}

#[derive(Clone)]
struct PaintedUnit {
    unit: Unit,
    pin: Rc<DraftPin>,
    literal: Entity<TextInput>,
    focus: FocusHandle,
}

impl PaintedUnit {
    fn stage(
        &self,
        studio: &mut Studio,
        theme: Theme,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) {
        if !window.is_window_active()
            || studio.file_busy
            || studio.variables.is_some()
            || studio.binding_lens.is_some()
            || studio.debugger.is_some()
            || studio.test_panel.is_some()
            || studio.live_presentation.is_some()
            || !self.pin.matches(studio)
            || !self.focus.is_rendered(window)
        {
            return;
        }
        let Some(Picker {
            phase: Phase::Bindings(form),
            ..
        }) = &studio.picker
        else {
            return;
        };
        let Some(visit) = &form.wait_display_units else {
            return;
        };
        let Some((at, row)) = form
            .rows
            .iter()
            .enumerate()
            .find(|(_, r)| std::ptr::eq(visit.field, r.field))
        else {
            return;
        };
        if !visit.current(studio, form, row)
            || form.composing(cx)
            || visit
                .controls(row)
                .is_none_or(|focuses| !focuses.iter().any(|focus| focus == &self.focus))
            || row.literal() != Some(&self.literal)
        {
            return;
        }
        let Some(editor) = row.input.as_ref() else {
            return;
        };
        if editor.display_unit(visit.profile) == Some(self.unit) {
            return;
        }
        let locale = studio.locale;
        let next = match one_field::lists() {
            true => editor.with_other_unit(self.unit, theme, locale, cx),
            false => editor.with_display_unit(visit.profile, self.unit, theme, locale, cx),
        };
        let Some(next) = next else {
            if let Some(picker) = &mut studio.picker {
                picker.error = Some(locale.label(LOSSLESS_ONLY));
            }
            cx.notify();
            return;
        };
        let focus = next.entity().focus_handle(cx);
        let Some(Picker {
            phase: Phase::Bindings(form),
            error,
            ..
        }) = &mut studio.picker
        else {
            return;
        };
        if form.entry.wait_v2_insert() && one_field::lists() {
            next.entity()
                .update(cx, |input, _| input.set_stage_number(44.));
        }
        if matches!(form.entry.id, "system.confirm" | "system.request_input") && one_field::lists()
        {
            next.entity()
                .update(cx, |input, _| input.set_stage_number(18.));
        }
        form.rows[at].input = Some(next);
        form.say_what_to_type(locale, cx);
        *error = None;
        window.focus(&focus, cx);
        form.reveal_focus(window, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::Unit;

    #[test]
    fn whole_units_map_to_one_bounded_wait_wire_without_rounding() {
        for (unit, edge) in Unit::ALL
            .into_iter()
            .zip(["86400000", "86400", "1440", "24"])
        {
            assert_eq!(unit.parse("0").unwrap().millis(), 0);
            assert_eq!(unit.parse(edge).unwrap().millis(), 86_400_000);
            for raw in ["01", "-1", "+1", "1.0", "1e0", "１", " 1 ", "86400001"] {
                assert!(unit.parse(raw).is_none(), "{unit:?} {raw}");
            }
        }
        assert!(Unit::Hours.parse("25").is_none());
        assert!(Unit::Minutes.parse("1441").is_none());
        assert!(Unit::Seconds.parse("86401").is_none());
        assert!(Unit::Hours.parse("86000000").is_none());
    }

    #[test]
    fn request_units_preserve_the_distinct_positive_millisecond_domain() {
        for (unit, edge) in Unit::ALL
            .into_iter()
            .zip(["86400000", "86400", "1440", "24"])
        {
            assert_eq!(unit.parse_request(edge).unwrap().millis(), 86_400_000);
            assert_eq!(unit.parse("0").unwrap().millis(), 0);
            for invalid in ["0", "01", "-1", "+1", "1.0", "1e0", "１", " 1 ", "86400001"] {
                assert!(unit.parse_request(invalid).is_none(), "{unit:?} {invalid}");
            }
            for next in Unit::ALL {
                let converted = unit.change_request(edge, next).unwrap();
                assert_eq!(next.parse_request(&converted), unit.parse_request(edge));
            }
        }
        assert!(Unit::Hours.parse_request("25").is_none());
        assert!(Unit::Hours.parse_request("86000000").is_none());
        assert!(
            Unit::Milliseconds
                .change_request("1001", Unit::Seconds)
                .is_none()
        );
        assert_eq!(
            Unit::Milliseconds
                .change_request("120000", Unit::Minutes)
                .as_deref(),
            Some("2")
        );
    }

    #[test]
    fn switching_units_preserves_the_exact_value_or_refuses_the_edit() {
        for source in Unit::ALL {
            for next in Unit::ALL {
                assert_eq!(source.change("", next).as_deref(), Some(""));
                assert_eq!(source.change("0", next).as_deref(), Some("0"));
                let raw = (86_400_000 / source.factor()).to_string();
                let converted = source.change(&raw, next).unwrap();
                assert_eq!(source.parse(&raw), next.parse(&converted));
                assert!(source.change("1.9", next).is_none());
            }
        }
        assert_eq!(Unit::Seconds.change("90", Unit::Minutes), None);
        assert_eq!(Unit::Milliseconds.change("1001", Unit::Seconds), None);
        assert_eq!(
            Unit::Minutes.change("90", Unit::Seconds).as_deref(),
            Some("5400")
        );
    }
}
