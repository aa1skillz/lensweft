//! Draft-only controls. A parent supplies translated labels, stable keys and
//! only the earlier results that are legal for this directed field.
use crate::{
    catalog::Locale,
    style::{Theme, metrics},
    ui::{KIT_SURFACE, shown_theme},
};
use gpui::{
    Anchor, AnyElement, App, Entity, FocusHandle, Focusable, Role, SharedString, StyleRefinement,
    Subscription, Window, div, prelude::*, px, rgb, transparent_black,
};
use gpui_component::{
    Disableable, FocusableExt as _, IndexPath, Sizable,
    button::{Button, ButtonVariants, Toggle, ToggleGroup},
    calendar::{Calendar, CalendarEvent, CalendarState, Date, Matcher},
    input::{InputState, NumberInput, NumberInputEvent, StepAction},
    popover::Popover,
    searchable_list::{SearchableListItem, SearchableVec},
    select::{Select, SelectEvent, SelectState},
    switch::Switch,
    tag::Tag,
};
use kit_jiff::civil::{self, Weekday};

pub(crate) fn result_tag(t: Theme, name: SharedString) -> Tag {
    Tag::custom(
        rgb(t.selection).into(),
        rgb(t.accent).into(),
        transparent_black(),
    )
    .max_w_full()
    .child(div().truncate().child(name))
}

pub(crate) fn segment_track<T: Styled>(t: Theme, track: T) -> T {
    track.rounded_md().bg(rgb(t.panel)).p(px(3.))
}

pub(crate) fn segment<T: Styled + gpui::prelude::FluentBuilder>(
    control: T,
    t: Theme,
    active: bool,
) -> T {
    control
        .rounded_md()
        .h(px(30.))
        .text_size(px(12.))
        .text_color(rgb(t.muted))
        .when(active, |el| {
            el.bg(rgb(t.workspace))
                .text_color(rgb(t.ink))
                .font_weight(gpui::FontWeight::BOLD)
                .shadow_sm()
        })
}

#[derive(Clone)]
pub(crate) struct Item {
    pub key: SharedString,
    pub label: SharedString,
    pub symbol: Option<&'static str>,
}

impl Item {
    pub fn new(key: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            symbol: None,
        }
    }
}

impl SearchableListItem for Item {
    type Value = SharedString;
    fn title(&self) -> SharedString {
        self.label.clone()
    }
    fn value(&self) -> &SharedString {
        &self.key
    }
}

type Picker = SelectState<SearchableVec<Item>>;

fn picker(
    items: Vec<Item>,
    selected: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Picker> {
    let index = items
        .iter()
        .position(|i| Some(i.key.as_ref()) == selected)
        .map(IndexPath::new);
    cx.new(|cx| SelectState::new(SearchableVec::new(items), index, window, cx).searchable(true))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unit {
    Milliseconds,
    Seconds,
    Minutes,
    Hours,
}

impl Unit {
    pub fn milliseconds(self, amount: &str) -> Option<u64> {
        let factor = match self {
            Self::Milliseconds => 1,
            Self::Seconds => 1000,
            Self::Minutes => 60_000,
            Self::Hours => 3_600_000,
        };
        amount.parse::<u64>().ok()?.checked_mul(factor)
    }
}

pub(crate) enum Literal {
    Date(Option<civil::Date>),
    Number {
        value: Option<i64>,
        unit: SharedString,
    },
    Duration {
        amount: Option<u64>,
        unit: Unit,
    },
    Switch(Option<bool>),
    Segments(Vec<Item>, Option<SharedString>),
    Search(Vec<Item>, Option<SharedString>),
}

enum Editor {
    Date {
        calendar: Entity<CalendarState>,
        open: bool,
        focus: FocusHandle,
    },
    Number {
        input: Entity<InputState>,
        unit: SharedString,
    },
    Duration {
        input: Entity<InputState>,
        unit: Unit,
    },
    Switch(Option<bool>),
    Segments(Vec<Item>, Option<SharedString>),
    Search(Entity<Picker>),
}

/// Still a draft, including an incomplete number. The owning form validates
/// and submits a typed command separately. None while text is marked by an IME.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Draft {
    Earlier(SharedString),
    Date(Option<civil::Date>),
    Number(SharedString),
    Duration(SharedString, Unit),
    Switch(Option<bool>),
    Choice(Option<SharedString>),
}

pub(crate) struct Field {
    pub id: SharedString,
    pub label: SharedString,
    pub example: SharedString,
    pub locale: Locale,
    pub disabled: bool,
    pub error: Option<SharedString>,
    pub earlier: Vec<Item>,
    pub selected: Option<SharedString>,
}

pub(crate) struct FieldEditor {
    field: Field,
    editor: Editor,
    source: Entity<Picker>,
    remove: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

fn number(
    value: String,
    window: &mut Window,
    cx: &mut Context<FieldEditor>,
    subscriptions: &mut Vec<Subscription>,
) -> Entity<InputState> {
    let input = cx.new(|cx| {
        let mut state = InputState::new(window, cx).default_value(value);
        // The Kit default step goes through f64. Take the Kit step event so
        // integers above 2^53 never round, and do not replace marked text.
        state.set_step(None, window, cx);
        state
    });
    subscriptions.push(cx.subscribe_in(
        &input,
        window,
        |this, input, NumberInputEvent::Step(direction), window, cx| {
            if this.field.disabled || this.earlier(cx).is_some() {
                return;
            }
            input.update(cx, |state, cx| {
                if state.is_composing() {
                    return;
                }
                let text = state.value();
                let Ok(value) = (if text.is_empty() { "0" } else { &text }).parse::<i128>() else {
                    return;
                };
                let delta = match direction {
                    StepAction::Increment => 1,
                    StepAction::Decrement => -1,
                };
                let Some(next) = value.checked_add(delta) else {
                    return;
                };
                let in_range = if matches!(this.editor, Editor::Duration { .. }) {
                    u64::try_from(value).is_ok() && u64::try_from(next).is_ok()
                } else {
                    i64::try_from(value).is_ok() && i64::try_from(next).is_ok()
                };
                if in_range {
                    state.replace_all(next.to_string(), window, cx);
                }
            });
        },
    ));
    subscriptions.push(cx.observe(&input, |_, _, cx| cx.notify()));
    input
}

impl FieldEditor {
    pub fn new(
        field: Field,
        literal: Literal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let source = picker(field.earlier.clone(), field.selected.as_deref(), window, cx);
        let mut subscriptions = vec![cx.observe(&source, |_, _, cx| cx.notify())];
        subscriptions.push(cx.subscribe_in(
            &source,
            window,
            |this, _, event: &SelectEvent<SearchableVec<Item>>, window, cx| {
                if matches!(event, SelectEvent::Confirm(Some(_))) {
                    window.focus(&this.remove, cx);
                }
            },
        ));
        let editor = match literal {
            Literal::Date(value) => {
                let calendar = cx.new(|cx| {
                    let mut state = CalendarState::new(window, cx)
                        .disabled_matcher(Matcher::custom(|day| day.year() < 1))
                        .year_range((1, 10_000));
                    state.set_date(Date::Single(value), window, cx);
                    state
                });
                subscriptions.push(cx.subscribe_in(
                    &calendar,
                    window,
                    |this, _, _: &CalendarEvent, window, cx| {
                        if let Editor::Date { open, focus, .. } = &mut this.editor {
                            *open = false;
                            window.focus(focus, cx);
                            cx.notify();
                        }
                    },
                ));
                Editor::Date {
                    calendar,
                    open: false,
                    focus: cx.focus_handle().tab_stop(true),
                }
            }
            Literal::Number { value, unit } => Editor::Number {
                input: number(
                    value.map(|v| v.to_string()).unwrap_or_default(),
                    window,
                    cx,
                    &mut subscriptions,
                ),
                unit,
            },
            Literal::Duration { amount, unit } => Editor::Duration {
                input: number(
                    amount.map(|v| v.to_string()).unwrap_or_default(),
                    window,
                    cx,
                    &mut subscriptions,
                ),
                unit,
            },
            Literal::Switch(on) => Editor::Switch(on),
            Literal::Segments(items, selected) => Editor::Segments(items, selected),
            Literal::Search(items, selected) => {
                let state = picker(items, selected.as_deref(), window, cx);
                subscriptions.push(cx.observe(&state, |_, _, cx| cx.notify()));
                Editor::Search(state)
            }
        };
        Self {
            field,
            editor,
            source,
            remove: cx.focus_handle().tab_stop(true),
            _subscriptions: subscriptions,
        }
    }

    // Preserve a stale reference until the user explicitly removes it. The
    // owning form reports the validation error, never a fabricated literal.
    fn earlier<'a>(&'a self, cx: &'a App) -> Option<&'a SharedString> {
        self.source
            .read(cx)
            .selected_value()
            .or(self.field.selected.as_ref())
    }

    pub fn draft(&self, cx: &App) -> Option<Draft> {
        if let Some(id) = self.earlier(cx) {
            return Some(Draft::Earlier(id.clone()));
        }
        Some(match &self.editor {
            Editor::Date { calendar, .. } => Draft::Date(calendar.read(cx).date().start()),
            Editor::Duration { input, .. } | Editor::Number { input, .. }
                if input.read(cx).is_composing() =>
            {
                return None;
            }
            Editor::Number { input, .. } => Draft::Number(input.read(cx).value()),
            Editor::Duration { input, unit } => Draft::Duration(input.read(cx).value(), *unit),
            Editor::Switch(value) => Draft::Switch(*value),
            Editor::Segments(_, choice) => Draft::Choice(choice.clone()),
            Editor::Search(state) => Draft::Choice(state.read(cx).selected_value().cloned()),
        })
    }

    pub(crate) fn number_focus(&self, cx: &App) -> FocusHandle {
        let Editor::Number { input, .. } = &self.editor else {
            unreachable!()
        };
        input.focus_handle(cx)
    }

    pub(crate) fn set_number(&mut self, days: i64, window: &mut Window, cx: &mut Context<Self>) {
        if let Editor::Number { input, .. } = &self.editor
            && !input.read(cx).is_composing()
        {
            input.update(cx, |input, cx| {
                input.replace_all(days.to_string(), window, cx)
            });
        }
    }

    fn words(&self, en: &'static str, vi: &'static str) -> &'static str {
        match self.field.locale {
            Locale::En => en,
            Locale::Vi => vi,
        }
    }

    fn id(&self, part: &str) -> SharedString {
        format!("{}-{part}", self.field.id).into()
    }

    fn segments(
        &self,
        items: &[Item],
        selected: Option<&str>,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> ToggleGroup {
        let units = matches!(self.editor, Editor::Duration { .. });
        let id = self.id(if units { "unit" } else { "choice" });
        let label = if units {
            self.words("Time unit", "Đơn vị thời gian").into()
        } else {
            self.field.label.clone()
        };
        segment_track(t, ToggleGroup::new(id.clone()))
            .single()
            .segmented()
            .small()
            .accessibility_id(id.clone())
            .accessibility_label(label)
            .disabled(self.field.disabled)
            .w_full()
            .children(items.iter().enumerate().map(|(index, item)| {
                let active = selected == Some(item.key.as_ref());
                let toggle = Toggle::new((id.clone(), index))
                    .flex_1()
                    .when(!units, |toggle| toggle.min_w(px(44.)).px_2())
                    .when(units, |toggle| toggle.px_1())
                    .checked(active)
                    .map(|el| segment(el, t, active));
                if let Some(symbol) = item.symbol {
                    toggle.child(symbol).tooltip(item.label.clone())
                } else {
                    toggle.label(item.label.clone())
                }
            }))
            .on_click(cx.listener(|this, checks: &Vec<bool>, _, cx| {
                let Some(i) = checks.iter().position(|v| *v) else {
                    return;
                };
                match &mut this.editor {
                    Editor::Segments(items, current) => *current = Some(items[i].key.clone()),
                    Editor::Duration { unit, .. } => *unit = UNITS[i].0,
                    _ => return,
                }
                cx.notify();
            }))
    }

    fn select(&self, state: &Entity<Picker>, source: bool) -> Select<SearchableVec<Item>> {
        let label = if source {
            format!(
                "{} · {}",
                self.words("Use earlier result", "Dùng kết quả bước trước"),
                self.field.label
            )
            .into()
        } else {
            self.field.label.clone()
        };
        let id = self.id(if source { "source" } else { "choice" });
        let empty = self.words("No matches", "Không có kết quả");
        Select::new(state)
            .id(id.clone())
            .appearance(false)
            .accessibility_label(label)
            .accessibility_id(id)
            .placeholder(if source {
                SharedString::default()
            } else {
                self.field.example.clone()
            })
            .search_placeholder(self.words("Search…", "Tìm…"))
            .empty(move |_, _| div().p_2().child(empty))
            .highlight_matches(true)
            .menu_max_h(px(220.))
            .disabled(self.field.disabled || (source && self.field.earlier.is_empty()))
            .when(source, |this| {
                this.icon(gpui_component::Icon::default().path("variable.svg"))
                    .menu_width(px(256.))
                    .p_0()
                    .pr_2()
            })
            .w_full()
            .h(px(32.))
    }

    fn literal(&self, t: Theme, cx: &mut Context<Self>) -> AnyElement {
        let f = &self.field;
        let id = self.id("value");
        match &self.editor {
            Editor::Date {
                calendar,
                open,
                focus,
            } => {
                let date = calendar.read(cx).date().start();
                let text = date
                    .map(|d| d.strftime("%d/%m/%Y").to_string().into())
                    .unwrap_or_else(|| f.example.clone());
                let trigger = Button::new(id.clone())
                    .ghost()
                    .track_focus(focus)
                    .w_full()
                    .accessibility_label(format!("{} · {text}", f.label))
                    .accessibility_id(id)
                    .aria_expanded(*open)
                    .disabled(f.disabled)
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .justify_between()
                            .items_center()
                            .text_color(rgb(if date.is_some() { t.ink } else { t.muted }))
                            .child(text)
                            .child(crate::style::Icon::Calendar.glyph(t.muted)),
                    );
                if f.disabled {
                    return trigger.into_any_element();
                }
                let calendar = calendar.clone();
                Popover::new(self.id("days"))
                    .open(*open)
                    .anchor(Anchor::TopLeft)
                    .trigger_style(StyleRefinement::default().w_full())
                    .track_focus(&calendar.read(cx).focus_handle)
                    .trigger(trigger)
                    .on_open_change(cx.listener(|this, show: &bool, _, cx| {
                        if let Editor::Date { open, .. } = &mut this.editor {
                            *open = *show;
                            cx.notify();
                        }
                    }))
                    .content(move |_, _, _| {
                        div().debug_selector(|| "form-calendar".into()).child(
                            Calendar::new(&calendar)
                                .first_day_of_week(Weekday::Monday)
                                .border_0()
                                .p_0(),
                        )
                    })
                    .into_any_element()
            }
            Editor::Number { input, .. } | Editor::Duration { input, .. } => {
                let mut number = NumberInput::new(input)
                    .focus_ring(false)
                    .appearance(false)
                    .small()
                    .accessibility_label(f.label.clone())
                    .accessibility_id(id)
                    .placeholder(f.example.clone())
                    .disabled(f.disabled)
                    .w_full();
                if let Editor::Number { unit, .. } = &self.editor
                    && !unit.is_empty()
                {
                    number = number
                        .accessibility_label(format!("{} · {unit}", f.label))
                        .suffix(div().text_color(rgb(t.muted)).child(unit.clone()));
                }
                div()
                    .flex()
                    .w_full()
                    .items_center()
                    .child(div().flex_1().min_w_0().child(number))
                    .when_some(
                        if let Editor::Duration { unit, .. } = &self.editor {
                            Some(unit)
                        } else {
                            None
                        },
                        |row, unit| {
                            let options = UNITS.map(|(_, symbol, en, vi)| Item {
                                key: symbol.into(),
                                label: self.words(en, vi).into(),
                                symbol: Some(symbol),
                            });
                            let active = UNITS.iter().find(|u| u.0 == *unit).map(|u| u.1);
                            row.child(
                                div()
                                    .w(px(144.))
                                    .child(self.segments(&options, active, t, cx)),
                            )
                        },
                    )
                    .into_any_element()
            }
            Editor::Switch(on) => {
                let label = match on {
                    Some(true) => self.words("Yes", "Có"),
                    Some(false) => self.words("No", "Không"),
                    None => self.words("Not set", "Chưa chọn"),
                };
                div()
                    .pl_2()
                    .child(
                        Switch::new(id.clone())
                            .checked(on.unwrap_or(false))
                            .disabled(f.disabled)
                            .color(rgb(t.run))
                            .label(label)
                            .accessibility_label(format!("{} · {label}", f.label))
                            .accessibility_id(id)
                            .on_change(cx.listener(|this, value: &bool, _, cx| {
                                this.editor = Editor::Switch(Some(*value));
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            }
            Editor::Segments(items, current) => div()
                .flex()
                .w_full()
                .justify_center()
                .child(self.segments(items, current.as_deref(), t, cx))
                .into_any_element(),
            Editor::Search(state) => self.select(state, false).into_any_element(),
        }
    }
}

const UNITS: [(Unit, &str, &str, &str); 4] = [
    (Unit::Milliseconds, "ms", "Milliseconds", "Mili giây"),
    (Unit::Seconds, "s", "Seconds", "Giây"),
    (Unit::Minutes, "min", "Minutes", "Phút"),
    (Unit::Hours, "h", "Hours", "Giờ"),
];

impl Render for FieldEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = shown_theme(cx).unwrap_or(Theme::LIGHT);
        let f = &self.field;
        let root = div()
            .id(f.id.clone())
            .key_context(KIT_SURFACE)
            .role(Role::Group)
            .aria_label(f.label.clone())
            .accessibility_id(f.id.clone())
            .when_some(f.error.clone(), |this, error| this.aria_description(error))
            .flex()
            .items_center()
            .w_full()
            .min_w_0()
            .h(px(metrics::FIELD))
            .gap_1()
            .text_color(rgb(t.ink));
        if let Some(key) = self.earlier(cx) {
            let name = f
                .earlier
                .iter()
                .find(|item| &item.key == key)
                .map_or(key, |i| &i.label)
                .clone();
            let remove = self.id("remove");
            return root.child(
                result_tag(t, name.clone()).child(
                    Button::new(remove.clone())
                        .ghost()
                        .small()
                        .track_focus(&self.remove)
                        .label("×")
                        .accessibility_label(format!(
                            "{} · {name}",
                            self.words("Remove result", "Gỡ kết quả")
                        ))
                        .accessibility_id(remove)
                        .disabled(f.disabled)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.field.selected = None;
                            this.source.update(cx, |state, cx| {
                                state.set_selected_index(None, window, cx);
                                // The source is absent while the chip is mounted.
                                // Restore focus once it has rejoined the tab order.
                                let focus = state.focus_handle(cx);
                                window.on_next_frame(move |window, cx| {
                                    if focus.is_rendered(window) {
                                        window.focus(&focus, cx);
                                    }
                                });
                            });
                            cx.notify();
                        })),
                ),
            );
        }
        let focused = match &self.editor {
            Editor::Number { input, .. } | Editor::Duration { input, .. } => {
                input.focus_handle(cx).is_focused(window)
            }
            Editor::Search(state) => state.focus_handle(cx).is_focused(window),
            Editor::Date { focus, .. } => focus.is_focused(window),
            _ => false,
        };
        root.child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .items_center()
                .rounded(px(metrics::CONTROL_RADIUS))
                .bg(rgb(t.panel))
                .border_1()
                .border_color(transparent_black())
                .when(focused && window.last_input_was_keyboard(), |this| {
                    this.border_color(rgb(t.focus))
                })
                .when(f.error.is_some(), |this| this.border_color(rgb(t.danger)))
                .child(self.literal(t, cx)),
        )
        .when(!f.earlier.is_empty(), |root| {
            root.child(
                div()
                    .w(px(32.))
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .when(
                        self.source.focus_handle(cx).is_focused(window)
                            && window.last_input_was_keyboard(),
                        |this| this.border_1().border_color(rgb(t.focus)),
                    )
                    .flex_none()
                    .child(self.select(&self.source, true)),
            )
        })
    }
}

#[cfg(test)]
#[path = "gallery.rs"]
pub(crate) mod gallery;
