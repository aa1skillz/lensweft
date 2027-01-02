//! How a table form looks: a heading that stays, the settings that scroll, and
//! the buttons that stay. Every control names itself for a screen reader.
use super::*;
use crate::ui::menu::{self, Choice};
use crate::ui::parts::{Button, Density, Parts, State};

pub(super) const REMOVE: f32 = 28.;

/// What one list says, and what a choice in it does.
pub(super) struct Choices {
    pub(super) place: Open,
    pub(super) id: SharedString,
    /// For a screen reader; the field shows only its value.
    pub(super) label: SharedString,
    pub(super) words: SharedString,
    pub(super) chosen: Option<usize>,
    pub(super) items: Vec<SharedString>,
}

/// What stands around a field that is typed in or takes something that is there.
pub(super) struct Named {
    pub(super) place: Open,
    pub(super) id: SharedString,
    pub(super) label: SharedString,
    pub(super) button: &'static str,
    pub(super) gone: &'static str,
    pub(super) icon: Icon,
    /// The row of the list that goes back to typing.
    pub(super) type_again: Option<&'static str>,
    pub(super) kind: Scalar,
    pub(super) items: Vec<(Id, String)>,
}

pub(super) type Pick = Rc<dyn Fn(&mut TableForm, usize, &mut Window, &mut Context<Studio>)>;

impl Studio {
    pub(in crate::studio) fn table_form_sheet(
        &self,
        picker: &Picker,
        form: &TableForm,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = self.theme();
        let parts = Parts::new(theme, Density::Comfortable);
        let bounds = self.form_bounds(window);
        let more = self.form_shows_more();
        let compact = Self::compact(window);
        let settings_width = self.fields_width(window);
        let (title, place) = self.table_form_heading(picker, form);
        let side_head = !compact && more && form.kind.file_table_stage();
        let mut head = Some(self.head_of_form(
            self.table_form_icon(form, theme),
            (title.clone(), place.clone()),
            None,
            theme,
            cx,
        ));
        let sheet = div()
            .id("table-form")
            .debug_selector(|| "table-form".into())
            .role(Role::Dialog)
            .aria_label(title.clone())
            .aria_description(place.clone())
            .key_context("ActionPicker ActionConfiguration")
            .on_action(cx.listener(Self::escape_question))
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
            .children((!side_head).then(|| head.take()).flatten())
            .children((compact && more).then(|| self.form_tabs(form, theme, cx)))
            .child(
                div()
                    .flex()
                    // The fields come first for the keyboard, and stay at the
                    // right when the rows find room at their left.
                    .when(!compact, |body| body.flex_row_reverse())
                    // Rows and code have all the height, and fields alone have
                    // what they need, so the buttons follow the last one.
                    .map(|body| match more {
                        true => body.flex_1(),
                        false => body.flex_initial(),
                    })
                    .min_h_0()
                    .when(!compact || !form.shows_rows || !more, |body| {
                        let settings = self.table_form_settings(form, parts, window, cx);
                        body.child(
                            div()
                                .debug_selector(|| "table-form-fields".into())
                                .flex()
                                .flex_col()
                                .min_h_0()
                                .map(|side| match compact {
                                    true => side.flex_1().min_w_0(),
                                    false => side.flex_none().w(px(settings_width)),
                                })
                                .children(head.take())
                                .child(settings)
                                .children(
                                    (!compact)
                                        .then(|| self.table_form_footer(picker, form, theme, cx))
                                        .flatten(),
                                ),
                        )
                    })
                    .when(more && (!compact || form.shows_rows), |body| {
                        let width = if compact {
                            bounds.size.width
                        } else {
                            bounds.size.width - px(settings_width + 1.)
                        };
                        body.child(self.rows_side(form, !compact, width, theme, cx))
                    }),
            )
            .children(
                compact
                    .then(|| self.table_form_footer(picker, form, theme, cx))
                    .flatten(),
            );
        let sheet = div()
            .absolute()
            .inset_0()
            .children(self.beside_layer(picker, window, cx))
            .child(self.step_form_scope(sheet));
        if self.shows_step_form() {
            return sheet.into_any_element();
        }
        // The open list is painted after its form, not behind it.
        deferred(sheet)
            .with_priority(usize::from(!form.menu_open()))
            .into_any_element()
    }

    pub(in crate::studio) fn table_form_icon(&self, form: &TableForm, theme: Theme) -> Div {
        let entry = match &form.kind {
            Kind::Join(join) if join.comparison.is_some() => {
                crate::catalog::registered_entry("data.join", lensweft_catalog::COMPARE_VERSION)
            }
            Kind::Read(_) => crate::catalog::registered_entry(read::ID, 1),
            _ => None,
        };
        entry.map_or_else(
            || library::step_tile(form.kind.action(), theme),
            |entry| library::entry_tile(entry, theme),
        )
    }

    /// Rules and Rows in place of each other, where both have no room.
    fn form_tabs(&self, form: &TableForm, theme: Theme, cx: &Context<Self>) -> Div {
        let locale = form.place.locale;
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
                    match form.kind {
                        Kind::Filter(_) => Msg::Source("Rules", "Quy tắc"),
                        Kind::Sort(_)
                        | Kind::Group(_)
                        | Kind::Shape(_)
                        | Kind::Join(_)
                        | Kind::Read(_)
                        | Kind::Compose(_)
                        | Kind::Formula(_)
                        | Kind::Script(_)
                        | Kind::Rows(_) => Msg::Source("Settings", "Cài đặt"),
                        Kind::If(_) => Msg::Source("Rules", "Quy tắc"),
                    },
                    false,
                    rules,
                ))
                .child(tab(
                    "table-form-rows",
                    match form.kind {
                        Kind::Compose(_) => Msg::Source("Text", "Văn bản"),
                        Kind::Formula(_) => Msg::Source("Try it", "Thử"),
                        Kind::Script(_) => Msg::Source("Code", "Code"),
                        Kind::If(_) => Msg::Source("In words", "Bằng lời"),
                        _ => Msg::Source("Rows", "Hàng"),
                    },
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
        width: Pixels,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = form.place.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let text = match &form.kind {
            Kind::Compose(compose) => Some(self.composed_side(form, compose, theme, cx)),
            Kind::Formula(formula) => Some(self.formula_side(form, formula, theme, cx)),
            Kind::Script(script) => Some(self.script_side(form, script, theme, cx)),
            Kind::If(condition) => Some(self.condition_side(form, condition, theme, cx)),
            _ => None,
        };
        let body = match text {
            Some(text) => div().flex().flex_1().min_h_0().child(text),
            None => self.rows_body(form, width, theme, cx),
        };
        div()
            .id("table-form-side")
            .debug_selector(|| "table-form-side".into())
            .role(Role::Group)
            .aria_label(match form.kind {
                Kind::Compose(_) => say("The text so far", "Văn bản hiện tại"),
                Kind::Formula(_) => say("Try the formula", "Thử công thức"),
                Kind::Script(_) => say("The code and what it gives", "Code và kết quả"),
                Kind::If(_) => say("The condition in words", "Điều kiện bằng lời"),
                _ => say("Rows with these settings", "Các hàng với cài đặt này"),
            })
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .flex()
            .flex_col()
            .px_4()
            .py_4()
            .when(beside, |side| {
                side.border_r_1()
                    .border_color(rgb(theme.border))
                    .bg(rgb(theme.canvas))
            })
            .relative()
            .children(self.waiting_line(form, theme, cx))
            .child(body)
    }

    /// The rows, or what they wait for.
    pub(super) fn rows_body(
        &self,
        form: &TableForm,
        width: Pixels,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = form.place.locale;
        let preview = &form.preview;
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
        let compares = form.join().is_some_and(|join| join.comparison.is_some());
        let shown = preview.shown.as_ref().filter(|_| {
            !compares
                || preview
                    .files
                    .as_ref()
                    .is_some_and(|files| files.all_chosen())
        });
        let body = match (&preview.state, shown) {
            (preview::State::None(words), _) => {
                let no_data = words.as_ref() == locale.label(preview::NO_ROWS);
                let words = if no_data && effect::preview_kind(&form.kind) {
                    locale.label(effect::NEED_ROWS).into()
                } else {
                    words.clone()
                };
                note(words).into_any_element()
            }
            (preview::State::Files, _) => {
                let files = preview.files.as_ref();
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(note(
                        locale
                            .label(match form.kind {
                                Kind::Read(_) => preview::ALLOW_FILE,
                                _ => preview::CHOOSE_FILE,
                            })
                            .into(),
                    ))
                    .children(
                        files
                            .map(|files| self.run_file_rows(files, theme, cx))
                            .into_iter()
                            .flatten(),
                    )
                    .into_any_element()
            }
            (preview::State::Stopped(words), _) => self
                .stopped_view(
                    form,
                    if form.join().is_some_and(Join::awaiting_column_omissions) {
                        preview::RESUME_FOR_OMISSIONS
                    } else {
                        *words
                    },
                    theme,
                    cx,
                )
                .into_any_element(),
            (_, Some(shown)) => self
                .shown_rows(form, shown, width, theme, cx)
                .into_any_element(),
            // Nothing yet, until it takes a moment.
            (_, None) => div()
                .flex()
                .children(self.waiting_words(form, theme, cx))
                .into_any_element(),
        };
        // A wrong file can be changed as long as the form is open.
        let files = preview.files.as_ref();
        let files = files.filter(|_| !matches!(preview.state, preview::State::Files));
        let files = files.map(|files| self.other_file_rows(files, theme, cx));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(body)
            .children(files.into_iter().flatten())
    }

    fn shown_rows(
        &self,
        form: &TableForm,
        shown: &preview::Shown,
        width: Pixels,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = form.place.locale;
        let preview = &form.preview;
        let inner_width = (width - px(metrics::SPACE_16 * 2. + 2.)).max(px(0.));
        let compact_table = effect::preview_kind(&form.kind)
            || matches!(form.kind, Kind::Read(_) | Kind::Filter(_));
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let compact = Parts::new(theme, Density::Compact);
        let open = preview.open_pile();
        let piles = shown.piles.iter().zip(&preview.piles);
        let segments = piles.map(|(pile, focus)| {
            let id = pile.id;
            let words = pile.words(locale);
            compact
                .segment(id, words, open.is_some_and(|open| open.id == id))
                .flex_auto()
                .debug_selector(move || id.into())
                .track_focus(focus)
                .on_click(cx.listener(move |studio, _, _, cx| {
                    let form = studio.picker.as_mut().and_then(|p| p.table_form.as_mut());
                    if let Some(form) = form {
                        form.preview.pile = id;
                        cx.notify();
                    }
                }))
        });
        let name = say("Rows to show", "Các hàng cần xem");
        let caption = |words: SharedString| {
            div()
                .flex_none()
                .text_size(px(metrics::CAPTION))
                .text_color(rgb(theme.muted))
                .child(words)
        };
        let total = shown.total.clone();
        let counts = match &shown.compare {
            Some(rows) => div()
                .flex()
                .flex_wrap()
                .min_w_0()
                .gap_x_1()
                .text_size(px(metrics::BODY))
                .text_color(rgb(theme.muted))
                .children(rows.counts.iter().enumerate().map(|(at, count)| {
                    div()
                        .max_w_full()
                        .whitespace_normal()
                        .when(at == 1, |words| {
                            words
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme.ink))
                        })
                        .child(if at == 0 {
                            count.clone()
                        } else {
                            format!("· {count}")
                        })
                })),
            None => caption(total.clone().into()),
        };
        let notes = shown.notes.iter().cloned();
        let notes = notes.chain(open.and_then(|open| open.note).map(SharedString::from));
        div()
            .when(shown.compare.is_none(), |body| body.flex_1())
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
                    .when(!shown.piles.is_empty(), |line| {
                        line.child(
                            compact
                                .segments("table-form-piles", name)
                                .flex_none()
                                .children(segments),
                        )
                    })
                    .child(
                        counts
                            .id("table-form-total")
                            .debug_selector(|| "table-form-total".into())
                            .role(Role::Status)
                            .aria_label(total),
                    )
                    .children(self.waiting_words(form, theme, cx)),
            )
            .children(notes.enumerate().map(|(at, words)| {
                caption(words.clone())
                    .when(
                        shown.compare.is_some() || matches!(form.kind, Kind::Read(_)),
                        |line| line.whitespace_normal(),
                    )
                    .id(("table-form-note", at))
                    .role(Role::Note)
                    .aria_label(words)
            }))
            .children(
                shown
                    .diagram
                    .as_ref()
                    .map(|diagram| diagram.view(theme, cx)),
            )
            .children(
                shown
                    .compare
                    .as_ref()
                    .map(|rows| {
                        let label = say("Preview", "Xem trước");
                        rows.view(label, inner_width).into_any_element()
                    })
                    .or_else(|| {
                        preview.rows().map(|rows| {
                            if matches!(form.kind, Kind::Join(_) | Kind::Shape(_)) {
                                rows.result_view(name, f32::from(inner_width), cx)
                                    .into_any_element()
                            } else if compact_table {
                                rows.view_in_preview(name, cx).into_any_element()
                            } else {
                                rows.view(name, cx).into_any_element()
                            }
                        })
                    })
                    .map(|rows| {
                        div()
                            .debug_selector(|| "table-form-table".into())
                            .min_h(px(0.))
                            .map(|frame| match &shown.compare {
                                Some(rows) => frame.h(rows.height()),
                                None if compact_table => frame
                                    .h(preview
                                        .rows()
                                        .map_or(px(0.), |rows| rows.preview_height(cx)))
                                    .flex_shrink(1.),
                                None => frame.flex_1(),
                            })
                            .rounded(px(metrics::CONTROL_RADIUS))
                            .border_1()
                            .border_color(rgb(theme.border))
                            .overflow_hidden()
                            .child(rows)
                    }),
            )
    }

    /// The variables that can take this result, and the chosen one in any case.
    fn fitting_results(&self, form: &TableForm, at: usize) -> Vec<(Id, String)> {
        let mut items = form.results.clone();
        if let (Some(formula), Some(draft)) = (form.formula(), self.document.editable()) {
            let variables = draft.document().variables();
            items.retain(|(id, _)| {
                form.result[at].variable.as_ref() == Some(id) || { variables.iter() }
                    .any(|one| one.id == *id && one.ty == formula.ty())
            });
        }
        items
    }

    fn result_field(
        &self,
        form: &TableForm,
        at: usize,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = form.place.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let compact = form.kind.file_table_stage();
        let label = if matches!(form.kind, Kind::Compose(_)) {
            say("Save as", "Lưu với tên")
        } else {
            form.kind.result_label(at, locale)
        };
        let saved = self
            .picker
            .as_ref()
            .is_some_and(|p| p.saved_table.is_some());
        let (button, gone, again, icon) = match form.kind {
            Kind::Compose(_) | Kind::Formula(_) => (
                say("Use existing data", "Dùng dữ liệu hiện có"),
                say("Data item not found", "Không tìm thấy mục dữ liệu"),
                say("Make a new data item", "Tạo mục dữ liệu mới"),
                Icon::Variable,
            ),
            _ => (
                say("Use a table that is there", "Dùng bảng đã có"),
                say("Table not found", "Không tìm thấy bảng"),
                say("Make a new table", "Tạo bảng mới"),
                Icon::Table,
            ),
        };
        let id = match at {
            0 => "table-form-result",
            _ => "table-form-rest",
        };
        let field = self.typed_or_chosen(
            form,
            &form.result[at],
            Named {
                place: Open::Result(at),
                id: id.into(),
                label: label.into(),
                button,
                gone,
                icon,
                // The table of a saved step has its name in Data.
                type_again: (!saved || form.formula().is_some()).then_some(again),
                kind: form.kind.gives_a(),
                items: self.fitting_results(form, at),
            },
            move |form| form.result.get_mut(at),
            parts,
            cx,
        );
        let problem = form.problem.as_ref();
        let problem = problem.filter(|problem| problem.at == Spot::Result(at));
        if compact {
            let field = if form.result[at].variable.is_none() {
                let name = form.result[at].input.read(cx).value();
                let room = if self.fitting_results(form, at).is_empty() {
                    0.
                } else {
                    26.
                };
                crate::ui::form_controls::save_as::chip(
                    name,
                    (crate::style::Family::Table, Icon::Table),
                    parts.theme,
                    room,
                    field,
                )
            } else {
                div().w(px(172.)).min_w_0().child(field)
            };
            return div()
                .id(SharedString::from(format!("{id}-group")))
                .flex_none()
                .child(crate::ui::form_controls::save_as::row(
                    locale,
                    Some(label.to_owned()),
                    field,
                    parts.theme,
                ))
                .children(problem.map(|problem| {
                    problem_line("table-form-problem", problem.words, parts.theme)
                }));
        }
        if matches!(form.kind, Kind::Compose(_)) && form.result[at].variable.is_none() {
            return div()
                .id(SharedString::from(format!("{id}-group")))
                .flex_none()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(label)
                        .child(field),
                )
                .children(problem.map(|problem| {
                    problem_line("table-form-problem", problem.words, parts.theme)
                }));
        }
        parts
            .field_group(
                SharedString::from(format!("{id}-group")),
                label,
                div().flex().flex_col().gap_1().child(field).children(
                    problem.map(|problem| {
                        problem_line("table-form-problem", problem.words, parts.theme)
                    }),
                ),
                None,
            )
            .flex_none()
    }

    /// The settings of the step, then a name for each thing that it gives.
    fn table_form_settings(
        &self,
        form: &TableForm,
        parts: Parts<'static>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let blocks = match &form.kind {
            Kind::Filter(filter) => self.filter_settings(form, filter, parts, cx),
            Kind::Sort(sort) => self.sort_settings(form, sort, parts, cx),
            Kind::Group(group) => self.group_settings(form, group, parts, cx),
            Kind::Shape(shape) => self.shape_settings(form, shape, parts, cx),
            Kind::Join(join) => self.join_settings(form, join, parts, cx),
            Kind::Read(read) => self.read_settings(form, read, parts, window, cx),
            Kind::Compose(compose) => self.compose_settings(form, compose, parts, window, cx),
            Kind::Formula(formula) => self.formula_settings(form, formula, parts, cx),
            Kind::Script(script) => self.script_settings(form, script, parts, cx),
            Kind::If(condition) => self.condition_settings(form, condition, parts, cx),
            Kind::Rows(rows) => self.row_loop_settings(form, rows, parts, cx),
        };
        let theme = parts.theme;
        let results = (0..form.result.len()).map(|at| self.result_field(form, at, parts, cx));
        div()
            .id("table-form-settings")
            .debug_selector(|| "table-form-settings".into())
            .flex_initial()
            // A long note wraps and does not make the settings wider.
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&form.scroll)
            .flex()
            .flex_col()
            .gap(px(metrics::SPACE_14))
            .px_4()
            .py_4()
            .when(
                form.join().is_some_and(|join| join.comparison.is_some()),
                |side| side.gap(px(metrics::SPACE_10)),
            )
            .when(matches!(form.kind, Kind::Script(_)), |side| {
                side.gap_2().py_3()
            })
            .when(matches!(form.kind, Kind::Compose(_)), |side| {
                side.gap(px(7.))
            })
            .children(blocks)
            .children(results)
            .children(self.rows_offer(form, theme, cx))
            .children(self.names_left_out(theme))
            .children(self.rows_of_last_run(form, theme))
    }

    /// What a chosen Read step gave in the last run, as long as the rows of the
    /// form itself are not shown.
    fn rows_of_last_run(&self, form: &TableForm, theme: Theme) -> Option<Div> {
        let step = self.shown_step()?;
        let shows = matches!(form.kind, Kind::Read(_)) && !self.form_shows_more();
        (shows && self.run_has_rows_of(step))
            .then(|| self.step_rows(step, theme, self.row_height()).flex_none())
    }

    /// The table that comes in. A list when the step can read another one.
    pub(super) fn source_block(
        &self,
        form: &TableForm,
        source: &str,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = form.place.locale;
        let label = locale.label(Msg::Source("Rows from", "Hàng lấy từ"));
        let known = form.place.known.as_ref().map(|(table, _)| table);
        let shown = if form.chooses_source() {
            let choices = Choices {
                place: Open::Source(0),
                id: "table-form-source-choice".into(),
                label: label.into(),
                words: source.to_owned().into(),
                chosen: form
                    .sources
                    .iter()
                    .position(|(table, _)| Some(table) == known),
                items: form
                    .sources
                    .iter()
                    .map(|(_, name)| name.clone().into())
                    .collect(),
            };
            let pick: Pick = Rc::new(|form, at, _, _| {
                let table = form.sources.get(at).map(|(table, _)| table.clone());
                let now = form.place.known.as_ref().map(|(table, _)| table);
                form.wanted = table.filter(|table| Some(table) != now);
            });
            let list = self.choice(form, choices, &form.source, parts, pick, cx);
            div().w_full().child(list)
        } else {
            let held = file_form::field_anatomy::held(
                source.to_owned(),
                Some(Scalar::DataTable),
                parts.theme,
            );
            div().child(held)
        };
        // The mark stands beside the label. The news needs a line of its own.
        let news = known.is_some_and(|table| self.recalled_are_old(&[table]));
        let origin = self.recalled_note(known, locale, parts.theme);
        let (news, mark) = if news { (origin, None) } else { (None, origin) };
        if form.kind.file_table_stage() {
            return div()
                .id("table-form-source")
                .role(Role::Group)
                .aria_label(label)
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(parts.caption(label).flex_none())
                        .child(div().min_w_0().child(shown))
                        .children(mark),
                )
                .children(news);
        }
        let field = div()
            .flex()
            .flex_col()
            .items_start()
            .gap_2()
            .child(shown)
            .children(news);
        parts
            .field_group("table-form-source", label, field, None)
            .flex_none()
            .relative()
            .children(mark.map(|mark| div().absolute().top(px(2.)).right_0().child(mark)))
    }

    /// A heading and at its right the ways to go on.
    pub(super) fn two_choices<const N: usize>(
        &self,
        name: impl Into<SharedString>,
        choices: [Stateful<Div>; N],
        theme: Theme,
    ) -> Div {
        let name = name.into();
        let head = div()
            .flex_1()
            .min_w(px(96.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(name.clone());
        let segments = Parts::new(theme, Density::Compact)
            .segments(name.clone(), name)
            .flex_none()
            .children(choices);
        div()
            .flex()
            .flex_none()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(head)
            .child(segments)
    }

    pub(super) fn choice_segment(
        &self,
        id: impl Into<SharedString>,
        name: &'static str,
        on: bool,
        focus: &FocusHandle,
        set: impl Fn(&mut TableForm) + 'static,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id: SharedString = id.into();
        Parts::new(self.theme(), Density::Compact)
            .segment(id.clone(), name, on)
            .flex_auto()
            .debug_selector(move || id.into())
            .track_focus(focus)
            .on_click(cx.listener(move |studio, _, window, cx| {
                studio.change_table_form(window, cx, |form, _, _| set(form));
            }))
    }

    /// The button under a list that adds one more item. `full` says why there
    /// can be no more.
    pub(super) fn add_button(
        &self,
        id: &'static str,
        words: &'static str,
        full: Option<&'static str>,
        focus: &FocusHandle,
        add: impl Fn(&mut TableForm, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Div {
        let state = full.map_or(State::Rest, State::Disabled);
        let button = Parts::new(self.theme(), Density::Compact)
            .state(state)
            .button(id, Button::Quiet, words, Some(Icon::Plus))
            .when(id == "filter-add-rule", |button| button.px_0())
            .debug_selector(move || id.into())
            .track_focus(focus)
            .when(full.is_none(), |button| {
                button.on_click(cx.listener(move |studio, _, window, cx| {
                    studio.change_table_form(window, cx, &add);
                }))
            });
        div().flex().flex_none().child(button)
    }

    /// A small button of one item, such as Remove.
    pub(super) fn item_button(
        &self,
        id: String,
        words: String,
        icon: gpui::Svg,
        focus: &FocusHandle,
        act: impl Fn(&mut TableForm, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.theme();
        let tip = commands::tip(theme, &words);
        Parts::new(theme, Density::Compact)
            .button(SharedString::from(id.clone()), Button::Icon, words, None)
            .debug_selector(move || id)
            .track_focus(focus)
            .size(px(REMOVE))
            .p_0()
            .child(icon)
            .tooltip(tip)
            .on_click(cx.listener(move |studio, _, window, cx| {
                studio.change_table_form(window, cx, &act);
            }))
    }

    /// A text field, and a small button that puts something the workflow has in
    /// its place.
    pub(super) fn typed_or_chosen(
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
        let mut items: Vec<SharedString> = match (&form.kind, place) {
            (Kind::Read(read), Open::File) => read.path_menu_labels(form.place.locale),
            _ => named
                .items
                .iter()
                .map(|(_, name)| name.clone().into())
                .collect(),
        };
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
            .map(|at| at.map_or_else(|| named.gone.to_owned(), |at| named.items[at].1.clone()));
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
        let beside_input = form.kind.file_table_stage() && matches!(place, Open::Result(_))
            || matches!(
                (&form.kind, place),
                (Kind::Filter(_), Open::Rule(_, Part::Value(_)))
            );
        let has_choices = !choices.items.is_empty();
        let button = has_choices.then(|| {
            let selector = choices.id.to_string();
            let icon = Parts::new(theme, Density::Compact)
                .button(
                    choices.id.clone(),
                    Button::Icon,
                    choices.label.clone(),
                    (!matches!(form.kind, Kind::Compose(_))).then_some(
                        if matches!(place, Open::Result(_)) && form.kind.file_table_stage() {
                            Icon::Expanded
                        } else {
                            named.icon
                        },
                    ),
                )
                .debug_selector(move || selector)
                .track_focus(&field.focus)
                .aria_expanded(form.open == Some(place))
                .size(px(26.))
                .min_h(px(26.))
                .p_0()
                .flex_none()
                .when(matches!(form.kind, Kind::Compose(_)), |d| d.child("⌄"))
                .tooltip(commands::tip(theme, named.button));
            self.menu(
                form,
                choices,
                (icon, &field.focus),
                gpui::Anchor::TopRight,
                pick,
                cx,
            )
        });
        let selector = id.to_string();
        let Some(words) = held else {
            if matches!(form.kind, Kind::Compose(_)) {
                let name = field.input.read(cx).value().to_owned();
                let tone = theme.tone(crate::style::Family::Text);
                return div()
                    .id(id)
                    .debug_selector(move || selector)
                    .role(Role::Group)
                    .aria_label(label)
                    .flex()
                    .items_center()
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .bg(rgb(tone.fill))
                    .pl_2()
                    .child(Icon::FormatText.glyph(tone.ink))
                    .child(
                        div()
                            .relative()
                            .min_w(px(46.))
                            .max_w(px(178.))
                            .h(px(28.))
                            .child(
                                div()
                                    .opacity(0.)
                                    .px(px(11.))
                                    .whitespace_nowrap()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(name),
                            )
                            .child(div().absolute().inset_0().child(field.input.clone())),
                    )
                    .children(button)
                    .into_any_element();
            }
            // The input is the field, so that it alone shows the keyboard.
            let frame = div()
                .id(id)
                .role(Role::Group)
                .aria_label(label)
                .debug_selector(move || selector)
                .relative();
            return if beside_input {
                frame
                    .flex()
                    .items_center()
                    .child(div().flex_1().min_w_0().child(field.input.clone()))
                    .children(button.map(|button| div().flex_none().child(button)))
            } else {
                frame.child(field.input.clone()).children(
                    button.map(|button| div().absolute().right(px(5.)).top(px(5.)).child(button)),
                )
            }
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
    pub(super) fn choice(
        &self,
        form: &TableForm,
        choices: Choices,
        focus: &FocusHandle,
        parts: Parts<'static>,
        pick: Pick,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let open = form.open == Some(choices.place);
        let selector = choices.id.to_string();
        let compact_pair = matches!(choices.place, Open::Pair(_, PairPart::Column(_)))
            && form.join().is_some_and(|join| join.comparison.is_some());
        // The end of these words says which format it is, or that the column is
        // lost, so they may take more lines.
        let whole = matches!(choices.place, Open::Pair(_, PairPart::Reading(_)))
            || matches!(choices.place, Open::Pair(key, PairPart::Column(side))
                if form.join().is_some_and(|join| join.is_lost(key, side)));
        let (id, label, words) = (
            choices.id.clone(),
            choices.label.clone(),
            choices.words.clone(),
        );
        let sentence_select = effect::preview_kind(&form.kind)
            && matches!(
                choices.place,
                Open::Rule(..) | Open::Pair(..) | Open::Source(_) | Open::Option(_)
            );
        let group_value = matches!(
            (&form.kind, choices.place),
            (Kind::Group(_), Open::Rule(_, Part::Column | Part::Operator))
        );
        let field = if group_value {
            parts.quiet_choice_field(id, label, words, open)
        } else if whole || sentence_select {
            parts.whole_choice_field(id, label, words, open).when(
                sentence_select && !whole,
                |field| {
                    field
                        .border_color(gpui::transparent_black())
                        .bg(gpui::transparent_black())
                        .px_0()
                },
            )
        } else if matches!(
            (&form.kind, choices.place),
            (Kind::Read(_), Open::Option(_)) | (Kind::Filter(_), Open::Rule(_, Part::Reading))
        ) {
            parts.quiet_choice_field(id, label, words, open)
        } else {
            parts.choice_field(id, label, words, open)
        };
        let trigger = field
            .when(matches!(form.kind, Kind::Compose(_) | Kind::If(_)), |d| {
                d.border_0().bg(rgb(parts
                    .theme
                    .tone(if matches!(form.kind, Kind::Compose(_)) {
                        crate::style::Family::Text
                    } else {
                        crate::style::Family::Logic
                    })
                    .fill))
            })
            .debug_selector(move || selector)
            .track_focus(focus)
            .when(
                matches!(
                    (&form.kind, choices.place),
                    (Kind::Filter(_), Open::Rule(_, Part::Reading))
                ),
                |field| field.h(px(metrics::ROW_COMPACT)),
            )
            .when(
                !open
                    && matches!(
                        (&form.kind, choices.place),
                        (
                            Kind::Filter(_),
                            Open::Rule(_, Part::Column | Part::Operator)
                        )
                    ),
                |field| {
                    field
                        .bg(rgb(parts.theme.panel))
                        .border_color(gpui::transparent_black())
                        .px_2()
                        .gap_1()
                },
            )
            .when(compact_pair, |field| field.gap_1().px_2())
            .when(sentence_select && !whole, |field| {
                field.justify_start().gap_1()
            })
            // The whole value, where the field is too narrow for it.
            .when(!open, |field| {
                field.tooltip(commands::tip(self.theme(), &choices.words))
            });
        div().w_full().child(self.menu(
            form,
            choices,
            (trigger, focus),
            gpui::Anchor::TopLeft,
            pick,
            cx,
        ))
    }

    fn menu(
        &self,
        form: &TableForm,
        choices: Choices,
        trigger: (Stateful<Div>, &FocusHandle),
        placement: gpui::Anchor,
        pick: Pick,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let place = choices.place;
        let items = choices
            .items
            .iter()
            .enumerate()
            .map(|(at, words)| {
                Some(Choice {
                    key: at.to_string().into(),
                    label: words.clone(),
                    checked: choices.chosen == Some(at),
                })
            })
            .collect();
        let studio = cx.entity().downgrade();
        let toggled = studio.clone();
        div()
            .when(matches!(placement, gpui::Anchor::TopLeft), |frame| {
                frame.w_full()
            })
            .key_context(crate::ui::KIT_SURFACE)
            .child(menu::choices(
                SharedString::from(format!("{}-list", choices.id)),
                trigger,
                placement,
                form.open == Some(place),
                items,
                move |open, window, cx| {
                    let open = open.then_some(place);
                    let _ = toggled.update(cx, |studio, cx| {
                        studio.update_table_form(window, cx, false, |form, _, _| {
                            if open.is_some() || form.open == Some(place) {
                                form.open = open;
                            }
                        });
                    });
                },
                move |key, window, cx| {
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
                },
            ))
    }

    fn table_form_footer(
        &self,
        picker: &Picker,
        form: &TableForm,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let locale = form.place.locale;
        let pending = picker.leaving.pending.is_some();
        let problem = form
            .problem
            .as_ref()
            .filter(|p| pending || p.at == Spot::Form);
        let cancel = locale.label(match pending {
            true => Msg::TableFormKeepEditing,
            false => Msg::Cancel,
        });
        let apply = locale.label(match picker.adds() {
            true => form_place::ADD,
            false => Msg::Apply,
        });
        let cancel_form = move |studio: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            if pending {
                studio.keep_form(window, cx);
            } else {
                studio.cancel_picker(window, cx);
            }
        };
        let cancel_button = if form.kind.file_table_stage() && !pending {
            ui::dialog::secondary(theme, button(theme, "cancel-insert"))
                .bg(rgb(theme.panel))
                .border_color(gpui::transparent_black())
        } else {
            ui::dialog::secondary(theme, button(theme, "cancel-insert"))
        };
        let row =
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .children(problem.map(|problem| {
                            problem_line("table-form-problem", problem.words, theme)
                        })),
                )
                .children(self.discard_button(picker, theme, cx))
                .child(
                    cancel_button
                        .when(matches!(form.kind, Kind::Compose(_) | Kind::If(_)), |d| {
                            d.border_0()
                        })
                        .debug_selector(move || {
                            if pending {
                                "form-keep"
                            } else {
                                "cancel-insert"
                            }
                            .into()
                        })
                        .key_context("ActivateChoice")
                        .track_focus(&picker.cancel)
                        .aria_label(cancel)
                        .child(cancel)
                        .on_action(cx.listener(move |studio, _: &ActivateChoice, window, cx| {
                            cancel_form(studio, window, cx);
                        }))
                        .on_click(cx.listener(move |studio, _, window, cx| {
                            cancel_form(studio, window, cx);
                        })),
                )
                .child(
                    ui::dialog::primary(theme, button_base(theme, "table-form-apply"))
                        .debug_selector(|| "table-form-apply".into())
                        .key_context("ActivateChoice")
                        .track_focus(&picker.submit)
                        .aria_label(apply)
                        .child(apply)
                        .on_action(cx.listener(|studio, _: &ActivateChoice, window, cx| {
                            studio.apply_table_form(window, cx);
                        }))
                        .on_click(cx.listener(|studio, _, window, cx| {
                            studio.apply_table_form(window, cx);
                        })),
                );
        self.form_foot(picker, row, theme, cx)
    }
}

/// The frame of one item of a list: a rule, a pair of columns or a sort key.
pub(super) fn item_card(id: String, name: String, wrong: bool, theme: Theme) -> Stateful<Div> {
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id)
        .role(Role::Group)
        .aria_label(name)
        .flex()
        .flex_none()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(metrics::CARD_RADIUS))
        .border_1()
        .border_color(rgb(if wrong { theme.danger } else { theme.border }))
}

pub(super) fn problem_line(
    id: &'static str,
    words: impl Into<SharedString>,
    theme: Theme,
) -> Stateful<Div> {
    let words = words.into();
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Alert)
        .aria_label(words.clone())
        .flex()
        .gap_1()
        .text_size(px(metrics::CAPTION))
        .line_height(px(metrics::CAPTION_LINE))
        .text_color(rgb(theme.danger))
        .child(Icon::Warning.glyph(theme.danger).size(px(14.)).flex_none())
        .child(div().min_w_0().child(words))
}
