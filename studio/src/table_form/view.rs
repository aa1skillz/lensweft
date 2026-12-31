//! How a table form looks: a heading that stays, the settings that scroll, and
//! the buttons that stay. Every control names itself for a screen reader.
use super::*;
use crate::ui::parts::{Button, Density, Parts, State};
use gpui_component::live_region::LiveRegion;
use herogpui_components::{Dropdown, DropdownPlacement, MenuItem};

const WIDTH: f32 = 468.;
/// The part of a wide window that the sheet takes, with the rows in it.
const SHARE: f32 = 0.6;
/// Less than a card with some room around it shows no step.
const LEAST_CANVAS: f32 = 300.;
const LEAST_ROWS: f32 = 400.;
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
    /// Where the sheet stands: at the right, so that the step stays in view
    /// beside it, or over a small window.
    /// `below_bar` has it below the bar already, so the bar does not count here.
    fn table_form_bounds(window: &Window) -> Bounds<Pixels> {
        let viewport = window_frame::dialog_size(window);
        let edge = px(metrics::SPACE_8);
        let compact = Self::compact(window);
        // Beside the canvas it is one more sheet and starts where they start.
        let top = if compact { edge } else { px(0.) };
        let height = (viewport.height - edge - top).max(px(0.));
        let room = (viewport.width - edge * 2.).max(px(0.));
        let width = if compact {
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

    /// Where the canvas ends beside an open form. None where the form lies over
    /// the workflow.
    pub(in crate::studio) fn beside_table_form(&self, window: &Window) -> Option<i32> {
        self.picker.as_ref()?.table_form.as_ref()?;
        let start = f32::from(Self::table_form_bounds(window).left()) - metrics::SPACE_8;
        (!Self::compact(window) && start >= LEAST_CANVAS).then_some(start as i32)
    }

    pub(in crate::studio) fn table_form_sheet(
        &self,
        picker: &Picker,
        form: &TableForm,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = self.theme();
        let parts = Parts::new(theme, Density::Comfortable);
        let bounds = Self::table_form_bounds(window);
        let compact = Self::compact(window);
        // Give code the wider column even at the minimum side-by-side width.
        let settings_width = match form.kind {
            Kind::Script(_) => 352.,
            Kind::Join(ref join) if join.comparison.is_some() => 388.,
            _ => WIDTH,
        };
        let (title, place) = self.table_form_heading(picker, form);
        let sheet = div()
            .id("table-form")
            .debug_selector(|| "table-form".into())
            .role(Role::Dialog)
            .aria_label(title.clone())
            .aria_description(place.clone())
            .key_context("ActionPicker ActionConfiguration")
            .on_action(cx.listener(|studio, _: &Dismiss, window, cx| {
                if studio.table_form().is_some_and(|form| {
                    form.leaving.pending.is_some() && !form.menu_open() && !form.is_composing(cx)
                }) {
                    studio.keep_table_form(window, cx);
                } else {
                    cx.propagate();
                }
            }))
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
            .child(self.table_form_header(form, title, place, theme, cx))
            .children(compact.then(|| self.form_tabs(form, theme, cx)))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(!compact || !form.shows_rows, |body| {
                        let settings = self.table_form_settings(form, parts, cx);
                        body.child(settings.when(!compact, |side| {
                            side.flex_none().w(px(settings_width)).h_full()
                        }))
                    })
                    .when(!compact || form.shows_rows, |body| {
                        let width = if compact {
                            bounds.size.width
                        } else {
                            bounds.size.width - px(settings_width + 1.)
                        };
                        body.child(self.rows_side(form, !compact, width, theme, cx))
                    }),
            )
            .child(self.table_form_footer(picker, form, theme, cx));
        let pointer = form.leaving.pointer.clone();
        let press = pointer.clone();
        let motion = pointer.clone();
        let track = gpui::canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let motion = motion.clone();
                window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, _, _| {
                    if phase == gpui::DispatchPhase::Capture
                        && let Some((from, false)) = motion.get()
                    {
                        let delta = event.position - from;
                        let slop = px(metrics::SPACE_8);
                        if delta.x.abs() > slop || delta.y.abs() > slop {
                            motion.set(Some((from, true)));
                        }
                    }
                });
            },
        )
        .absolute()
        .size_0();
        deferred(
            div()
                .absolute()
                .inset_0()
                .child(track)
                .child(
                    div()
                        .id("table-form-back")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .cursor(gpui::CursorStyle::Arrow)
                        .on_mouse_down(MouseButton::Left, move |event, window, _| {
                            press.set(Some((event.position, false)));
                            window.prevent_default();
                        })
                        .on_scroll(cx.listener(Self::scroll_beside_table_form))
                        .on_click(cx.listener(
                            move |studio, event: &gpui::ClickEvent, window, cx| {
                                let was_drag = pointer.take().is_some_and(|(_, dragged)| dragged);
                                if was_drag || matches!(event, gpui::ClickEvent::Mouse(mouse)
                                    if (mouse.up.position.x - mouse.down.position.x).abs() > px(metrics::SPACE_8)
                                      || (mouse.up.position.y - mouse.down.position.y).abs() > px(metrics::SPACE_8))
                                {
                                    return;
                                }
                                studio.press_beside_table_form(event.position(), window, cx);
                            },
                        )),
                )
                .child(sheet),
        )
        // The open list is painted after its form, not behind it.
        .with_priority(usize::from(!form.menu_open()))
        .into_any_element()
    }

    fn table_form_header(
        &self,
        form: &TableForm,
        title: String,
        place: String,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = form.place.locale;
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
            .child(
                match (&form.kind, crate::catalog::registered_entry(read::ID, 1)) {
                    (Kind::Join(join), _) if join.comparison.is_some() => {
                        let entry = crate::catalog::registered_entry(
                            "data.join",
                            lensweft_catalog::COMPARE_VERSION,
                        );
                        entry.map_or_else(
                            || library::step_tile(form.kind.action(), theme),
                            |entry| library::action_tile(entry, false, theme),
                        )
                    }
                    (Kind::Read(_), Some(entry)) => library::action_tile(entry, false, theme),
                    _ => library::step_tile(form.kind.action(), theme),
                },
            )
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
        let text = match &form.kind {
            Kind::Compose(compose) => Some(self.composed_side(form, compose, theme, cx)),
            Kind::Formula(formula) => Some(self.formula_side(form, formula, theme, cx)),
            Kind::Script(script) => Some(self.script_side(form, script, theme, cx)),
            Kind::If(condition) => Some(self.condition_side(form, condition, theme, cx)),
            _ => None,
        };
        let compares = form.join().is_some_and(|join| join.comparison.is_some());
        let shown = preview
            .shown
            .as_ref()
            .filter(|_| !compares || preview.compare_left_out().is_some());
        let body = match (&preview.state, shown) {
            _ if text.is_some() => div()
                .flex()
                .flex_1()
                .min_h_0()
                .children(text)
                .into_any_element(),
            (preview::State::None(words), _) => note(words.clone()).into_any_element(),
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
                side.border_l_1()
                    .border_color(rgb(theme.border))
                    .bg(rgb(theme.canvas))
            })
            .gap_3()
            .relative()
            .children(self.waiting_line(form, theme, cx))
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
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(metrics::BODY))
                .text_color(rgb(theme.ink))
                .children(rows.counts.iter().enumerate().map(|(at, count)| {
                    div()
                        .max_w_full()
                        .whitespace_normal()
                        .when(at == 0, |words| {
                            words
                                .font_weight(FontWeight::NORMAL)
                                .text_color(rgb(theme.muted))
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
                    .compare
                    .as_ref()
                    .map(|rows| {
                        let label = say("Preview", "Xem trước");
                        let inner_width = (width - px(metrics::SPACE_16 * 2. + 2.)).max(px(0.));
                        rows.view(label, inner_width).into_any_element()
                    })
                    .or_else(|| {
                        preview
                            .rows()
                            .map(|rows| rows.view(name, cx).into_any_element())
                    })
                    .map(|rows| {
                        div()
                            .debug_selector(|| "table-form-table".into())
                            .min_h(px(0.))
                            .map(|frame| match &shown.compare {
                                Some(rows) => frame.h(rows.height()),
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
        let label = locale.label(form.kind.gives()[at].label);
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
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let blocks = match &form.kind {
            Kind::Filter(filter) => self.filter_settings(form, filter, parts, cx),
            Kind::Sort(sort) => self.sort_settings(form, sort, parts, cx),
            Kind::Group(group) => self.group_settings(form, group, parts, cx),
            Kind::Shape(shape) => self.shape_settings(form, shape, parts, cx),
            Kind::Join(join) => self.join_settings(form, join, parts, cx),
            Kind::Read(read) => self.read_settings(form, read, parts, cx),
            Kind::Compose(compose) => self.compose_settings(form, compose, parts, cx),
            Kind::Formula(formula) => self.formula_settings(form, formula, parts, cx),
            Kind::Script(script) => self.script_settings(form, script, parts, cx),
            Kind::If(condition) => self.condition_settings(form, condition, parts, cx),
            Kind::Rows(rows) => self.row_loop_settings(form, rows, parts, cx),
        };
        let results = (0..form.result.len()).map(|at| self.result_field(form, at, parts, cx));
        div()
            .id("table-form-settings")
            .debug_selector(|| "table-form-settings".into())
            .flex_1()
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
            .children(blocks)
            .children(results)
    }

    /// The table that comes in. A list when the step can read another one.
    pub(super) fn source_block(
        &self,
        form: &TableForm,
        source: &str,
        parts: Parts<'static>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let bare = |name: &str| file_form::field_anatomy::bare(name).to_owned();
        let locale = form.place.locale;
        let label = locale.label(Msg::Source("Rows from", "Hàng lấy từ"));
        let known = form.place.known.as_ref().map(|(table, _)| table);
        let shown = if form.chooses_source() {
            let choices = Choices {
                place: Open::Source(0),
                id: "table-form-source-choice".into(),
                label: label.into(),
                words: bare(source).into(),
                chosen: form
                    .sources
                    .iter()
                    .position(|(table, _)| Some(table) == known),
                items: form
                    .sources
                    .iter()
                    .map(|(_, name)| bare(name).into())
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
            let held =
                file_form::field_anatomy::held(bare(source), Some(Scalar::DataTable), parts.theme);
            div().child(held)
        };
        let origin = self.recalled_note(known, locale, parts.theme);
        let field = div()
            .flex()
            .flex_col()
            .items_start()
            .gap_2()
            .child(shown)
            .children(origin);
        parts
            .field_group("table-form-source", label, field, None)
            .flex_none()
    }

    /// A heading and at its right the ways to go on.
    pub(super) fn two_choices<const N: usize>(
        &self,
        name: &'static str,
        choices: [Stateful<Div>; N],
        theme: Theme,
    ) -> Div {
        let head = div()
            .flex_1()
            .min_w_0()
            .font_weight(FontWeight::SEMIBOLD)
            .child(name);
        let segments = Parts::new(theme, Density::Compact)
            .segments(SharedString::from(name), name)
            .flex_none()
            .children(choices);
        div()
            .flex()
            .flex_none()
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
        let shown = |name: &str| file_form::field_anatomy::bare(name).to_owned();
        let mut items: Vec<SharedString> = match (&form.kind, place) {
            (Kind::Read(read), Open::File) => read.path_menu_labels(form.place.locale),
            _ => named
                .items
                .iter()
                .map(|(_, name)| shown(name).into())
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
    pub(super) fn choice(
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
        let field = if whole {
            parts.whole_choice_field(id, label, words, open)
        } else {
            parts.choice_field(id, label, words, open)
        };
        let trigger = field
            .debug_selector(move || selector)
            .track_focus(focus)
            .when(compact_pair, |field| field.gap_1().px_2())
            // The whole value, where the field is too narrow for it.
            .when(!open, |field| {
                field.tooltip(commands::tip(self.theme(), &choices.words))
            })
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
                studio.update_table_form(window, cx, false, |form, _, _| {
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
        let locale = form.place.locale;
        let pending = form.leaving.pending.is_some();
        let label = |en, vi| locale.label(Msg::Source(en, vi));
        let note = if form.leaving.blocked_press {
            if pending {
                locale.label(Msg::TableFormAnswerFirst)
            } else {
                locale.label(Msg::TableFormBlocked)
            }
        } else {
            label(
                "The workflow changes when you press Apply",
                "Quy trình chỉ đổi khi bạn nhấn Áp dụng",
            )
        };
        let question = pending.then(|| {
            let (title, _) = self.table_form_heading(picker, form);
            label("Keep your changes to {step}?", "Giữ thay đổi cho {step}?")
                .replace("{step}", &title)
        });
        let problem = form
            .problem
            .as_ref()
            .filter(|p| pending || p.at == Spot::Form);
        let cancel = if pending {
            locale.label(Msg::TableFormKeepEditing)
        } else {
            locale.label(Msg::Cancel)
        };
        let apply = locale.label(Msg::Apply);
        let notice = form.leaving.blocked_press;
        let note = if pending && !notice { "" } else { note };
        let cancel_form = move |studio: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            if pending {
                studio.keep_table_form(window, cx);
            } else {
                studio.cancel_picker(window, cx);
            }
        };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_2()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(rgb(theme.border))
            .children(question.map(|words| {
                div()
                    .id("table-form-leave-question")
                    .debug_selector(|| "table-form-leave-question".into())
                    .text_size(px(metrics::BODY))
                    .line_height(px(metrics::BODY_LINE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(LiveRegion::new("leave-question", words))
            }))
            .child(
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
                            .when(notice, |side| {
                                side.child(
                                    div()
                                        .id("table-form-blocked")
                                        .debug_selector(|| "table-form-blocked".into())
                                        .child(LiveRegion::new("blocked-press", note)),
                                )
                            })
                            .when(!notice && problem.is_none(), |side| side.child(note))
                            .children(problem.map(|problem| {
                                problem_line("table-form-problem", problem.words, theme)
                            })),
                    )
                    .children(form.leaving.discard.as_ref().map(|focus| {
                        let discard = locale.label(Msg::TableFormDiscard);
                        Parts::new(theme, Density::Comfortable)
                            .button("table-form-discard", Button::Secondary, discard, None)
                            .debug_selector(|| "table-form-discard".into())
                            .track_focus(focus)
                            .key_context("ActivateChoice")
                            .on_action(cx.listener(|studio, _: &ActivateChoice, window, cx| {
                                studio.discard_table_form(window, cx);
                            }))
                            .on_click(cx.listener(|studio, _, window, cx| {
                                studio.discard_table_form(window, cx);
                            }))
                    }))
                    .child(
                        ui::dialog::secondary(theme, button(theme, "cancel-insert"))
                            .debug_selector(move || {
                                if pending {
                                    "table-form-keep"
                                } else {
                                    "cancel-insert"
                                }
                                .into()
                            })
                            .key_context("ActivateChoice")
                            .track_focus(&picker.cancel)
                            .aria_label(cancel)
                            .child(cancel)
                            .on_action(cx.listener(
                                move |studio, _: &ActivateChoice, window, cx| {
                                    cancel_form(studio, window, cx);
                                },
                            ))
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
                            .aria_description(note)
                            .child(apply)
                            .on_action(cx.listener(|studio, _: &ActivateChoice, window, cx| {
                                studio.apply_table_form(window, cx);
                            }))
                            .on_click(cx.listener(|studio, _, window, cx| {
                                studio.apply_table_form(window, cx);
                            })),
                    ),
            )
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
