//! Lossless display-unit switching for the exact Wait and saved Request Input literals.
use super::*;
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

    pub(super) fn controls(&self, row: &Row) -> Option<&[FocusHandle; 4]> {
        (std::ptr::eq(self.field, row.field) && row.literal().is_some()).then_some(&self.focuses)
    }

    pub(super) fn field_label(&self, row: &Row, locale: Locale) -> Option<&'static str> {
        self.controls(row)?;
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
        let (Some(visit), [row]) = (&form.wait_display_units, form.rows.as_slice()) else {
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
        let Some(next) = editor.with_display_unit(visit.profile, self.unit, theme, locale, cx)
        else {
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
        form.rows[0].input = Some(next);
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
