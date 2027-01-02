//! Stage content reads only the current draft. The form retains its controls,
//! validation, saved binding checks and command transaction.
use super::*;
#[path = "file_stages.rs"]
mod file_stages;
#[path = "instrument.rs"]
mod instrument;
#[path = "messages.rs"]
mod messages;
#[path = "pdf_pages_stage.rs"]
mod pdf_pages_stage;
#[path = "questions.rs"]
mod questions;
pub(super) use instrument::prepare;
pub(super) use questions::Questions;
#[path = "scalar_stage.rs"]
mod scalar_stage;
#[path = "text_change.rs"]
mod text_change;
use crate::ui::form_controls::{Control, Stage, control_for, stage_for};

/// Only inputs actually represented by the returned view leave the row loop.
/// The same key may also name an output (e.g. text.trim).
#[derive(Clone, Copy, Default)]
pub(super) struct Mounted(&'static [&'static str]);

impl Mounted {
    pub(super) fn mounts(self, field: &Field) -> bool {
        field.role == FieldRole::Input && self.0.contains(&field.key)
    }
}

const AMOUNT: Mounted = Mounted(&["duration"]);
const COMPARE: Mounted = Mounted(&["left", "right", "operator"]);
const DATE: Mounted = Mounted(&["value", "amount", "unit"]);

#[derive(Clone, Copy)]
struct Errors<'a> {
    form: &'a BindingForm,
    refusal: Option<(usize, &'static str)>,
    theme: Theme,
}

impl Errors<'_> {
    fn at(self, key: &str) -> Option<AnyElement> {
        let (index, reason) = self.refusal?;
        let field = self.form.rows.get(index)?.field;
        (field.role == FieldRole::Input && field.key == key).then(|| {
            inline_configuration_refusal::field_refusal(index, reason, self.theme)
                .into_any_element()
        })
    }
}

pub(super) fn render(
    studio: &Studio,
    form: &BindingForm,
    locale: Locale,
    theme: Theme,
    window: &Window,
    cx: &Context<Studio>,
    refusal: Option<(usize, &'static str)>,
) -> (Option<AnyElement>, Mounted) {
    let errors = Errors {
        form,
        refusal,
        theme,
    };
    let ui = instrument::Instrument {
        window,
        studio,
        form,
        locale,
        t: theme,
        errors,
        cx,
    };
    if let Some(view) = form.questions.as_ref().and_then(|q| q.view(&ui)) {
        return (Some(view), Mounted(&["schema"]));
    }
    let view = match stage_for(form.entry.id, form.entry.version) {
        Stage::PdfPages => pdf_pages_stage::render(&ui, window),
        Stage::File => file_stages::render(&ui, window),
        Stage::Message => messages::render(&ui),
        Stage::TextChange => text_change::render(&ui),
        Stage::Scalar => scalar_stage::render(&ui),
        Stage::Date => {
            let Some(date) = &form.date_stage else {
                return (None, Mounted::default());
            };
            return (
                Some(date.view(studio, locale, theme, window, cx, errors)),
                DATE,
            );
        }
        Stage::Amount
            if form.entry.wait_v2_insert()
                && form.rows.first().is_some_and(|r| r.choices.is_empty()) =>
        {
            if let Some(view) = form
                .wait_display_units
                .as_ref()
                .and_then(|v| v.amount_stage(studio, form, locale, theme, cx))
            {
                return (
                    Some(
                        div()
                            .flex_none()
                            .child(view)
                            .children(errors.at("duration"))
                            .into_any_element(),
                    ),
                    AMOUNT,
                );
            }
            None
        }
        Stage::Compare => {
            if let Some(view) = compare(studio, form, locale, theme, window, cx) {
                return (
                    Some(
                        div()
                            .flex_none()
                            .child(view)
                            .children(COMPARE.0.iter().filter_map(|key| errors.at(key)))
                            .into_any_element(),
                    ),
                    COMPARE,
                );
            }
            None
        }
        _ => None,
    };
    let mounted = if view.is_some() {
        instrument::profile(form.entry.id, form.entry.version)
    } else {
        Mounted::default()
    };
    (view, mounted)
}

#[test]
fn every_catalog_input_has_one_owner() {
    use lensweft_catalog::{ENTRIES, Kind, resolve};
    let mut inventory = [0usize; 3];
    for entry in ENTRIES {
        for v in 1..=3 {
            let Ok(profile) = resolve(entry.id, Some(v)) else {
                continue;
            };
            let Kind::Action(action) = &profile.kind else {
                continue;
            };
            let mounted = instrument::profile(entry.id, v);
            for key in mounted.0 {
                assert_eq!(
                    action
                        .fields
                        .iter()
                        .filter(|f| f.role == FieldRole::Input && f.key == *key)
                        .count(),
                    1
                );
            }
            for field in action.fields {
                let stage_count = mounted
                    .0
                    .iter()
                    .filter(|&&key| key == field.key && field.role == FieldRole::Input)
                    .count();
                let rows = usize::from(!mounted.mounts(field));
                assert_eq!(stage_count + rows, 1, "{}@{v}.{}", entry.id, field.key);
                // The inventory includes directed references as well as literal inputs.
                // Extra version profiles still pass through the ownership check above.
                if v == 1 || entry.id == lensweft_catalog::SYSTEM_WAIT_ID {
                    match field.role {
                        FieldRole::Input => inventory[0] += 1,
                        FieldRole::VariableInput => inventory[1] += 1,
                        FieldRole::CredentialInput => inventory[2] += 1,
                        FieldRole::Output => {}
                    }
                }
            }
        }
    }
    assert_eq!(inventory, [328, 73, 2]);
}
use crate::ui::form_controls::field::{Draft as FieldDraft, Field as Spec, FieldEditor, Literal};
use gpui_component::{
    Sizable,
    button::{Button, ButtonVariants},
    calendar::{Calendar, CalendarEvent, CalendarState, Date, Matcher},
    popover::Popover,
};
use kit_jiff::civil::{self, Weekday};

pub(super) struct DateStage {
    open: Rc<std::cell::Cell<bool>>,
    calendar: Entity<CalendarState>,
    number: Entity<FieldEditor>,
    day: Entity<TextInput>,
    amount: Entity<TextInput>,
    _subscriptions: Vec<gpui::Subscription>,
}

impl DateStage {
    pub(super) fn mount(
        form: &BindingForm,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) -> Option<Self> {
        if !one_field::lists()
            || !ui::studio_kit_ready(cx)
            || form.batch.is_some()
            || stage_for(form.entry.id, form.entry.version) != Stage::Date
            || form.entry.id != "date.add"
        {
            return None;
        }
        let [date, count, unit, ..] = form.rows.as_slice() else {
            return None;
        };
        if date.field.key != "value"
            || count.field.key != "amount"
            || !unit.goes_without_saying(cx)
            || !count.choices.is_empty()
        {
            return None;
        }
        let day = date.input.as_ref()?.entity().clone();
        let amount = count.literal()?.clone();
        let initial = day.read(cx).value().parse().ok();
        let calendar = cx.new(|cx| {
            let mut state = CalendarState::new(window, cx)
                .disabled_matcher(Matcher::custom(|d| d.year() < 1))
                .year_range((1, 10_000));
            state.set_date(Date::Single(initial), window, cx);
            state
        });
        let literal = Literal::Number {
            value: amount.read(cx).value().parse().ok(),
            unit: locale.label(Msg::Source("days", "ngày")).into(),
        };
        let spec = Spec {
            id: "date-add-amount".into(),
            label: form_label(form.entry, count.field, locale).into(),
            example: "".into(),
            locale,
            disabled: false,
            error: None,
            earlier: vec![],
            selected: None,
        };
        let number = cx.new(|cx| FieldEditor::new(spec, literal, window, cx));
        let target = day.clone();
        let open = Rc::new(std::cell::Cell::new(false));
        let popup = open.clone();
        let selected = cx.subscribe_in(
            &calendar,
            window,
            move |_, _, event: &CalendarEvent, window, cx| {
                if let CalendarEvent::Selected(Date::Single(Some(date))) = event {
                    popup.set(false);
                    window.focus(&target.focus_handle(cx), cx);
                    target.update(cx, |text, cx| {
                        text.restore_value(&date.to_string(), window, cx)
                    });
                    cx.notify();
                }
            },
        );
        let state = calendar.clone();
        let typed = cx.observe_in(&day, window, move |_, input, window, cx| {
            let date = input.read(cx).value().parse().ok();
            if state.read(cx).date().start() != date {
                state.update(cx, |state, cx| {
                    state.set_date(Date::Single(date), window, cx)
                });
            }
            cx.notify();
        });
        let target = amount.clone();
        let changed = cx.observe_in(&number, window, move |_, number, window, cx| {
            if let Some(FieldDraft::Number(text)) = number.read(cx).draft(cx)
                && target.read(cx).value() != text.as_ref()
            {
                target.update(cx, |input, cx| input.restore_value(&text, window, cx));
                cx.notify();
            }
        });
        Some(Self {
            open,
            calendar,
            number,
            day,
            amount,
            _subscriptions: vec![selected, typed, changed],
        })
    }

    pub(super) fn composing(&self, cx: &App) -> bool {
        self.number.read(cx).draft(cx).is_none()
    }

    pub(super) fn number_focus(&self, cx: &App) -> FocusHandle {
        self.number.read(cx).number_focus(cx)
    }

    fn view(
        &self,
        studio: &Studio,
        locale: Locale,
        theme: Theme,
        window: &Window,
        cx: &Context<Studio>,
        errors: Errors<'_>,
    ) -> AnyElement {
        let form = errors.form;
        let row = &form.rows[0];
        let typed = row.is_typed();
        let offered = studio.offered(form, 0, locale);
        let mut source = (!offered.is_empty()).then(|| {
            let chosen = offered.iter().find(|(pick, _)| {
                matches!(pick, one_field::Picked::Data(at) if row.selected() == row.choices.get(*at))
            });
            let name = chosen.unwrap_or(&offered[0]).1.clone();
            let title = locale.label(Msg::Source("Start from", "Bắt đầu từ"));
            let trigger = button(theme, &row.focus)
                .track_focus(&row.focus).h(px(27.)).px_2().max_w(px(136.)).border_0()
                .bg(rgb(theme.selection)).text_color(rgb(theme.accent))
                .aria_label(format!("{title} {name}")).child(div().truncate().child(name));
            studio.field_list(form, 0, trigger, offered, cx)
        });
        let day = typed
            .then(|| Day::from_wire(self.day.read(cx).value()))
            .flatten();
        let amount = self.amount.read(cx).value().parse::<i64>().ok();
        let result = day.and_then(|date| date.checked_add_days(amount?));
        let editing = self.day.focus_handle(cx).is_focused(window) || day.is_none();
        let calendar = self.calendar.clone();
        let open = self.open.clone();
        let shortcut = open.clone();
        let trigger = Button::new("pick-start-date")
            .ghost()
            .small()
            .accessibility_label(locale.label(Msg::Source("Choose a date", "Chọn ngày")))
            .p_0()
            .w_full()
            .h(px(50.))
            .justify_start()
            .child(date_pair(day, false, locale, theme).absolute().left_0());
        let picker = Popover::new("start-calendar")
            .open(open.get())
            .anchor(gpui::Anchor::TopLeft)
            .track_focus(&calendar.read(cx).focus_handle)
            .trigger(trigger)
            .on_open_change(cx.listener(move |_, show: &bool, _, cx| {
                open.set(*show);
                cx.notify();
            }))
            .content(move |_, _, _| {
                Calendar::new(&calendar)
                    .small()
                    .first_day_of_week(Weekday::Monday)
                    .border_0()
                    .p_0()
            });
        div()
            .id("date-add-stage")
            .debug_selector(|| "date-add-stage".into())
            .flex_none()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .when_else(
                        typed,
                        |el| {
                            el.child(
                                div().flex().items_center().child(
                                    div()
                                        .on_key_down(cx.listener(
                                            move |_, event: &gpui::KeyDownEvent, w, c| {
                                                if event.keystroke.key == "down"
                                                    && event.keystroke.modifiers
                                                        == gpui::Modifiers::alt()
                                                {
                                                    shortcut.set(true);
                                                    w.prevent_default();
                                                    c.stop_propagation();
                                                    c.notify();
                                                }
                                            },
                                        ))
                                        .relative()
                                        .w(px(114.))
                                        .h(px(50.))
                                        .child(
                                            div()
                                                .absolute()
                                                .inset_0()
                                                .flex()
                                                .items_center()
                                                .when(!editing, |el| el.opacity(0.))
                                                .child(self.day.clone()),
                                        )
                                        .child(
                                            div()
                                                .absolute()
                                                .inset_0()
                                                .key_context(ui::KIT_SURFACE)
                                                .when(editing && !self.open.get(), |el| {
                                                    el.invisible()
                                                })
                                                .child(picker),
                                        ),
                                ),
                            )
                        },
                        |el| el.child(div().w(px(136.)).children(source.take())),
                    )
                    .child(div().text_color(rgb(theme.muted)).child("→"))
                    .when_else(
                        typed,
                        |el| el.child(date_pair(result, true, locale, theme)),
                        |el| {
                            el.child(div().text_color(rgb(theme.success)).children(amount.map(
                                |n| {
                                    let label = if n < 0 {
                                        Msg::Source("days earlier", "ngày trước")
                                    } else {
                                        Msg::Source("days later", "ngày sau")
                                    };
                                    format!("{} {}", n.unsigned_abs(), locale.label(label))
                                },
                            )))
                        },
                    ),
            )
            .children(errors.at("value"))
            .when_some(day, |root, start| {
                root.child(self.weeks(start, result.unwrap_or(start), locale, theme))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .w(px(137.))
                            .key_context(ui::KIT_SURFACE)
                            .capture_action(cx.listener(
                                |studio, action: &gpui_component::input::Enter, window, cx| {
                                    if !action.secondary && !action.shift {
                                        cx.stop_propagation();
                                        studio.submit(window, cx);
                                    }
                                },
                            ))
                            .child(self.number.clone()),
                    )
                    .children([7, 30, 90].map(|magnitude| {
                        let days = if amount.is_some_and(|n| n < 0) {
                            -magnitude
                        } else {
                            magnitude
                        };
                        let number = self.number.clone();
                        div()
                            .debug_selector(move || format!("date-preset-{days}"))
                            .child(
                                Button::new(("date-offset", magnitude as usize))
                                    .ghost()
                                    .small()
                                    .accessibility_label(format!(
                                        "{} {days}",
                                        locale.label(Msg::Source("Days to add", "Số ngày thêm"))
                                    ))
                                    .child(
                                        div()
                                            .when(amount == Some(days), |el| {
                                                el.text_color(rgb(theme.success))
                                                    .font_weight(FontWeight::BOLD)
                                            })
                                            .child(days.to_string()),
                                    )
                                    .on_click(move |_, window, cx| {
                                        number.update(cx, |editor, cx| {
                                            editor.set_number(days, window, cx)
                                        })
                                    }),
                            )
                    })),
            )
            .children(errors.at("amount"))
            .children(errors.at("unit"))
            .when_some(source, |el, source| {
                el.child(
                    div()
                        .flex()
                        .gap_1()
                        .items_center()
                        .text_size(px(12.))
                        .text_color(rgb(theme.muted))
                        .child(locale.label(Msg::Source("Start from", "Bắt đầu từ")))
                        .child(source)
                        .child(locale.label(Msg::Source("instead", "thay thế"))),
                )
            })
            .into_any_element()
    }

    fn weeks(&self, start: Day, end: Day, locale: Locale, t: Theme) -> Div {
        let delta = end.checked_days_since(start).unwrap_or_default();
        let (first, len) = if delta < 0 {
            (end, -delta)
        } else {
            (start, delta)
        };
        let lead = first.iso_weekday() - 1;
        let last = (lead + len) / 7;
        let labels = match locale {
            Locale::En => ["M", "T", "W", "T", "F", "S", "S"],
            Locale::Vi => ["T2", "T3", "T4", "T5", "T6", "T7", "CN"],
        };
        let mut block = div()
            .flex()
            .flex_col()
            .gap(px(3.))
            .text_size(px(12.))
            .child(
                div()
                    .flex()
                    .text_color(rgb(t.muted))
                    .children(labels.map(|s| div().flex_1().text_center().child(s))),
            );
        for week in if last > 5 {
            vec![0, 1, last]
        } else {
            (0..=last).collect()
        } {
            if last > 5 && week == last {
                block = block.child(div().text_center().text_color(rgb(t.muted)).child(format!(
                    "… {} {} …",
                    last - 2,
                    locale.label(Msg::Source("weeks", "tuần"))
                )));
            }
            block = block.child(
                div()
                    .flex()
                    .rounded_md()
                    .overflow_hidden()
                    .children((0..7).map(|i| {
                        let offset = week * 7 + i - lead;
                        let cell = div().flex_1().min_w_0().h(px(30.));
                        let Some(day) = first.checked_add_days(offset) else {
                            return cell;
                        };
                        let edge = offset == 0 || offset == len;
                        let inside = (0..=len).contains(&offset);
                        let target = self.day.clone();
                        let (_, _, d) = day.components();
                        let label = if d == 1 {
                            short_date(day, locale)
                        } else {
                            d.to_string()
                        };
                        cell.when(offset == 0, |el| el.rounded_l_lg())
                            .when(offset == len, |el| el.rounded_r_lg())
                            .when(edge, |el| el.bg(rgb(t.run)))
                            .when(inside && !edge, |el| el.bg(gpui::rgba((t.run << 8) | 0x24)))
                            .child(
                                Button::new(("day", (week * 7 + i) as usize))
                                    .ghost()
                                    .small()
                                    .tab_stop(false)
                                    .w_full()
                                    .h_full()
                                    .p_0()
                                    .accessibility_label(day.to_string())
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(rgb(if edge {
                                                t.on_run
                                            } else if inside {
                                                t.ink
                                            } else {
                                                t.muted
                                            }))
                                            .when(edge, |el| el.font_weight(FontWeight::BOLD))
                                            .child(label),
                                    )
                                    .on_click(move |_, w, c| {
                                        target.update(c, |input, c| {
                                            if !input.is_composing() {
                                                input.restore_value(&day.to_string(), w, c)
                                            }
                                        })
                                    }),
                            )
                    })),
            );
        }
        block
    }
}
use lensweft_editor::Date as Day;
fn civil_day(day: Day) -> civil::Date {
    let (y, m, d) = day.components();
    civil::date(y as i16, m as i8, d as i8)
}
fn short_date(day: Day, locale: Locale) -> String {
    let (_, m, d) = day.components();
    match locale {
        Locale::En => format!("{d} {}", civil_day(day).strftime("%b")),
        Locale::Vi => format!("{d} thg {m}"),
    }
}
fn date_pair(day: Option<Day>, result: bool, locale: Locale, t: Theme) -> Div {
    let caption = day.map(|day| match locale {
        Locale::En => civil_day(day).strftime("%A, %Y").to_string(),
        Locale::Vi => format!(
            "{}, {}",
            [
                "Thứ hai",
                "Thứ ba",
                "Thứ tư",
                "Thứ năm",
                "Thứ sáu",
                "Thứ bảy",
                "Chủ nhật"
            ][(day.iso_weekday() - 1) as usize],
            day.components().0
        ),
    });
    div()
        .flex()
        .flex_col()
        .when(result, |el| el.items_end())
        .child(
            div()
                .font_weight(FontWeight::BOLD)
                .text_size(px(22.))
                .line_height(px(28.))
                .when(result, |el| el.text_color(rgb(t.success)))
                .child(
                    day.map(|d| short_date(d, locale))
                        .unwrap_or_else(|| "—".into()),
                ),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(rgb(t.muted))
                .children(caption),
        )
}
impl Studio {
    pub(in crate::studio) fn comparison_tile(&self, entry: &Entry, theme: Theme) -> Option<Div> {
        let Phase::Bindings(form) = &self.picker.as_ref()?.phase else {
            return None;
        };
        if entry.id != "number.compare" || !std::ptr::eq(entry, form.entry()) {
            return None;
        }
        let op = form
            .rows
            .iter()
            .find(|row| row.field.key == "operator")?
            .option()?;
        Some(
            library::tile_ground()
                .bg(rgb(theme.selection))
                .text_color(rgb(theme.accent))
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(sign(op)),
        )
    }
}

fn sign(key: &str) -> &'static str {
    match key {
        "eq" => "=",
        "ne" => "≠",
        "lt" => "<",
        "le" => "≤",
        "gt" => ">",
        "ge" => "≥",
        _ => "—",
    }
}

/// Use exactly the options already admitted for this row, in wire order.
/// The form owns the focus stop and the Kit group owns its pointer actions.
pub(super) fn segments(
    form: &BindingForm,
    at: usize,
    locale: Locale,
    t: Theme,
    cx: &Context<Studio>,
) -> Option<AnyElement> {
    use gpui_component::button::{Toggle, ToggleGroup};
    let op = form.rows.get(at)?;
    let control = control_for(
        form.entry.id,
        form.entry.version,
        &op.field.role,
        op.field.key,
    )?;
    let signs = control == Control::Comparison;
    let logic = form.entry.id.starts_with("boolean.")
        && op.field.ty == FieldType::Boolean
        && op.selected().is_none();
    if !matches!(
        control,
        Control::Switch | Control::Segments | Control::Comparison
    ) || !op.field.required
        || (!logic && !op.choices.is_empty())
        || !(2..=6).contains(&op.fixed_choices())
        || (signs && op.options != lensweft_catalog::NUMBER_COMPARE_OPERATORS)
    {
        return None;
    }
    let titles: Vec<_> = (1..=op.fixed_choices())
        .map(|i| {
            if logic {
                locale
                    .label(if i == 1 {
                        Msg::Source("Yes", "Có")
                    } else {
                        Msg::Source("No", "Không")
                    })
                    .into()
            } else {
                op.fixed_title(form.entry.id, i, locale)
            }
        })
        .collect();
    if !signs
        && titles
            .iter()
            .map(|title| title.chars().count())
            .sum::<usize>()
            > 26
    {
        return None;
    }
    let name = form_label(form.entry, op.field, locale);
    let focus = op.focus.clone();
    let group = crate::ui::form_controls::field::segment_track(
        t,
        ToggleGroup::new(("binding-segments", at)),
    )
    .single()
    .segmented()
    .small()
    .w_full()
    .accessibility_label(name)
    .children(titles.iter().enumerate().map(|(i, title)| {
        let selected = op.index == i + 1;
        Toggle::new((gpui::SharedString::from(format!("binding-{at}")), i))
            .flex_1()
            .px_1()
            .checked(selected)
            .map(|toggle| {
                if signs {
                    toggle.tooltip(title.clone()).child(sign(op.options[i]))
                } else {
                    // The group name alone is lost when a reader visits an
                    // individual toggle. Kit uses the tooltip for an unlabeled child.
                    toggle
                        .tooltip(format!("{name} {title}"))
                        .child(title.clone())
                }
            })
            .map(|el| crate::ui::form_controls::field::segment(el, t, selected))
    }))
    .on_click(cx.listener(move |s, checks: &Vec<bool>, w, c| {
        if let Some(i) = checks.iter().position(|v| *v) {
            s.stage_binding_choice(
                at,
                &focus,
                BindingChoiceIntent::Pick(one_field::Picked::Fixed(i + 1)),
                w,
                c,
            );
        }
    }));
    Some(
        div()
            .id(("binding-signs", at))
            // While the data menu is open its trigger receives the choice.
            .when(!(logic && form.list_is_open(at)), |d| {
                d.track_focus(&op.focus)
            })
            .rounded_md()
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(move |el| el.border_color(rgb(t.focus)))
            .key_context(ui::KIT_SURFACE)
            // Pointer focus can be on a Kit toggle inside the form stop.
            // Handle direction keys before Kit moves focus without selecting.
            .capture_key_down(cx.listener({
                let focus = op.focus.clone();
                let current = op.index.saturating_sub(1);
                let count = titles.len();
                let has_data = logic && !op.choices.is_empty();
                move |s, event: &gpui::KeyDownEvent, w, c| {
                    if !focus.contains_focused(w, c)
                        || event.keystroke.modifiers != gpui::Modifiers::default()
                    {
                        return;
                    }
                    let index = match event.keystroke.key.as_str() {
                        "enter" if has_data => {
                            c.stop_propagation();
                            w.prevent_default();
                            if !event.is_held {
                                s.open_field_list(at, true, w, c);
                            }
                            return;
                        }
                        "left" | "up" => (current + count - 1) % count,
                        "right" | "down" => (current + 1) % count,
                        "space" => current,
                        "home" => 0,
                        "end" => count - 1,
                        _ => return,
                    };
                    c.stop_propagation();
                    w.prevent_default();
                    s.stage_binding_choice(
                        at,
                        &focus,
                        BindingChoiceIntent::Pick(one_field::Picked::Fixed(index + 1)),
                        w,
                        c,
                    );
                }
            }))
            .child(group)
            .into_any_element(),
    )
}

use crate::input::grouped;

// Picker labels may include scope and decoration. A stage shows the declaration.
fn stage_label(variables: &[Variable], (id, fallback): &(Id, String)) -> String {
    variables.iter().find(|v| &v.id == id).map_or_else(
        || fallback.clone(),
        |v| variable_label(v, &name_counts(variables)),
    )
}

fn selected_label(studio: &Studio, row: &Row) -> Option<String> {
    let selected = row.selected()?;
    let draft = studio.document.editable()?;
    Some(stage_label(draft.document().variables(), selected))
}

#[test]
fn stage_label_keeps_braces_written_in_the_declaration() {
    let variable = |id: &str, name: &str| Variable {
        id: Id::new(id).unwrap(),
        name: name.into(),
        ty: Scalar::Integer,
        scope: Scope::Input,
    };
    let vars = [variable("a", "Shop"), variable("b", "{Shop}")];
    let choice = (vars[1].id.clone(), "{{Shop}} · input".to_owned());
    assert_eq!(stage_label(&vars, &choice), "{Shop}");
}

fn compare(
    studio: &Studio,
    form: &BindingForm,
    locale: Locale,
    t: Theme,
    window: &Window,
    cx: &Context<Studio>,
) -> Option<AnyElement> {
    use lensweft_editor::scalar_ops::ScalarOperation;
    let [left, right, op, ..] = form.rows.as_slice() else {
        return None;
    };
    if form.entry.id != "number.compare"
        || left.field.key != "left"
        || right.field.key != "right"
        || op.options != lensweft_catalog::NUMBER_COMPARE_OPERATORS
        || !op.choices.is_empty()
    {
        return None;
    }
    let number = |row: &Row| {
        let value = row.literal()?.read(cx);
        if row.selected().is_some() || value.is_composing() {
            return None;
        }
        let Input::Integer(n) = pure::integer(row.field, value.value()).ok()? else {
            return None;
        };
        Some(n)
    };
    let caption = |row: &Row| {
        number(row)
            .map(|n| grouped(n, locale))
            .or_else(|| selected_label(studio, row))
    };
    let operand = |i: usize, row: &Row| {
        let mut line = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .items_center()
            .gap_1();
        let choices = studio.offered(form, i, locale);
        if let Some(input) = row.shown_input() {
            line = if let Some(n) =
                number(row).filter(|_| !input.focus_handle(cx).is_focused(window))
            {
                line.child(
                    div()
                        .w_full()
                        .relative()
                        .rounded_md()
                        .bg(rgb(t.panel))
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(22.))
                                .font_weight(FontWeight::BOLD)
                                .child(div().truncate().child(grouped(n, locale))),
                        )
                        .child(div().opacity(0.).child(input.clone())),
                )
            } else {
                line.child(input.clone())
            };
        } else if row.selected().is_some() {
            line = line.child(div().text_size(px(22.)).text_color(rgb(t.muted)).child("—"));
        }
        if !choices.is_empty() {
            let name = selected_label(studio, row).unwrap_or_else(|| {
                locale
                    .label(Msg::Source("Earlier result", "Kết quả trước"))
                    .to_owned()
            });
            let trigger = button(t, &row.focus)
                .track_focus(&row.focus)
                .h(px(25.))
                .px_1()
                .border_0()
                .aria_label(name.clone())
                .bg(rgb(t.selection))
                .rounded_md()
                .text_color(rgb(t.accent))
                .child(div().truncate().child(name));
            line = line.child(studio.field_list(form, i, trigger, choices, cx));
        }
        line
    };
    let result = number(left)
        .zip(number(right))
        .and_then(|(l, r)| ScalarOperation::Compare.compare(l, r, op.option()?));
    Some(
        div()
            .id("compare-stage")
            .debug_selector(|| "compare-stage".into())
            .flex_none()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(operand(0, left))
                    .child(
                        div()
                            .rounded_lg()
                            .bg(rgb(t.selection))
                            .text_color(rgb(t.accent))
                            .text_size(px(24.))
                            .px_3()
                            .py_2()
                            .child(sign(op.option().unwrap_or_default())),
                    )
                    .child(operand(1, right)),
            )
            .child(segments(form, 2, locale, t, cx)?)
            .when_some(
                caption(left).zip(caption(right)).zip(op.option()),
                |el, ((l, r), key)| {
                    let relation = match key {
                        "eq" => Msg::Source("equals", "bằng"),
                        "ne" => Msg::Source("does not equal", "khác"),
                        "gt" => Msg::Source("is more than", "lớn hơn"),
                        "ge" => Msg::Source("is at least", "lớn hơn hoặc bằng"),
                        "lt" => Msg::Source("is less than", "nhỏ hơn"),
                        "le" => Msg::Source("is at most", "nhỏ hơn hoặc bằng"),
                        _ => return el,
                    };
                    let sentence = format!("{l} {} {r}", locale.label(relation));
                    let outcome = match result {
                        Some(true) => locale.label(Msg::Source("Yes ·", "Có ·")),
                        Some(false) => locale.label(Msg::Source("No ·", "Không ·")),
                        None => locale.label(Msg::Source("Yes when", "Có khi")),
                    };
                    el.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_color(rgb(t.success))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(outcome),
                            )
                            .child(div().min_w_0().child(sentence)),
                    )
                },
            )
            .into_any_element(),
    )
}

#[cfg(all(test, target_os = "linux"))]
#[gpui::test]
fn mounted_date_stage(app: &mut gpui::TestAppContext) {
    mount(
        app,
        "date.add",
        1,
        "date",
        "2027-01-15",
        Some("-90"),
        "date-add-stage",
    );
}
#[cfg(all(test, target_os = "linux"))]
#[gpui::test]
fn mounted_wait_stage(app: &mut gpui::TestAppContext) {
    mount(app, "system.wait", 2, "amount", "5", None, "wait-stage");
}
#[cfg(all(test, target_os = "linux"))]
#[gpui::test]
fn mounted_compare_stage(app: &mut gpui::TestAppContext) {
    mount(
        app,
        "number.compare",
        1,
        "compare",
        "1150",
        Some("500"),
        "compare-stage",
    );
}
#[cfg(all(test, target_os = "linux"))]
#[gpui::test]
fn mounted_compact_form(app: &mut gpui::TestAppContext) {
    mount(
        app,
        "text.case",
        1,
        "compact",
        "Invoice number",
        None,
        "r4-config-fields-aperture",
    );
}
#[cfg(all(test, target_os = "linux"))]
fn mount(
    app: &mut gpui::TestAppContext,
    id: &'static str,
    version: u32,
    stem: &str,
    first: &str,
    second: Option<&str>,
    selector: &'static str,
) {
    use crate::ui::form_controls::field::gallery::{draw, renderer};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let _renderer = renderer(app);
    app.update(|cx| {
        ui::init_studio_kit(cx);
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) =
        app.add_window_view(|window, cx| Studio::with_preferences(window, cx, Err(())));
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(gpui::size(px(1366.), px(720.)));
    let mut wire: serde_json::Value =
        serde_json::from_slice(include_bytes!("../../fixtures/order-check.lwflow")).unwrap();
    if id == "date.add" {
        wire["variables"].as_array_mut().unwrap().push(
            serde_json::json!({"id":"invoice","name":"Invoice date","type":"Date","scope":"input"}),
        );
    }
    let Ok(OpenedWorkflow::Editable(flow)) = decode(&serde_json::to_vec(&wire).unwrap()) else {
        panic!()
    };
    studio.update_in(cx, |s, w, c| {
        s.home = None;
        s.locale = Locale::En;
        s.replace_document(Document::Editable(Box::new(Draft::new(flow))), "", w, c);
        w.activate_window();
        c.notify();
    });
    draw(cx);
    studio.update_in(cx, |s, w, c| {
        let draft = s.document.editable_mut().unwrap();
        draft.selected = Some(Id::new("b").unwrap());
        let target = draft.target_after_selection();
        s.stage_entry(
            crate::catalog::registered_entry(id, version).unwrap(),
            target,
            w,
            c,
        );
    });
    draw(cx);
    let before = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    cx.simulate_input(first);
    if let Some(second) = second {
        // The date source chip is a separate stop before the offset.
        cx.simulate_keystrokes(if stem == "date" { "tab tab" } else { "tab" });
        draw(cx);
        cx.simulate_input(second);
    }
    let capture = |stem: &str, cx: &mut gpui::VisualTestContext| {
        cx.simulate_mouse_move(gpui::point(px(30.), px(30.)), None, Default::default());
        for dark in [false, true] {
            studio.update(cx, |s, c| {
                s.apply_theme(dark, c);
                c.notify();
            });
            draw(cx);
            if let Some(dir) = std::env::var_os("LENSWEFT_FORM_GALLERY") {
                let name = format!("{stem}-{}.png", if dark { "dark" } else { "light" });
                cx.update(|w, _| w.render_to_image())
                    .unwrap()
                    .save(std::path::PathBuf::from(dir).join(name))
                    .unwrap();
            }
        }
    };
    if stem == "date" {
        let check = |expected: &str, cx: &mut gpui::VisualTestContext| {
            draw(cx);
            studio.read_with(cx, |s, c| {
                let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                    panic!()
                };
                assert_eq!(
                    form.date_stage.as_ref().unwrap().amount.read(c).value(),
                    expected
                );
            });
        };
        check("-90", cx);
        capture("negative", cx);
        let earlier = cx.debug_bounds("date-preset--7").unwrap();
        cx.simulate_click(earlier.center(), Default::default());
        check("-7", cx);
        studio.update_in(cx, |s, w, c| {
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!()
            };
            w.focus(&form.date_stage.as_ref().unwrap().number_focus(c), c);
        });
        draw(cx);
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("300");
        check("300", cx);
        capture("long", cx);

        draw(cx);
        let preset = cx.debug_bounds("date-preset-30").unwrap();
        cx.simulate_click(preset.center(), gpui::Modifiers::default());
    }
    if stem == "compare" {
        cx.simulate_keystrokes("tab");
        draw(cx);
        cx.simulate_keystrokes("end");
        draw(cx);
        cx.simulate_keystrokes("left");
    }
    draw(cx);
    capture(stem, cx);
    assert!(cx.debug_bounds(selector).is_some(), "{id}");
    studio.read_with(cx, |s, c| {
        assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
        let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
            panic!()
        };
        assert_eq!(form.entry.id, id);
        if stem == "compare" {
            assert_eq!(form.rows[2].option(), Some("gt"));
        }
        if stem != "date" {
            return;
        }
        let stage = form.date_stage.as_ref().unwrap();
        assert_eq!(stage.day.read(c).value(), "2027-01-15");
        assert_eq!(stage.amount.read(c).value(), "30");
    });

    // Reopen the serialized step, edit the mounted control and check the
    // document transaction independently of the new-step transaction.
    studio.update_in(cx, |s, w, c| s.submit(w, c));
    draw(cx);
    let (saved, selected) = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 1, "{id} add");
        (draft.workflow_bytes(), draft.selected.clone())
    });
    let Ok(OpenedWorkflow::Editable(flow)) = decode(&saved) else {
        panic!("reopen {id}")
    };
    studio.update_in(cx, |s, w, c| {
        let mut draft = Draft::new(flow);
        draft.selected = selected.clone();
        s.replace_document(Document::Editable(Box::new(draft)), "Saved", w, c);
        c.notify();
    });
    draw(cx);
    assert!(cx.debug_bounds(selector).is_some(), "saved {id}");
    assert!(
        cx.debug_bounds("properties-menu").is_some(),
        "step menu for {id}"
    );
    capture(&format!("saved-{stem}"), cx);
    studio.update_in(cx, |s, w, c| {
        let picker = s.picker.as_ref().unwrap();
        assert!(!picker.changed(c), "{id} clean");
        assert_eq!(s.document.editable().unwrap().workflow_bytes(), saved);
        let Phase::Bindings(form) = &picker.phase else {
            panic!()
        };
        w.focus(&form.first_focus(c), c);
    });
    draw(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(match stem {
        "date" => "2027-03-01",
        "compact" => "Second invoice",
        _ => "12",
    });
    draw(cx);
    // The selected step applies on submission without an insertion footer.
    studio.update_in(cx, |s, w, c| {
        assert!(s.step_form_changed(c), "{id} draft");
        s.submit(w, c);
    });
    draw(cx);
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 1, "{id} Apply");
        assert_eq!(draft.selected, selected);
        assert_ne!(draft.workflow_bytes(), saved);
    });
    // Undo the workflow edit, outside the text editor's local history.
    studio.update_in(cx, |s, w, c| w.focus(&s.focus, c));
    cx.simulate_keystrokes("ctrl-z");
    draw(cx);
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 0, "{id} Undo");
        let mut expected: serde_json::Value = serde_json::from_slice(&saved).unwrap();
        let actual: serde_json::Value = serde_json::from_slice(&draft.workflow_bytes()).unwrap();
        expected["revision"] = actual["revision"].clone();
        assert_eq!(actual, expected, "{id} restored");
    });
}

#[cfg(test)]
#[path = "w2_file_gallery.rs"]
mod w2_file_gallery;
