//! How a table form looks: a heading that stays, the settings that scroll, and
//! the buttons that stay. Every control names itself for a screen reader.
use super::*;
use crate::ui::parts::{Button, Density, Parts, State};
use herogpui_components::{Dropdown, DropdownPlacement, MenuItem};

/// What stands above the first rule in the part that scrolls.
pub(super) const BEFORE_RULES: usize = 2;
const WIDTH: f32 = 468.;
/// The part of a wide window that the sheet takes, with the rows in it.
const SHARE: f32 = 0.66;
const LEAST_ROWS: f32 = 400.;
const REMOVE: f32 = 28.;

/// What one list says, and what a choice in it does.
struct Choices {
    place: Open,
    id: SharedString,
    /// For a screen reader; the field shows only its value.
    label: SharedString,
    words: SharedString,
    chosen: Option<usize>,
    items: Vec<SharedString>,
}

/// What stands around a field that is typed in or takes something that is there.
struct Named {
    place: Open,
    id: SharedString,
    label: SharedString,
    button: &'static str,
    gone: &'static str,
    icon: Icon,
    /// The row of the list that goes back to typing.
    type_again: Option<&'static str>,
    kind: Scalar,
    items: Vec<(Id, String)>,
}

type Pick = Rc<dyn Fn(&mut TableForm, usize, &mut Window, &mut Context<Studio>)>;

impl Studio {
    /// Where the sheet stands: at the right, so that the step stays in view
    /// beside it, or over a small window.
    fn table_form_bounds(window: &Window) -> Bounds<Pixels> {
        let viewport = window.viewport_size();
        let edge = px(metrics::SPACE_8);
        let title = viewport.height - window_frame::dialog_size(window).height;
        let top = title + edge;
        let height = (viewport.height - top - edge).max(px(0.));
        let room = (viewport.width - edge * 2.).max(px(0.));
        let width = if Self::compact(window) {
            room
        } else {
            let share = viewport.width * SHARE;
            room.min(share.max(px(WIDTH + LEAST_ROWS)))
        };
        Bounds::new(
            point(viewport.width - edge - width, top),
            size(width, height),
        )
    }

    pub(in crate::studio) fn table_form_sheet(
        &self,
        picker: &Picker,
        form: &TableForm,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = self.theme();
        let locale = form.offer.locale;
        let parts = Parts::new(theme, Density::Comfortable);
        let bounds = Self::table_form_bounds(window);
        let compact = Self::compact(window);
        let (title, place) = self.table_form_heading(picker, locale);
        let sheet = div()
            .id("table-form")
            .debug_selector(|| "table-form".into())
            .role(Role::Dialog)
            .aria_label(title.clone())
            .aria_description(place.clone())
            .key_context("ActionPicker ActionConfiguration")
            .occlude()
            .absolute()
            .left(bounds.left())
            .top(bounds.top())
            .w(bounds.size.width)
            .h(bounds.size.height)
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(theme.workspace))
            .rounded(px(metrics::DIALOG_RADIUS))
            .shadow(theme.lifted())
            .child(self.table_form_header(title, place, theme, locale, cx))
            .children(compact.then(|| self.form_tabs(form, theme, cx)))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(!compact || !form.shows_rows, |body| {
                        let settings = self.filter_settings(form, parts, cx);
                        body.child(
                            settings.when(!compact, |side| side.flex_none().w(px(WIDTH)).h_full()),
                        )
                    })
                    .when(!compact || form.shows_rows, |body| {
                        body.child(self.rows_side(form, !compact, theme, cx))
                    }),
            )
            .child(self.table_form_footer(picker, form, theme, cx));
        deferred(
            div()
                .absolute()
                .inset_0()
                // The form holds work, so a press beside it does not close it.
                .child(div().id("table-form-back").absolute().inset_0().occlude())
                .child(sheet),
        )
        // The open list is painted after its form, not behind it.
        .with_priority(usize::from(!form.menu_open()))
        .into_any_element()
    }

    fn table_form_header(
        &self,
        title: String,
        place: String,
        theme: Theme,
        locale: Locale,
        cx: &Context<Self>,
    ) -> Div {
        let close = locale.label(Msg::Source("Close without changes", "Đóng, không thay đổi"));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(rgb(theme.border))
            .child(library::step_tile(FILTER, theme))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(metrics::TITLE))
                            .line_height(px(metrics::TITLE_LINE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(place),
                    ),
            )
            .child(
                Parts::new(theme, Density::Compact)
                    .button("table-form-close", Button::Icon, close, Some(Icon::Close))
                    .debug_selector(|| "table-form-close".into())
                    .tab_stop(false)
                    .tooltip(commands::tip(theme, close))
                    .on_click(
                        cx.listener(|studio, _, window, cx| studio.cancel_picker(window, cx)),
                    ),
            )
    }

    fn filter_settings(
        &self,
        form: &TableForm,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = form.offer.locale;
        let theme = parts.theme;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let head = |name: &'static str| {
            div()
                .flex_1()
                .min_w_0()
                .font_weight(FontWeight::SEMIBOLD)
                .child(name)
        };
        let compact = Parts::new(theme, Density::Compact);
        let two = |name: &'static str, first: Stateful<Div>, second: Stateful<Div>| {
            div().flex().items_center().gap_2().child(head(name)).child(
                compact
                    .segments(SharedString::from(name), name)
                    .flex_none()
                    .child(first)
                    .child(second),
            )
        };
        let [all, any, add, keep, remove] = &form.focus;
        let segment = |id: &'static str, name, on, focus: &FocusHandle, set: fn(&mut TableForm)| {
            compact
                .segment(id, name, on)
                .flex_auto()
                .debug_selector(move || id.into())
                .track_focus(focus)
                .on_click(cx.listener(move |studio, _, window, cx| {
                    studio.change_table_form(window, cx, |form, _, _| set(form));
                }))
        };
        let every = form.rule_match == RuleMatch::All;
        let kept = form.rows == MatchingRows::Keep;
        let full = form.rules.len() >= MAX_TYPED_RULES;
        let full_words = say(
            "One step has at most 32 rules.",
            "Một bước có tối đa 32 quy tắc.",
        );
        let add_words = say("Add a rule", "Thêm quy tắc");
        div()
            .id("table-form-settings")
            .debug_selector(|| "table-form-settings".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&form.scroll)
            .flex()
            .flex_col()
            .gap(px(metrics::SPACE_14))
            .px_4()
            .py_4()
            .child(
                parts
                    .field_group(
                        "table-form-source",
                        say("Rows from", "Hàng lấy từ"),
                        div().flex().child(file_form::field_anatomy::held(
                            file_form::field_anatomy::bare(&form.source).to_owned(),
                            Some(Scalar::DataTable),
                            theme,
                        )),
                        None,
                    )
                    .flex_none(),
            )
            .child(
                two(
                    say("Rules", "Quy tắc"),
                    segment("filter-all", say("All", "Tất cả"), every, all, |form| {
                        form.rule_match = RuleMatch::All;
                    }),
                    segment("filter-any", say("Any", "Bất kỳ"), !every, any, |form| {
                        form.rule_match = RuleMatch::Any;
                    }),
                )
                .flex_none(),
            )
            .children(
                form.rules
                    .iter()
                    .enumerate()
                    .map(|(at, rule)| self.rule_card(form, at, rule, parts, cx)),
            )
            .child(
                div().flex().flex_none().child(
                    compact
                        .state(if full {
                            State::Disabled(full_words)
                        } else {
                            State::Rest
                        })
                        .button(
                            "filter-add-rule",
                            Button::Quiet,
                            add_words,
                            Some(Icon::Plus),
                        )
                        .debug_selector(|| "filter-add-rule".into())
                        .track_focus(add)
                        .when(!full, |button| {
                            button.on_click(cx.listener(move |studio, _, window, cx| {
                                studio.change_table_form(window, cx, |form, window, cx| {
                                    let first = form.add_rule(locale, cx);
                                    window.focus(&first, cx);
                                    let last = form.rules.len() - 1;
                                    form.scroll.scroll_to_item(BEFORE_RULES + last);
                                });
                            }))
                        }),
                ),
            )
            .child(
                two(
                    say("Matching rows", "Hàng khớp"),
                    segment("filter-keep", say("Keep", "Giữ"), kept, keep, |form| {
                        form.rows = MatchingRows::Keep;
                    }),
                    segment(
                        "filter-remove",
                        say("Remove", "Bỏ"),
                        !kept,
                        remove,
                        |form| {
                            form.rows = MatchingRows::Remove;
                        },
                    ),
                )
                .flex_none(),
            )
            .child(self.result_field(form, parts, cx).flex_none())
    }

    /// Rules and Rows in place of each other, where both have no room.
    fn form_tabs(&self, form: &TableForm, theme: Theme, cx: &Context<Self>) -> Div {
        let locale = form.offer.locale;
        let compact = Parts::new(theme, Density::Compact);
        let tab = |id: &'static str, words: Msg, rows: bool, focus: &FocusHandle| {
            let on = form.shows_rows == rows;
            compact
                .segment(id, locale.label(words), on)
                .flex_auto()
                .debug_selector(move || id.into())
                .track_focus(focus)
                .on_click(cx.listener(move |studio, _, _, cx| {
                    let form = studio.picker.as_mut().and_then(|p| p.table_form.as_mut());
                    if let Some(form) = form {
                        form.shows_rows = rows;
                        cx.notify();
                    }
                }))
        };
        let [rules, rows] = &form.tabs;
        let name = locale.label(Msg::Source("What to show", "Phần hiển thị"));
        div().flex().flex_none().px_4().pt_3().child(
            compact
                .segments("table-form-tabs", name)
                .child(tab(
                    "table-form-rules",
                    Msg::Source("Rules", "Quy tắc"),
                    false,
                    rules,
                ))
                .child(tab(
                    "table-form-rows",
                    Msg::Source("Rows", "Hàng"),
                    true,
                    rows,
                )),
        )
    }

    /// What the step gives with these settings, beside them.
    fn rows_side(
        &self,
        form: &TableForm,
        beside: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = form.offer.locale;
        let preview = &form.preview;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let note = |words: SharedString| {
            div()
                .id("table-form-rows-note")
                .debug_selector(|| "table-form-rows-note".into())
                .role(Role::Status)
                .aria_label(words.clone())
                .whitespace_normal()
                .text_color(rgb(theme.muted))
                .child(words)
        };
        let waits = matches!(preview.state, preview::State::Working);
        let body = match (&preview.state, &preview.shown) {
            (preview::State::None(words), _) => note(words.clone()).into_any_element(),
            (preview::State::Files, _) => {
                let files = preview.files.as_ref();
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(note(locale.label(preview::CHOOSE_FILE).into()))
                    .children(
                        files
                            .map(|files| self.run_file_rows(files, theme, cx))
                            .into_iter()
                            .flatten(),
                    )
                    .into_any_element()
            }
            (_, Some(shown)) => self
                .shown_rows(form, shown, waits, theme, cx)
                .into_any_element(),
            (_, None) => {
                note(say("Reading the rows…", "Đang đọc các hàng…").into()).into_any_element()
            }
        };
        div()
            .id("table-form-side")
            .debug_selector(|| "table-form-side".into())
            .role(Role::Group)
            .aria_label(say("Rows with these settings", "Các hàng với cài đặt này"))
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .flex()
            .flex_col()
            .px_4()
            .py_4()
            .when(beside, |side| {
                side.border_l_1()
                    .border_color(rgb(theme.border))
                    .bg(rgb(theme.canvas))
            })
            .child(body)
    }

    fn shown_rows(
        &self,
        form: &TableForm,
        shown: &preview::Shown,
        waits: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        use preview::Pile;

        let locale = form.offer.locale;
        let preview = &form.preview;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let compact = Parts::new(theme, Density::Compact);
        let total = locale.quantity(shown.source);
        let piles = [
            (
                Pile::Stay,
                "table-form-stay",
                say("Stay", "Giữ"),
                &shown.stay,
            ),
            (Pile::Go, "table-form-go", say("Go", "Bỏ"), &shown.go),
            (
                Pile::Unread,
                "table-form-unread",
                say("Could not read", "Không đọc được"),
                &shown.unread,
            ),
        ];
        let sorted = shown.stay.is_some();
        let segments =
            piles
                .into_iter()
                .zip(&preview.piles)
                .filter_map(|((pile, id, name, rows), focus)| {
                    let (count, _) = rows.as_ref()?;
                    let words = format!("{name} {}", locale.quantity(*count));
                    let on = preview.pile == pile;
                    Some(
                        compact
                            .segment(id, words, on)
                            .flex_auto()
                            .debug_selector(move || id.into())
                            .track_focus(focus)
                            .on_click(cx.listener(move |studio, _, _, cx| {
                                let form =
                                    studio.picker.as_mut().and_then(|p| p.table_form.as_mut());
                                if let Some(form) = form {
                                    form.preview.pile = pile;
                                    cx.notify();
                                }
                            })),
                    )
                });
        let name = say("Rows to show", "Các hàng cần xem");
        let words = match (sorted, locale) {
            (true, Locale::En) => format!("of {total} rows"),
            (true, Locale::Vi) => format!("trong {total} hàng"),
            (false, Locale::En) => format!("{total} rows come in"),
            (false, Locale::Vi) => format!("{total} hàng đi vào"),
        };
        let unread = sorted && preview.pile == Pile::Unread && shown.unread.is_some();
        let rows = preview.rows().filter(|_| sorted).unwrap_or(&shown.every);
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .when(sorted, |line| {
                        line.child(
                            compact
                                .segments("table-form-piles", name)
                                .flex_none()
                                .children(segments),
                        )
                    })
                    .child(
                        div()
                            .id("table-form-total")
                            .debug_selector(|| "table-form-total".into())
                            .role(Role::Status)
                            .aria_label(words.clone())
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(words),
                    )
                    .when(waits, |line| {
                        line.child(
                            div()
                                .text_size(px(metrics::CAPTION))
                                .text_color(rgb(theme.muted))
                                .child(say("Working…", "Đang tính…")),
                        )
                    }),
            )
            .when(unread, |side| {
                side.child(
                    div()
                        .flex_none()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(say(
                            "A rule is not true for a cell that it cannot read. These are the first rows with one.",
                            "Quy tắc không đúng với ô mà nó không đọc được. Đây là những hàng đầu tiên có ô như vậy.",
                        )),
                )
            })
            .child(
                div()
                    .debug_selector(|| "table-form-table".into())
                    .flex_1()
                    .min_h(px(0.))
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .border_1()
                    .border_color(rgb(theme.border))
                    .overflow_hidden()
                    .child(rows.view(name)),
            )
    }

    fn result_field(
        &self,
        form: &TableForm,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let say = |en, vi| form.offer.locale.label(Msg::Source(en, vi));
        let label = say("Name for the result", "Tên của kết quả");
        let saved = self
            .picker
            .as_ref()
            .is_some_and(|p| p.saved_table.is_some());
        let field = self.typed_or_chosen(
            form,
            &form.result,
            Named {
                place: Open::Result,
                id: "table-form-result".into(),
                label: label.into(),
                button: say("Use a table that is there", "Dùng bảng đã có"),
                gone: say("Table not found", "Không tìm thấy bảng"),
                icon: Icon::Table,
                // The table of a saved step has its name in Data.
                type_again: (!saved).then(|| say("Make a new table", "Tạo bảng mới")),
                kind: Scalar::DataTable,
                items: form.results.clone(),
            },
            |form| Some(&mut form.result),
            parts,
            cx,
        );
        let problem = form.problem.as_ref().filter(|problem| problem.result);
        parts.field_group(
            "table-form-result-group",
            label,
            div().flex().flex_col().gap_1().child(field).children(
                problem
                    .map(|problem| problem_line("table-form-problem", problem.words, parts.theme)),
            ),
            None,
        )
    }

    fn rule_card(
        &self,
        form: &TableForm,
        at: usize,
        rule: &RuleRow,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = form.offer.locale;
        let theme = parts.theme;
        let key = rule.key;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let name = format!("{} {}", say("Rule", "Quy tắc"), at + 1);
        let problem = form.problem.as_ref().filter(|p| p.rule == Some(at));
        let named = |part: &str| SharedString::from(format!("{name}, {part}"));
        let id = |part: &str| SharedString::from(format!("rule-{key}-{part}"));

        let column = form.columns.iter().position(|offered| {
            let mut chosen = rule.column.iter();
            chosen.any(|chosen| offered.reference.same_column(chosen))
        });
        let column_words = match (column, &rule.missing) {
            (Some(at), _) => form.columns[at].caption.clone().into(),
            (None, Some(missing)) => missing.clone().into(),
            (None, None) => SharedString::from(locale.label(CHOOSE_COLUMN)),
        };
        let columns = Choices {
            place: Open::Rule(key, Part::Column),
            id: id("column"),
            label: named(say("column", "cột")),
            words: column_words,
            chosen: column,
            items: form
                .columns
                .iter()
                .map(|c| c.caption.clone().into())
                .collect(),
        };
        let choose_column: Pick = Rc::new(move |form, at, _, cx| {
            let locale = form.offer.locale;
            let TableForm { columns, rules, .. } = form;
            let rule = rules.iter_mut().find(|rule| rule.key == key);
            if let Some((rule, column)) = rule.zip(columns.get(at)) {
                rule.choose_column(column, locale, cx);
            }
        });

        let kind = column.map_or(Scalar::Text, |at| form.columns[at].kind);
        let ways = readings(kind);
        let reading = Choices {
            place: Open::Rule(key, Part::Reading),
            id: id("reading"),
            label: named(say("how to read the cells", "cách đọc ô")),
            words: rules::reading_words(rule.compare, locale).into(),
            chosen: ways.iter().position(|way| *way == rule.compare),
            items: ways
                .iter()
                .map(|way| rules::reading_words(*way, locale).into())
                .collect(),
        };
        let choose_reading: Pick = Rc::new(move |form, at, _, cx| {
            let locale = form.offer.locale;
            if let Some((rule, way)) = form.rule_mut(key).zip(ways.get(at)) {
                rule.read(*way, locale, cx);
            }
        });

        let questions = rules::operators(rule.compare, rule.operator);
        let compare = rule.compare;
        let words = |operator| SharedString::from(operator_words(operator, compare, locale));
        let operator = Choices {
            place: Open::Rule(key, Part::Operator),
            id: id("operator"),
            label: named(say("comparison", "phép so sánh")),
            words: words(rule.operator),
            chosen: questions.iter().position(|one| *one == rule.operator),
            items: questions.iter().map(|one| words(*one)).collect(),
        };
        let choose_operator: Pick = Rc::new(move |form, at, _, cx| {
            let locale = form.offer.locale;
            if let Some((rule, operator)) = form.rule_mut(key).zip(questions.get(at)) {
                rule.ask(*operator, locale, cx);
            }
        });

        let [column_focus, reading_focus, operator_focus, remove_focus] = &rule.focus;
        let list = |choices, focus, pick| self.choice(form, choices, focus, parts, pick, cx);
        let remove = format!("{} {name}", say("Remove", "Bỏ"));
        let mut values = rule
            .values
            .iter()
            .enumerate()
            .map(|(value, _)| self.value_field(form, at, rule, value, parts, cx));
        let several = rule.values.len() > 1;
        let beside = (!several).then(|| values.next()).flatten();
        let below: Vec<_> = values.collect();
        div()
            .id(id("card"))
            .debug_selector(move || format!("rule-{key}"))
            .role(Role::Group)
            .aria_label(name.clone())
            .flex()
            .flex_none()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(px(metrics::CARD_RADIUS))
            .border_1()
            .border_color(rgb(if problem.is_some() {
                theme.danger
            } else {
                theme.border
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(list(
                        columns,
                        column_focus,
                        choose_column,
                    )))
                    .child(div().w(px(164.)).flex_none().child(list(
                        reading,
                        reading_focus,
                        choose_reading,
                    )))
                    .child(
                        Parts::new(theme, Density::Compact)
                            .button(
                                id("remove"),
                                Button::Icon,
                                remove.clone(),
                                Some(Icon::Close),
                            )
                            .debug_selector(move || format!("rule-{key}-remove"))
                            .track_focus(remove_focus)
                            .size(px(REMOVE))
                            .p_0()
                            .tooltip(commands::tip(theme, &remove))
                            .on_click(cx.listener(move |studio, _, window, cx| {
                                studio.change_table_form(window, cx, |form, window, cx| {
                                    let at = form.rules.iter().position(|rule| rule.key == key);
                                    let Some(at) = at else { return };
                                    form.rules.remove(at);
                                    // To the rule that took its place, or the one before.
                                    let next = form.rules.get(at).or(form.rules.last());
                                    let next = next.map_or(&form.focus[2], |rule| &rule.focus[3]);
                                    window.focus(next, cx);
                                });
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .map(|field| match beside {
                                Some(_) => field.w(px(150.)).flex_none(),
                                None => field.flex_1().min_w_0(),
                            })
                            .child(list(operator, operator_focus, choose_operator)),
                    )
                    .children(beside.map(|value| div().flex_1().min_w_0().child(value))),
            )
            .children(below)
            .when(rule.takes_more_values(), |card| {
                let words = say("Add a value", "Thêm giá trị");
                card.child(
                    div().flex().child(
                        Parts::new(theme, Density::Compact)
                            .button(id("add-value"), Button::Quiet, words, Some(Icon::Plus))
                            .debug_selector(move || format!("rule-{key}-add-value"))
                            .on_click(cx.listener(move |studio, _, window, cx| {
                                studio.change_table_form(window, cx, |form, window, cx| {
                                    let locale = form.offer.locale;
                                    let Some(rule) = form.rule_mut(key) else {
                                        return;
                                    };
                                    if rule.add_value(locale, cx)
                                        && let Some(value) = rule.values.last()
                                    {
                                        let focus = value.input.focus_handle(cx);
                                        window.focus(&focus, cx);
                                    }
                                });
                            })),
                    ),
                )
            })
            .children(problem.map(|problem| problem_line("rule-problem", problem.words, theme)))
    }

    /// A text field with a small button that puts a variable in its place.
    fn value_field(
        &self,
        form: &TableForm,
        at: usize,
        rule: &RuleRow,
        value: usize,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let locale = form.offer.locale;
        let key = rule.key;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let field = &rule.values[value];
        let name = match rule.operator {
            RuleOperator::Between if value == 0 => say("first value", "giá trị đầu"),
            RuleOperator::Between => say("last value", "giá trị cuối"),
            _ => say("value", "giá trị"),
        };
        let mut label = format!("{} {}, {name}", say("Rule", "Quy tắc"), at + 1);
        if rule.operator == RuleOperator::OneOf {
            label += &format!(" {}", value + 1);
        }
        self.typed_or_chosen(
            form,
            field,
            Named {
                place: Open::Rule(key, Part::Value(value)),
                id: format!("rule-{key}-value-{value}").into(),
                label: label.into(),
                button: say("Use a variable", "Dùng biến"),
                gone: say("Variable not found", "Không tìm thấy biến"),
                icon: Icon::Variable,
                type_again: Some(say("Type a value", "Nhập giá trị")),
                kind: rule.compare.variable_type(),
                items: self.variables_for(rule.compare),
            },
            move |form| form.rule_mut(key)?.values.get_mut(value),
            parts,
            cx,
        )
    }

    /// A text field, and a small button that puts something the workflow has in
    /// its place.
    fn typed_or_chosen(
        &self,
        form: &TableForm,
        field: &ValueField,
        named: Named,
        find: impl Fn(&mut TableForm) -> Option<&mut ValueField> + 'static,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = parts.theme;
        let Named {
            place, id, label, ..
        } = named;
        let chosen = field
            .variable
            .as_ref()
            .map(|id| named.items.iter().position(|(known, _)| known == id));
        let shown = |name: &str| file_form::field_anatomy::bare(name).to_owned();
        let mut items: Vec<SharedString> = named
            .items
            .iter()
            .map(|(_, name)| shown(name).into())
            .collect();
        if chosen.is_some() {
            items.extend(named.type_again.map(SharedString::from));
        }
        let choices = Choices {
            place,
            id: format!("{id}-variable").into(),
            label: format!("{label}, {}", named.button.to_lowercase()).into(),
            words: "".into(),
            chosen: chosen.flatten(),
            items,
        };
        let held = chosen
            .map(|at| at.map_or_else(|| named.gone.to_owned(), |at| shown(&named.items[at].1)));
        let known = named.items;
        let pick: Pick = Rc::new(move |form, at, window, cx| {
            let Some(field) = find(form) else { return };
            field.variable = known.get(at).map(|(id, _)| id.clone());
            let next = match field.variable {
                Some(_) => field.focus.clone(),
                None => field.input.focus_handle(cx),
            };
            window.focus(&next, cx);
        });
        let has_choices = !choices.items.is_empty();
        let button = has_choices.then(|| {
            let selector = choices.id.to_string();
            let icon = Parts::new(theme, Density::Compact)
                .button(
                    choices.id.clone(),
                    Button::Icon,
                    choices.label.clone(),
                    Some(named.icon),
                )
                .debug_selector(move || selector)
                .track_focus(&field.focus)
                .aria_expanded(form.open == Some(place))
                .size(px(26.))
                .min_h(px(26.))
                .p_0()
                .flex_none()
                .tooltip(commands::tip(theme, named.button))
                .on_click(|_, _, _| {});
            self.menu(form, choices, icon, DropdownPlacement::BottomEnd, pick, cx)
        });
        let selector = id.to_string();
        let Some(words) = held else {
            // The input is the field, so that it alone shows the keyboard.
            return div()
                .id(id)
                .role(Role::Group)
                .aria_label(label)
                .debug_selector(move || selector)
                .relative()
                .child(field.input.clone())
                .children(
                    button.map(|button| div().absolute().right(px(5.)).top(px(5.)).child(button)),
                )
                .into_any_element();
        };
        let held = file_form::field_anatomy::held(words, Some(named.kind), theme);
        parts
            .text_field(id, label, held)
            .debug_selector(move || selector)
            .pr(px(4.))
            .children(button)
            .into_any_element()
    }

    /// A field that shows its value and opens a list of others.
    fn choice(
        &self,
        form: &TableForm,
        choices: Choices,
        focus: &FocusHandle,
        parts: Parts<'static>,
        pick: Pick,
        cx: &Context<Self>,
    ) -> Dropdown {
        let open = form.open == Some(choices.place);
        let selector = choices.id.to_string();
        let trigger = parts
            .choice_field(
                choices.id.clone(),
                choices.label.clone(),
                choices.words.clone(),
                open,
            )
            .debug_selector(move || selector)
            .track_focus(focus)
            // The stock wrapper opens the list; this makes it a press for a
            // screen reader as well.
            .on_click(|_, _, _| {});
        self.menu(
            form,
            choices,
            trigger,
            DropdownPlacement::BottomStart,
            pick,
            cx,
        )
        .sx(|shell| shell.w_full().items_stretch())
    }

    fn menu(
        &self,
        form: &TableForm,
        choices: Choices,
        trigger: Stateful<Div>,
        placement: DropdownPlacement,
        pick: Pick,
        cx: &Context<Self>,
    ) -> Dropdown {
        let theme = self.theme();
        let place = choices.place;
        let items = choices
            .items
            .iter()
            .enumerate()
            .map(|(at, words)| MenuItem::new(at.to_string(), words.clone()))
            .collect();
        let studio = cx.entity().downgrade();
        let toggled = studio.clone();
        Dropdown::new(
            SharedString::from(format!("{}-list", choices.id)),
            trigger,
            items,
            form.open == Some(place),
        )
        .placement(placement)
        .selection_mode(herogpui_components::SelectionMode::Single)
        .indicator_content(move |_, on, _| library::check(theme, on))
        .selected_keys(choices.chosen.map(|at| at.to_string()))
        .on_open_change(move |open, window, cx| {
            let open = open.then_some(place);
            let _ = toggled.update(cx, |studio, cx| {
                studio.change_table_form(window, cx, |form, _, _| {
                    if open.is_some() || form.open == Some(place) {
                        form.open = open;
                    }
                });
            });
        })
        .on_action(move |key, window, cx| {
            let Ok(at) = key.parse::<usize>() else { return };
            let (studio, pick) = (studio.clone(), pick.clone());
            // The stock menu moves the keyboard while it closes. It goes back
            // to the field afterwards.
            window.defer(cx, move |window, cx| {
                let _ = studio.update(cx, |studio, cx| {
                    studio.change_table_form(window, cx, |form, window, cx| {
                        form.open = None;
                        if let Some(field) = form.field_focus(place) {
                            window.focus(&field, cx);
                        }
                        pick(form, at, window, cx);
                    });
                });
            });
        })
    }

    fn table_form_footer(
        &self,
        picker: &Picker,
        form: &TableForm,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = form.offer.locale;
        let (cancel, apply) = (locale.label(Msg::Cancel), locale.label(Msg::Apply));
        let problem = form
            .problem
            .as_ref()
            .filter(|p| p.rule.is_none() && !p.result);
        let note = locale.label(Msg::Source(
            "The workflow changes when you press Apply",
            "Quy trình chỉ đổi khi bạn nhấn Áp dụng",
        ));
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(rgb(theme.border))
            .child(div().flex_1().min_w_0().map(|side| {
                match problem {
                    Some(problem) => {
                        side.child(problem_line("table-form-problem", problem.words, theme))
                    }
                    None => side
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(note),
                }
            }))
            .child(
                ui::dialog::secondary(theme, button(theme, "cancel-insert"))
                    .debug_selector(|| "cancel-insert".into())
                    .key_context("PickerCancel")
                    .track_focus(&picker.cancel)
                    .aria_label(cancel)
                    .child(cancel)
                    .on_click(
                        cx.listener(|studio, _, window, cx| studio.cancel_picker(window, cx)),
                    ),
            )
            .child(
                ui::dialog::primary(theme, button_base(theme, "table-form-apply"))
                    .debug_selector(|| "table-form-apply".into())
                    .key_context("ActivateChoice")
                    .track_focus(&picker.submit)
                    .aria_label(apply)
                    .aria_description(note)
                    .child(apply)
                    .on_action(cx.listener(|studio, _: &ActivateChoice, window, cx| {
                        studio.apply_table_form(window, cx);
                    }))
                    .on_click(cx.listener(|studio, _, window, cx| {
                        studio.apply_table_form(window, cx);
                    })),
            )
    }
}

impl TableForm {
    /// The field that a list belongs to.
    pub(super) fn field_focus(&self, place: Open) -> Option<FocusHandle> {
        let Open::Rule(key, part) = place else {
            return Some(self.result.focus.clone());
        };
        let rule = self.rules.iter().find(|rule| rule.key == key)?;
        Some(match part {
            Part::Column => rule.focus[0].clone(),
            Part::Reading => rule.focus[1].clone(),
            Part::Operator => rule.focus[2].clone(),
            Part::Value(at) => rule.values.get(at)?.focus.clone(),
        })
    }

    /// Bring the part with the keyboard into view.
    pub(in crate::studio) fn reveal_focus(&self, window: &Window, cx: &App) {
        let has = |stops: Vec<FocusHandle>| stops.iter().any(|stop| stop.is_focused(window));
        let end = BEFORE_RULES + self.rules.len();
        let at = if has(self.focus[..2].to_vec()) {
            0
        } else if let Some(at) = self.rules.iter().position(|rule| has(rule.stops(cx))) {
            BEFORE_RULES + at
        } else if self.focus[2].is_focused(window) {
            end
        } else if has(self.focus[3..5].to_vec()) {
            end + 1
        } else if has(self.result.stops(cx).collect()) {
            end + 2
        } else {
            return;
        };
        self.scroll.scroll_to_item(at);
    }
}

fn problem_line(id: &'static str, words: &'static str, theme: Theme) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Alert)
        .aria_label(words)
        .flex()
        .gap_1()
        .text_size(px(metrics::CAPTION))
        .line_height(px(metrics::CAPTION_LINE))
        .text_color(rgb(theme.danger))
        .child(Icon::Warning.glyph(theme.danger).size(px(14.)).flex_none())
        .child(div().min_w_0().child(words))
}
