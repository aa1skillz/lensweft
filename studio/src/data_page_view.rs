//! How the tab Data looks: one column of names, and below the chosen one what
//! there is to know about it. Its rows are in Results, which have the room.
use super::*;
use crate::style::Family;
use crate::ui::parts::{Button, Density, Parts};
use gpui::{Modifiers, relative};

pub(super) fn file_caption(path: &str, locale: Locale) -> String {
    let safe = private_values::safe_json_text(path, 8192, locale);
    let file = safe
        .rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .unwrap_or_default();
    run_results::excerpt(file, false)
}

/// Use compact heading and picker sizing in narrow New value forms.
const COMPACT_NAME_FORM: f32 = 360.;
const ITEM: f32 = metrics::BUTTON;
/// What belongs to a name begins below its words and not below its picture.
const INDENT: f32 = 34.;

pub(super) fn say(locale: Locale, en: &'static str, vi: &'static str) -> &'static str {
    locale.label(Msg::Source(en, vi))
}

pub(in crate::studio) fn type_words(ty: Scalar, locale: Locale) -> &'static str {
    match ty {
        Scalar::DataTable => say(locale, "Table", "Bảng"),
        Scalar::Text => say(locale, "Text", "Văn bản"),
        Scalar::Boolean => say(locale, "Yes or no", "Có hoặc không"),
        Scalar::Integer => say(locale, "Number", "Số"),
        Scalar::Date => say(locale, "Date", "Ngày"),
        Scalar::FilePath => say(locale, "File", "Tệp"),
        Scalar::FolderPath => say(locale, "Folder", "Thư mục"),
        Scalar::Json => "JSON",
        Scalar::List => say(locale, "List of texts", "Danh sách văn bản"),
        Scalar::Record => say(locale, "Record", "Bản ghi"),
        _ => say(locale, "Value", "Giá trị"),
    }
}

pub(super) fn type_tile(ty: Scalar) -> (Icon, Family) {
    let tile = variables::type_tile(ty);
    (tile.icon, tile.family)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StepRole {
    Input,
    Output,
    Match,
}

pub(super) struct Sample {
    name: String,
    ty: Scalar,
    pub(super) value: Option<String>,
}

impl Reading {
    fn words(self, locale: Locale) -> &'static str {
        match self {
            Self::Text => say(locale, "Text", "Văn bản"),
            Self::Number => say(locale, "Number", "Số"),
            Self::Date => say(locale, "Date", "Ngày"),
        }
    }

    fn unfit(self, locale: Locale) -> &'static str {
        match self {
            Self::Date => say(locale, "not a date", "không phải ngày"),
            _ => say(locale, "not a number", "không phải số"),
        }
    }
}

impl Facts {
    /// "All filled in", or "1 empty, 2 not a date".
    fn filled(&self, locale: Locale) -> String {
        let mut words = Vec::new();
        if self.empty > 0 {
            let empty = say(locale, "empty", "ô trống");
            words.push(format!("{} {empty}", locale.quantity(self.empty)));
        }
        if self.unfit > 0 {
            let unfit = self.reading.unfit(locale);
            words.push(format!("{} {unfit}", locale.quantity(self.unfit)));
        }
        match (words.is_empty(), self.rows) {
            // It has no cells, which the words beside this say.
            (true, 0) => String::new(),
            (true, _) => say(locale, "All filled in", "Đủ hết").into(),
            _ => words.join(", "),
        }
    }

    /// What is in the column, in two short lines.
    fn holds(&self, locale: Locale) -> [String; 2] {
        let number = |count| locale.quantity(count);
        let different = match locale {
            Locale::En => format!("{} different", number(self.different)),
            Locale::Vi => format!("{} giá trị khác nhau", number(self.different)),
        };
        if self.different == 0 {
            return [
                say(locale, "Nothing in it", "Không có gì").into(),
                String::new(),
            ];
        }
        if let (Some([low, middle, high]), false) = (&self.range, self.reading == Reading::Text) {
            let span = match locale {
                Locale::En => format!("{low} to {high}"),
                Locale::Vi => format!("{low} đến {high}"),
            };
            let middle = match locale {
                Locale::En => format!("Middle value {middle}"),
                Locale::Vi => format!("Giá trị ở giữa {middle}"),
            };
            return [span, middle];
        }
        if self.spaces > 0 {
            let spaces = number(self.spaces);
            let words = match (locale, self.spaces) {
                (Locale::En, 1) => "1 has an extra space".into(),
                (Locale::En, _) => format!("{spaces} have an extra space"),
                (Locale::Vi, _) => format!("{spaces} ô thừa khoảng trắng"),
            };
            return [different, words];
        }
        let common = self.common.iter().filter(|(_, times)| *times > 1).take(3);
        let common: Vec<_> = common
            .map(|(cell, times)| format!("{cell} {}", number(*times)))
            .collect();
        [different, common.join(", ")]
    }
}

#[derive(Clone, Copy)]
enum Line {
    Section(Part, usize),
    Value(usize, (usize, Option<StepRole>)),
}

/// Stable across scroll frames. The list renderer only builds visible rows.
pub(super) struct Visible {
    query: String,
    step: Option<Id>,
    multiple: bool,
    empty: bool,
    open: bool,
    order: Rc<[Id]>,
    lines: Vec<Line>,
}

impl Studio {
    /// None while the page is closed.
    pub(in crate::studio) fn data_page_view(
        &self,
        width: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let page = self.data.0.as_deref()?;
        let draft = self.document.editable()?;
        let locale = self.locale;
        let root = || {
            div()
                .id("data-page")
                .debug_selector(|| "data-page".into())
                .role(Role::Group)
                .aria_label(locale.label(TITLE))
                .key_context("VariablesTab")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .bg(rgb(theme.workspace))
                .text_color(rgb(theme.ink))
        };
        if let Some(form) = &page.port_form {
            return Some(root().child(self.add_port_view(form, width, theme, cx)));
        }
        if let Some(form) = self.data_new_line(page, width < COMPACT_NAME_FORM, theme, cx) {
            return Some(root().child(form));
        }
        Some(
            root()
                .child(self.data_head(page, theme))
                .child(self.data_list(page, draft, theme, cx))
                .child(self.data_footer(page, theme, cx)),
        )
    }

    fn new_data_button(&self, page: &Page, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let locale = self.locale;
        let parts = Parts::new(theme, Density::Compact);
        let words = say(locale, "New value", "Thêm giá trị");
        let new = parts
            .button("data-new", Button::Icon, words, Some(Icon::Plus))
            .debug_selector(|| "data-new".into())
            .aria_description(say(
                locale,
                "Create a table or another workflow value",
                "Tạo bảng hoặc giá trị khác cho quy trình",
            ))
            .tooltip(commands::tip(theme, words))
            .flex_none()
            .track_focus(&page.new);
        in_memory_run::pressed(new, cx, |s, w, c| s.start_data_name(None, w, c))
    }

    fn data_footer(&self, page: &Page, theme: Theme, cx: &Context<Self>) -> Div {
        if let Some(fields) = self.data_drop_fields(theme, cx) {
            return fields.p_2();
        }
        let locale = self.locale;
        let parts = Parts::new(theme, Density::Compact);
        let words = say(locale, "Manage data…", "Quản lý dữ liệu…");
        let manage = parts
            .button("data-manage", Button::Icon, words, Some(Icon::Settings))
            .debug_selector(|| "data-manage".into())
            .tooltip(commands::tip(theme, words))
            .flex_none()
            .track_focus(&page.manage);
        let title = say(locale, "Data page", "Trang dữ liệu");
        let explore = parts
            .button("data-explore", Button::Quiet, title, Some(Icon::Table))
            .debug_selector(|| "data-explore".into())
            .track_focus(&page.overview);
        div()
            .flex()
            .flex_none()
            .px_2()
            .justify_between()
            .flex_wrap()
            .py_2()
            .when(page.naming.is_none(), |actions| {
                actions
                    .child(in_memory_run::pressed(
                        explore,
                        cx,
                        Self::open_data_overview,
                    ))
                    .child(in_memory_run::pressed(manage, cx, |s, w, c| {
                        if !s.saved_value_holds(w, c) {
                            s.open_variables(w, c);
                        }
                    }))
            })
    }

    fn data_head(&self, page: &Page, theme: Theme) -> Div {
        // One line, like the one over the actions.
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_3()
            .pt_1()
            .pb_2()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .debug_selector(|| "data-find".into())
                    .child(page.find.clone())
                    .child(
                        div()
                            .absolute()
                            .left(px(12.))
                            .top_0()
                            .bottom_0()
                            .flex()
                            .items_center()
                            .child(Icon::Search.glyph(theme.muted)),
                    ),
            )
    }

    fn data_list(
        &self,
        page: &Page,
        draft: &Draft,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let open = page.shows_unused(cx);
        let mut list = div()
            .id("data-list")
            .debug_selector(|| "data-list".into())
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .role(Role::List)
            .aria_label(say(
                locale,
                "Tables and data items in the workflow",
                "Bảng và mục dữ liệu của quy trình",
            ))
            .flex_1()
            .px_2()
            .pb_3();
        // What the chosen step takes and gives is marked in the list.
        let chosen_step = { draft.selected.as_ref() }.filter(|_| draft.additional_steps.is_empty());
        let query = page.find.read(cx).value().trim().to_lowercase();
        let mut cached = page.visible.borrow_mut();
        if cached.as_ref().is_none_or(|v| {
            v.query != query
                || v.open != open
                || v.step != draft.selected
                || v.multiple == draft.additional_steps.is_empty()
        }) {
            let all = found(draft, page, cx);
            let order: Rc<[Id]> = { all.iter() }
                .filter(|(part, _)| open || *part != Part::Unused)
                .map(|(_, variable)| variable.id.clone())
                .collect();
            let all_uses = uses(draft.document());
            let role = |id: &Id| {
                if page.column_hit(id, &query) {
                    return Some(StepRole::Match);
                }
                let (step, uses) = (chosen_step?, all_uses.get(id)?);
                let of = |nodes: &[&Node]| nodes.iter().any(|node| node.id() == step);
                match (of(&uses.writers), of(&uses.readers)) {
                    (true, _) => Some(StepRole::Output),
                    (_, true) => Some(StepRole::Input),
                    _ => None,
                }
            };
            let variables = draft.document().variables();
            let indices: HashMap<_, _> = variables
                .iter()
                .enumerate()
                .map(|(i, v)| (&v.id, i))
                .collect();
            let mut lines = Vec::new();
            let mut at = 0;
            for group in Part::ORDER {
                let count = { all[at..].iter() }
                    .take_while(|(part, _)| *part == group)
                    .count();
                let port = group.port();
                if count == 0 && port.is_none() && group != Part::Variables {
                    continue;
                }
                lines.push(Line::Section(group, count));
                let rows = if group == Part::Unused && !open {
                    0
                } else {
                    count
                };
                for (offset, (_, variable)) in all[at..at + rows].iter().enumerate() {
                    let row = (at + offset, role(&variable.id));
                    lines.push(Line::Value(indices[&variable.id], row));
                }
                at += count;
            }

            *cached = Some(Rc::new(Visible {
                query,
                step: draft.selected.clone(),
                multiple: !draft.additional_steps.is_empty(),
                empty: all.is_empty(),
                open,
                order,
                lines,
            }));
        }
        let visible = cached.as_ref().unwrap().clone();
        drop(cached);
        let Visible {
            order,
            lines,
            query,
            ..
        } = visible.as_ref();
        if lines.len() >= VIRTUAL_AT {
            if page.long_list.item_count() != lines.len() {
                page.long_list
                    .reset_with_uniform_height(lines.len(), px(34.));
            }
            let render = cx.processor(move |s, i: usize, _, c| {
                let Some((page, draft)) = s.data.0.as_deref().zip(s.document.editable()) else {
                    return div().into_any_element();
                };
                s.data_line(
                    page,
                    draft,
                    visible.lines[i],
                    (&visible.order, &visible.query),
                    theme,
                    c,
                )
                .into_any_element()
            });
            return list.child(gpui::list(page.long_list.clone(), render).size_full());
        }
        if page.long_list.item_count() != 0 {
            page.long_list.reset(0);
        }
        list = list.overflow_y_scroll().track_scroll(&page.scroll);
        let empty_workflow = draft.document().variables().is_empty();
        if !empty_workflow {
            for &line in lines {
                list = list.child(self.data_line(page, draft, line, (order, query), theme, cx));
            }
        }
        if visible.empty {
            let words = match draft.document().variables().is_empty() {
                true => say(
                    locale,
                    "Add an input to ask for a value at Run.",
                    "Thêm đầu vào để hỏi giá trị khi chạy.",
                ),
                false => say(
                    locale,
                    "Nothing has this name.",
                    "Không có gì mang tên này.",
                ),
            };
            list = list.child(
                div()
                    .id("data-none")
                    .debug_selector(|| "data-none".into())
                    .role(Role::Status)
                    .aria_label(words)
                    .p_2()
                    .whitespace_normal()
                    .text_color(rgb(theme.muted))
                    .child(words),
            );
        }
        if empty_workflow {
            for &line in lines {
                list = list.child(self.data_line(page, draft, line, (order, query), theme, cx));
            }
        }
        list
    }

    fn data_line(
        &self,
        page: &Page,
        draft: &Draft,
        line: Line,
        (order, query): (&Rc<[Id]>, &str),
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = self.locale;
        let (index, row) = match line {
            Line::Value(index, row) => (index, row),
            Line::Section(group, count) => {
                let port = group.port();
                let open = page.shows_unused(cx);
                let words = match group {
                    Part::Asked => say(locale, "Asks for", "Cần cung cấp"),
                    Part::Config => say(locale, "Saved values", "Giá trị lưu sẵn"),
                    Part::Variables => say(locale, "In this workflow", "Trong quy trình này"),
                    Part::Outputs => say(locale, "Gives back", "Trả về"),
                    Part::Unused => say(locale, "Not used", "Không dùng đến"),
                };
                // A search shows what it found, so there is nothing to close.
                let closes = group == Part::Unused && page.find.read(cx).value().trim().is_empty();
                let label = if closes {
                    self.unused_button(page, words, count, open, theme, cx)
                } else {
                    heading(words, theme)
                };
                // The names are what one reads. A heading only parts them, and what
                // it can add is one small button at its end.
                let header = div()
                    .w_full()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .min_h(px(metrics::ROW_COMPACT))
                    .when(
                        group != Part::Asked || !draft.document().variables().is_empty(),
                        |row| row.child(label),
                    )
                    .when(group == Part::Variables, |row| {
                        row.child(self.new_data_button(page, theme, cx))
                    })
                    .children(
                        port.filter(|_| page.naming.is_none())
                            .map(|port| self.add_port_button(page, port, theme, cx)),
                    );
                let section = div()
                    .w_full()
                    .flex()
                    .flex_none()
                    .flex_col()
                    .pl_2()
                    .pt_1()
                    .child(header)
                    .when_some(port, |section, port| {
                        let id = match port {
                            ports::Port::Input => "data-inputs-section",
                            ports::Port::Output => "data-outputs-section",
                        };
                        section.debug_selector(move || id.into())
                    });
                return section;
            }
        };
        let Some(variable) = draft
            .document()
            .variables()
            .get(index)
            .filter(|v| order.get(row.0) == Some(&v.id))
        else {
            return div();
        };
        let item = self.data_item(page, variable, row, order, theme, cx);
        let loop_row = page.structure.loops.get(&variable.id);
        let loop_field = page.structure.parents.contains_key(&variable.id);
        let on = page.detail && page.chosen.as_ref() == Some(&variable.id);
        let detail =
            on.then(|| self.data_detail(page, draft, &uses(draft.document()), variable, theme, cx));
        let preview = (!on
            && matches!(row.1, Some(StepRole::Input | StepRole::Match))
            && variable.ty == Scalar::DataTable)
            .then(|| self.data_samples(&variable.id, theme, query));
        // One child for each name, as the list scrolls to them by number.
        div()
            .flex()
            .flex_none()
            .flex_col()
            .min_w_0()
            .when(loop_field, |group| {
                group.ml_5().border_l_1().border_color(rgb(theme.border))
            })
            .when_some(loop_row, |group, row| {
                let label = say(locale, "For each", "Với mỗi");
                group.child(
                    heading(format!("{label} · {}", row.source), theme)
                        .pt_2()
                        .pl_2()
                        .pb_1(),
                )
            })
            .when(on, |group| {
                group
                    .group("chosen-data")
                    .rounded(px(metrics::CARD_RADIUS))
                    .bg(rgb(theme.hover))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(div().flex_1().min_w_0().child(item))
                    .when(on, |row| {
                        let parts = Parts::new(theme, Density::Compact);
                        let rename = page.naming.is_none().then(|| {
                            let id = variable.id.clone();
                            let words = say(locale, "Rename", "Đổi tên");
                            let rename = parts
                                .button("data-rename", Button::Icon, words, Some(Icon::Edit))
                                .debug_selector(|| "data-rename".into())
                                .flex_none()
                                .track_focus(&page.rename)
                                .opacity(0.)
                                .group_hover("chosen-data", |s| s.opacity(1.))
                                .focus_visible(|s| s.opacity(1.));
                            in_memory_run::pressed(rename, cx, move |s, w, c| {
                                s.start_data_name(Some(id.clone()), w, c);
                            })
                        });
                        let pin = page
                            .naming
                            .is_none()
                            .then(|| self.selection_pin(lower_panel::Tab::Data, theme, cx))
                            .flatten();
                        row.children(rename).children(pin)
                    }),
            )
            .children(detail)
            .children(preview)
    }

    /// Opens the group of what no step works with, and closes it.
    fn unused_button(
        &self,
        page: &Page,
        words: &'static str,
        count: usize,
        open: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let icon = if open {
            Icon::Expanded
        } else {
            Icon::Collapsed
        };
        let count = self.locale.quantity(count);
        let tip = say(
            self.locale,
            "No step fills or uses these",
            "Chưa có bước nào điền hay dùng những mục này",
        );
        let button = button_base(theme, "data-unused")
            .debug_selector(|| "data-unused".into())
            .aria_label(format!("{words}, {count}"))
            .aria_description(tip)
            .aria_expanded(open)
            .tooltip(rail::status_tip(theme, tip))
            .track_focus(&page.unused_head)
            .hover(move |row| row.bg(rgb(theme.hover)))
            .h(px(metrics::ROW_COMPACT))
            .text_size(px(metrics::CAPTION))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(theme.muted))
            .px_1()
            .ml(px(-4.))
            .gap_1()
            .child(icon.glyph(theme.muted).size(px(12.)))
            .child(words)
            .child(Parts::new(theme, Density::Compact).caption(count).ml_1());
        in_memory_run::pressed(button, cx, move |s, _, c| {
            if let Some(page) = &mut s.data.0 {
                page.unused = !open;
                c.notify();
            }
        })
    }

    /// How many rows the last run gave this table, or what kind of value it is.
    fn data_caption(&self, variable: &Variable) -> String {
        let rows = (variable.ty == Scalar::DataTable)
            .then(|| self.data_rows(&variable.id))
            .flatten();
        match rows {
            Some(rows) => {
                let rows = results::row_words(rows, self.locale);
                match self.result_round(&variable.id) {
                    Some(results::Round::Last) => {
                        format!("{rows}, {}", say(self.locale, "last round", "vòng cuối"))
                    }
                    Some(results::Round::Earlier) => format!(
                        "{rows}, {}",
                        say(self.locale, "earlier round", "vòng trước")
                    ),
                    None => rows,
                }
            }
            None => type_words(self.data_kind(variable), self.locale).into(),
        }
    }

    pub(super) fn data_saved(&self, variable: &Variable) -> Option<String> {
        let value = self
            .document
            .editable()?
            .document()
            .saved_value(&variable.id)?;
        Some(if self.hidden_data(&variable.id) {
            hidden(self.locale)
        } else {
            saved::shown(value, self.locale)
        })
    }

    pub(super) fn data_rows(&self, id: &Id) -> Option<usize> {
        if self.hidden_data(id) {
            return None;
        }
        let (report, at) = self.kept_table(id)?;
        if let Some((_, Value::Table(table))) = at.and_then(|at| report.outputs.get(at)) {
            return Some(table.rows().len());
        }
        Some(results::current_table(&report, id)?.rows)
    }

    /// A bounded preview of the table the selected step reads. Never reopen its file.
    pub(super) fn first_data_row(&self, id: &Id, limit: usize) -> Vec<Sample> {
        let Some((report, at)) = self.kept_table(id) else {
            return Vec::new();
        };
        if self.hidden_data(id) {
            return Vec::new();
        }
        let value = |name: &str, cell: &String| {
            if sensitive(name) {
                hidden(self.locale)
            } else {
                safe_excerpt(cell, self.locale)
            }
        };
        if let Some((_, Value::Table(table))) = at.and_then(|at| report.outputs.get(at)) {
            let cells = table.rows().first().map(|r| r.cells()).unwrap_or_default();
            return table
                .columns()
                .take(limit)
                .enumerate()
                .map(|(i, col)| Sample {
                    name: col.name.to_owned(),
                    ty: col.ty,
                    value: cells.get(i).map(|cell| value(col.name, cell)),
                })
                .collect();
        }
        let Some(Cells::Few { names, rows }) = results::first_cells(&report, id) else {
            return Vec::new();
        };
        names
            .into_iter()
            .take(limit)
            .enumerate()
            .map(|(i, name)| Sample {
                ty: Scalar::Text,
                value: rows
                    .first()
                    .and_then(|r| r.get(i))
                    .map(|cell| value(&name, cell)),
                name,
            })
            .collect()
    }

    fn data_samples(&self, id: &Id, theme: Theme, query: &str) -> Div {
        let root = div()
            .flex()
            .flex_col()
            .ml(px(26.))
            .border_l_1()
            .border_color(rgb(theme.border))
            .pl_2();
        let sample = |Sample { name, ty, value }: Sample| {
            let tile = variables::type_tile(ty);
            div()
                .flex()
                .items_center()
                .gap_1()
                .h(px(30.))
                .pr_2()
                .child(tile.icon.glyph(theme.tone(tile.family).ink).size(px(15.)))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .when_some(value, |row, value| {
                    row.child(
                        div()
                            .min_w_0()
                            .max_w(relative(0.48))
                            .text_right()
                            .truncate()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(value),
                    )
                })
        };
        let root = root.when(self.data_run() != DataRun::Current, |v| v.opacity(0.65));
        let limit = if query.is_empty() {
            FEW_COLUMNS
        } else {
            usize::MAX
        };
        let cells = self.first_data_row(id, limit);
        let hit = |c: &Sample| c.name.to_lowercase().contains(query);
        let filter = !query.is_empty() && cells.iter().any(hit);
        root.children(
            cells
                .into_iter()
                .filter(|c| !filter || hit(c))
                .take(FEW_COLUMNS)
                .map(sample),
        )
    }

    fn data_item(
        &self,
        page: &Page,
        variable: &Variable,
        (at, role): (usize, Option<StepRole>),
        order: &Rc<[Id]>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = variable.id.clone();
        let on = page.chosen.as_ref() == Some(&id);
        let opened = on && page.detail;
        // The one stop for Tab: the chosen one, or the first when it is hidden.
        let offscreen = page.chosen.as_ref().is_none_or(|id| !order.contains(id));
        let stop = on || (offscreen && at == 0);
        let caption = self.data_caption(variable);
        let shown = self.data_saved(variable);
        let sample = page
            .structure
            .parents
            .get(&id)
            .and_then(|p| page.structure.loops.get(p))
            .and_then(|row| row.samples.get(&id));
        let report = self.last_run();
        let last = if self.hidden_data(&id) {
            Some(hidden(self.locale))
        } else {
            match report
                .as_ref()
                .map(|(r, _)| r)
                .and_then(|r| r.outputs.iter().find(|(key, _)| key == &id))
            {
                Some((_, Value::ListText(texts))) => {
                    let n = self.locale.quantity(texts.len());
                    Some(match (self.locale, texts.len()) {
                        (Locale::En, 1) => "1 item".to_owned(),
                        (Locale::En, _) => format!("{n} items"),
                        (Locale::Vi, _) => format!("{n} mục"),
                    })
                }
                Some((_, Value::Record(_) | Value::Table(_))) => None,
                _ if variable.ty == Scalar::FilePath => report
                    .as_ref()
                    .and_then(|(r, _)| {
                        r.outputs.iter().find_map(|(key, value)| match value {
                            Value::FilePath(path) if *key == id => Some(path.as_str()),
                            _ => None,
                        })
                    })
                    .or_else(|| self.last_answer(&id))
                    .map(|path| file_caption(path, self.locale)),
                _ => self.data_last_value(&id),
            }
        };
        // The rows are of a run from before a change.
        let old = self.data_run() != DataRun::Current
            && (last.is_some()
                || sample.is_some()
                || self.data_rows(&variable.id).is_some()
                || report.is_some_and(|(r, _)| r.outputs.iter().any(|(output, _)| *output == id)));
        let before = old && shown.is_none();
        // The value is there to be seen. Read out is only that there is one.
        let read = match shown {
            Some(_) => format!(
                "{}, {caption}, {}",
                variable.name,
                say(self.locale, "saved in the workflow", "lưu trong quy trình")
            ),
            None if before => format!(
                "{}, {caption}{}",
                variable.name,
                self.about_the_last_run(&id)
            ),
            None => format!("{}, {caption}", variable.name),
        };
        let shown = if !opened && old && shown.is_some() {
            shown
        } else if opened && last.is_some() {
            // The detail already shows the full retained value.
            None
        } else if variable.ty == Scalar::DataTable {
            self.data_rows(&id).filter(|_| !opened).map(|_| caption)
        } else {
            last.or_else(|| sample.cloned()).or(shown)
        };
        let (icon, family) = type_tile(self.data_kind(variable));
        let lit = id.clone();
        let selector: SharedString = format!("data-item-{}", id.as_str()).into();
        let focus = page.items.iter().find(|(item, _)| *item == id);
        let focus = focus.map(|(_, focus)| focus.clone().tab_stop(stop));
        let (order, click) = (order.clone(), id.clone());
        let table = variable.ty == Scalar::DataTable;
        let loop_row = page.structure.loops.contains_key(&id);
        let expanded = if loop_row {
            !page.find.read(cx).value().trim().is_empty()
                || self
                    .document
                    .editable()
                    .is_some_and(|draft| page.loop_open(&id, draft))
        } else {
            opened
                || (table
                    && matches!(role, Some(StepRole::Input | StepRole::Match))
                    && self.kept_table(&id).is_some())
        };
        let item = button_base(theme, selector.clone())
            .debug_selector(move || selector.to_string())
            .role(Role::ListItem)
            .tooltip(rail::status_tip(theme, &read))
            .aria_label(read)
            .aria_selected(on)
            .aria_expanded(expanded)
            .when_some(focus, |item, focus| item.track_focus(&focus))
            .hover(move |row| row.bg(rgb(theme.hover)))
            .h_auto()
            .min_h(px(34.))
            .w_full()
            .flex_none()
            .px_2()
            .gap_2()
            .when(
                table || loop_row || matches!(variable.ty, Scalar::Record | Scalar::List),
                |row| {
                    let arrow = if expanded {
                        Icon::Expanded
                    } else {
                        Icon::Collapsed
                    };
                    row.child(arrow.glyph(theme.muted).size(px(12.)).flex_none())
                },
            )
            .when(role == Some(StepRole::Output) && !opened, |row| {
                row.opacity(0.68)
            })
            .child(
                Parts::new(theme, Density::Compact)
                    .tile(icon, family)
                    .size(px(21.))
                    .rounded(px(metrics::CHIP_RADIUS)),
            )
            .on_hover(cx.listener(move |s, on: &bool, _, cx| {
                if let Some(page) = &mut s.data.0 {
                    if *on {
                        page.hovered = Some(lit.clone());
                    } else if page.hovered.as_ref() == Some(&lit) {
                        page.hovered = None;
                    }
                }
                s.light_table(&lit, *on, cx);
                cx.notify();
            }))
            .py_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(!opened, |name| name.truncate())
                    .when(opened, |name| name.whitespace_normal())
                    .when(on, |name| {
                        name.debug_selector(|| "data-title".into())
                            .when(opened, |v| v.font_weight(FontWeight::SEMIBOLD))
                    })
                    .child(if !opened && variable.name.chars().count() > 27 {
                        let head: String = variable.name.chars().take(10).collect();
                        let tail: String = variable
                            .name
                            .chars()
                            .skip(variable.name.chars().count() - 7)
                            .collect();
                        format!("{}…{}", head.trim_end(), tail.trim_start())
                    } else {
                        variable.name.clone()
                    }),
            )
            .when(before, |line| {
                line.child(
                    div()
                        .debug_selector(|| "data-from-before".into())
                        .flex_none()
                        .child(
                            div()
                                .debug_selector({
                                    let key = id.clone();
                                    move || format!("data-old-row-{}", key.as_str())
                                })
                                .child(Icon::Clock.glyph(theme.muted).size(px(12.))),
                        ),
                )
            })
            .when_some(shown, |line, value| {
                line.child(
                    div()
                        .min_w_0()
                        .max_w(relative(0.45))
                        .truncate()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .when(before, |v| v.opacity(0.7))
                        .child(value),
                )
            })
            .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, c| {
                if event.keystroke.modifiers != Modifiers::default() {
                    return;
                }
                let next = match event.keystroke.key.as_str() {
                    "up" => at.checked_sub(1),
                    "down" => Some(at + 1),
                    "home" => Some(0),
                    "end" => order.len().checked_sub(1),
                    "right" | "left" if loop_row || table => {
                        if let Some(id) = order.get(at) {
                            let open = event.keystroke.key == "right";
                            s.choose_data(id, w, c);
                            if loop_row {
                                s.fold_data_row(id, open, c);
                            } else {
                                s.show_detail(open, w, c);
                            }
                        }
                        c.stop_propagation();
                        return;
                    }
                    "f2" => {
                        s.start_data_name(order.get(at).cloned(), w, c);
                        c.stop_propagation();
                        return;
                    }
                    _ => return,
                };
                if let Some(next) = next.and_then(|next| order.get(next)) {
                    s.choose_data(next, w, c);
                }
                c.stop_propagation();
            }));
        let item = self.data_drag_source(item, variable, theme, cx);
        in_memory_run::pressed(item, cx, move |s, w, c| {
            s.choose_data(&click, w, c);
            if loop_row {
                s.fold_data_row(&click, !expanded, c);
                s.show_detail(false, w, c);
            } else {
                s.show_detail(!opened, w, c);
            }
        })
    }

    fn fold_data_row(&mut self, id: &Id, open: bool, cx: &mut Context<Self>) {
        if let (Some(page), Some(draft)) = (&mut self.data.0, self.document.editable()) {
            page.visible.get_mut().take();
            page.folds
                .insert(id.clone(), (draft.selected.clone(), open));
            cx.notify();
        }
    }

    /// Below the chosen name: what the last run put in it, its columns, the
    /// steps around it, and what can be done with it.
    fn data_detail(
        &self,
        page: &Page,
        draft: &Draft,
        all: &HashMap<&Id, Uses<'_>>,
        variable: &Variable,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let parts = Parts::new(theme, Density::Compact);
        let words = if page
            .saved
            .as_ref()
            .is_some_and(|field| field.is_of(&variable.id) && field.pending(cx))
        {
            format!(
                "{}, {}",
                type_words(self.data_kind(variable), locale),
                say(locale, "unsaved changes", "chưa lưu thay đổi")
            )
        } else {
            self.data_words(page, variable)
        };
        let note = self.about_the_last_run(&variable.id);
        let count = self
            .data_rows(&variable.id)
            .map(|n| results::row_words(n, locale));
        let last_scalar = matches!(
            self.data_kind(variable),
            Scalar::Boolean | Scalar::Date | Scalar::Integer | Scalar::Text
        )
        .then(|| self.data_last_value(&variable.id))
        .flatten();
        let current = (self.data_run() != DataRun::Current)
            .then(|| self.data_saved(variable))
            .flatten();
        let scalar = current.clone().or_else(|| last_scalar.clone());
        let writes = self.data_rename(page, &variable.id, theme, cx);
        let rows = page.kept.then(|| {
            let masked = page.look.names.iter().any(|name| sensitive(name));
            let id = variable.id.clone();
            let words = say(locale, "See rows", "Xem các hàng");
            let rows = parts
                .button("data-rows", Button::Quiet, words, None)
                .debug_selector(|| "data-rows".into())
                .flex_none()
                .track_focus(&page.see_rows);
            in_memory_run::pressed(rows, cx, move |s, w, c| {
                if masked {
                    s.open_data_overview(w, c)
                } else {
                    s.open_rows_of_data(&id, w, c)
                }
            })
        });
        div()
            .id("data-detail")
            .debug_selector(|| "data-detail".into())
            .role(Role::Group)
            .aria_label(variable.name.clone())
            .flex()
            .flex_none()
            .flex_col()
            .gap_1()
            .min_w_0()
            .pl(px(INDENT))
            .pr_1()
            .pb_3()
            .children(writes)
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_1()
                    .when_some(scalar.clone(), |row, value| {
                        row.child(
                            div()
                                .id("data-value")
                                .debug_selector(|| "data-value".into())
                                .role(Role::Label)
                                .aria_label(value.clone())
                                .min_w_0()
                                .max_w_full()
                                .truncate()
                                .text_size(px(metrics::HEADING))
                                .line_height(px(24.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(value),
                        )
                    })
                    .child(
                        div()
                            .id("data-words")
                            .debug_selector(|| "data-words".into())
                            .role(Role::Label)
                            .aria_label(words.clone())
                            .flex_1()
                            .min_w_0()
                            .py(px(8.))
                            .whitespace_normal()
                            .text_size(px(metrics::CAPTION))
                            .line_height(px(metrics::CAPTION_LINE))
                            .text_color(rgb(theme.muted))
                            .when_some(count.clone(), |v, count| {
                                v.min_w(px(86.))
                                    .text_size(px(metrics::HEADING))
                                    .line_height(px(24.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme.ink))
                                    .child(count)
                            })
                            .when(count.is_none(), |v| v.child(words)),
                    )
                    .children(rows),
            )
            .when(
                scalar.is_some()
                    || (!note.is_empty()
                        && matches!(self.data_kind(variable), Scalar::DataTable | Scalar::Record)),
                |group| {
                    let status = match (&current, &last_scalar) {
                        (Some(_), Some(old)) => format!(
                            "{}{} · {old}",
                            say(locale, "Last value", "Giá trị gần nhất"),
                            note
                        ),
                        (Some(_), None) => say(locale, "Saved value", "Giá trị lưu sẵn").into(),
                        _ => format!("{}{}", say(locale, "Last run", "Lượt chạy vừa rồi"), note),
                    };
                    group.child(
                        div()
                            .flex()
                            .items_start()
                            .gap_1()
                            .when(current.is_some() && last_scalar.is_some(), |line| {
                                line.child(
                                    div()
                                        .debug_selector(|| "data-last-clock".into())
                                        .flex_none()
                                        .child(Icon::Clock.glyph(theme.muted).size(px(12.))),
                                )
                            })
                            .child(
                                parts
                                    .caption(status.clone())
                                    .id("data-run-status")
                                    .role(Role::Label)
                                    .aria_label(status)
                                    .min_w_0()
                                    .whitespace_normal(),
                            ),
                    )
                },
            )
            .children(self.saved_value_view(page, variable, theme, cx))
            .children(self.use_data_menu(page, variable, theme, cx))
            .child(self.data_around(draft, all, variable, theme, cx))
            .when(scalar.is_none(), |group| {
                group.children(self.data_body(page, variable, theme, cx))
            })
            .children(
                self.delete_port_button(page, variable, theme, cx)
                    .map(|delete| div().flex().pt_2().ml(px(-8.)).child(delete)),
            )
    }

    /// "1,284 rows, 5 columns, from the last run".
    fn data_words(&self, page: &Page, variable: &Variable) -> String {
        let locale = self.locale;
        if let Some(rows) = self.data_rows(&variable.id) {
            let from = say(locale, "from the last run", "từ lượt chạy vừa rồi");
            let from = format!("{from}{}", self.about_the_last_run(&variable.id));
            let columns = self.data_width(&variable.id, page.look.names.len());
            let count = locale.quantity(columns);
            let columns = match (locale, columns) {
                (_, 0) => String::new(),
                (Locale::En, 1) => "1 column, ".into(),
                (Locale::En, _) => format!("{count} columns, "),
                (Locale::Vi, _) => format!("{count} cột, "),
            };
            return format!("{}, {columns}{from}", results::row_words(rows, locale));
        }
        let kind = type_words(self.data_kind(variable), locale);
        let draft = self.document.editable();
        let words = match draft.map(|draft| {
            let uses = uses(draft.document());
            super::part(draft.document(), &uses, variable)
        }) {
            Some(Part::Config) => {
                let saved = say(locale, "saved default", "giá trị mặc định lưu sẵn");
                format!("{kind}, {saved}")
            }
            Some(Part::Asked) if lensweft_editor::SavedValue::TYPES.contains(&variable.ty) => {
                let default = say(locale, "no saved default", "chưa lưu giá trị mặc định");
                format!("{kind}, {default}")
            }
            _ => kind.into(),
        };
        if variable.scope == Scope::Input && self.last_run().is_none() {
            format!(
                "{words} · {}",
                say(locale, "No run yet.", "Chưa có lượt chạy.")
            )
        } else {
            words
        }
    }

    /// What to know about the run that this is from.
    pub(super) fn about_the_last_run(&self, id: &Id) -> String {
        let locale = self.locale;
        let mut words = String::new();
        words += match self.result_round(id) {
            Some(results::Round::Last) => say(
                locale,
                ", the last round of its loop only",
                ", chỉ vòng cuối của vòng lặp",
            ),
            Some(results::Round::Earlier) => say(
                locale,
                ", from an earlier round of its loop",
                ", từ một vòng trước của vòng lặp",
            ),
            None => "",
        };
        if let Some((report, _)) = self.last_run() {
            if report.terminal != Terminal::Succeeded {
                words += say(
                    locale,
                    ", which did not finish",
                    ", lượt đó chưa chạy đến cuối",
                );
            } else if report.caught.iter().any(|caught| caught.gave_up > 0) {
                words += say(
                    locale,
                    ", which went on after an error",
                    ", lượt đó đã chạy tiếp sau khi có lỗi",
                );
            }
        }
        if self.data_run() == DataRun::Unknown {
            words += say(
                locale,
                ", previous result, latest outcome unknown",
                ", kết quả trước, chưa rõ kết quả lượt mới nhất",
            );
        } else if self.data_run() == DataRun::Changed {
            words += say(
                locale,
                ", before your last change",
                ", trước lần sửa vừa rồi",
            );
        }
        words
    }

    /// How many columns the table has. Not all of them have to be kept.
    fn data_width(&self, id: &Id, kept: usize) -> usize {
        let whole = self.kept_table(id).filter(|(_, at)| at.is_none());
        let size = whole.and_then(|(report, _)| Some(results::current_table(&report, id)?.columns));
        size.unwrap_or(kept)
    }

    /// Only the first rows of a table that a later step went on with stay.
    fn data_is_whole(&self, id: &Id) -> bool {
        self.kept_table(id).is_some_and(|(_, at)| at.is_some())
    }

    /// The columns of a table, or the last value of anything else.
    fn data_body(
        &self,
        page: &Page,
        variable: &Variable,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let locale = self.locale;
        if page.kept {
            return Some(self.data_columns(page, theme, cx).into_any_element());
        }
        let plain = |id: &'static str, words: String| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::Label)
                .aria_label(words.clone())
                .py_1()
                .whitespace_normal()
                .child(words)
        };
        let quiet = |id, words: String| {
            Some(
                plain(id, words)
                    .text_size(px(metrics::CAPTION))
                    .line_height(px(metrics::CAPTION_LINE))
                    .text_color(rgb(theme.muted))
                    .into_any_element(),
            )
        };
        if self.hidden_data(&variable.id) {
            return quiet("data-hidden", hidden(locale));
        }
        if let Some((report, _)) = self.last_run()
            && let Some((_, Value::Record(fields))) =
                report.outputs.iter().find(|(id, _)| id == &variable.id)
        {
            return Some(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(fields.iter().map(|(name, value)| {
                        let text = preview_value(name, value, locale);
                        div()
                            .flex()
                            .gap_2()
                            .justify_between()
                            .child(div().flex_1().min_w_0().truncate().child(*name))
                            .child(
                                div()
                                    .max_w(relative(0.55))
                                    .truncate()
                                    .text_color(rgb(theme.muted))
                                    .child(text),
                            )
                    }))
                    .into_any_element(),
            );
        }
        if let Some(value) = self.data_last_value(&variable.id) {
            let from = say(locale, "In the last run", "Ở lượt chạy vừa rồi");
            let from = format!("{from}{}", self.about_the_last_run(&variable.id));
            return Some(
                div()
                    .child(heading(from, theme).pt_1())
                    .child(plain("data-value", value))
                    .into_any_element(),
            );
        }
        let ran = self.last_run().is_some();
        if variable.scope == Scope::Input && variable.ty != Scalar::DataTable && !ran {
            return None;
        }
        if variable.scope == Scope::Output
            && self.document.editable().is_some_and(|draft| {
                lensweft_editor::workflow::column_identity::definable_table(
                    draft.document(),
                    &variable.id,
                )
            })
        {
            let route = locale.label(predicate_picker::OUTPUT_COLUMNS_ROUTE);
            let words = match locale {
                Locale::En => format!("Set up columns for later steps in {route}."),
                Locale::Vi => format!("Thiết lập cột cho các bước sau tại {route}."),
            };
            return quiet("data-output-columns-route", words);
        }
        let words = match variable.ty {
            _ if ran => say(
                locale,
                "The last run did not keep what was in it. It may still have had a value.",
                "Lượt chạy vừa rồi không giữ lại giá trị này. Điều này không có nghĩa là giá trị trống.",
            ),
            Scalar::DataTable => say(
                locale,
                "Run the workflow to see its columns and rows.",
                "Hãy chạy quy trình để xem các cột và hàng.",
            ),
            _ => say(
                locale,
                "Run the workflow to see what is in it.",
                "Hãy chạy quy trình để xem giá trị.",
            ),
        };
        quiet("data-not-yet", words.into())
    }

    /// The names of the columns, each with how it reads and what is wrong in it.
    fn data_columns(&self, page: &Page, theme: Theme, cx: &Context<Self>) -> Stateful<Div> {
        let locale = self.locale;
        let (listed, all) = (page.look.facts.len(), page.look.names.len());
        let shown = match page.every_column || page.column.is_some_and(|at| at >= FEW_COLUMNS) {
            true => listed,
            false => listed.min(FEW_COLUMNS),
        };
        let more = (shown < listed).then(|| {
            let count = locale.quantity(listed);
            let words = match locale {
                Locale::En => format!("Show all {count} columns"),
                Locale::Vi => format!("Hiện cả {count} cột"),
            };
            let more = Parts::new(theme, Density::Compact)
                .button("data-more-columns", Button::Quiet, words, None)
                .debug_selector(|| "data-more-columns".into())
                .flex_none()
                .ml(px(-8.))
                .track_focus(&page.more_columns);
            let more = in_memory_run::pressed(more, cx, |s, w, c| {
                if let Some(page) = &mut s.data.0 {
                    page.every_column = true;
                    if let Some(next) = page.columns.get(FEW_COLUMNS) {
                        w.focus(next, c);
                    }
                    c.notify();
                }
            });
            div().flex().child(more)
        });
        // The run keeps the first columns of a table that a later step used.
        let width = { page.chosen.as_ref() }.map_or(all, |id| self.data_width(id, all));
        let left_out = (width > all).then(|| match locale {
            Locale::En => format!(
                "The run kept the first {} of {} columns.",
                locale.quantity(all),
                locale.quantity(width)
            ),
            Locale::Vi => format!(
                "Lượt chạy giữ lại {} cột đầu trong {} cột.",
                locale.quantity(all),
                locale.quantity(width)
            ),
        });
        let few = (shown == listed && listed < all).then(|| match locale {
            Locale::En => format!(
                "The first {} of {} columns. The rows have all of them.",
                locale.quantity(listed),
                locale.quantity(all)
            ),
            Locale::Vi => format!(
                "{} cột đầu trong {} cột. Các hàng có đủ.",
                locale.quantity(listed),
                locale.quantity(all)
            ),
        });
        let samples = page
            .chosen
            .as_ref()
            .map(|id| self.first_data_row(id, shown))
            .unwrap_or_default();
        let title = match (locale, width) {
            (Locale::En, 1) => "1 column".to_owned(),
            (Locale::En, _) => format!("{} columns", locale.quantity(width)),
            (Locale::Vi, _) => format!("{} cột", locale.quantity(width)),
        };
        div()
            .id("data-column-list")
            .debug_selector(|| "data-column-list".into())
            .role(Role::List)
            .aria_label(say(locale, "Columns", "Cột"))
            .flex()
            .flex_col()
            .flex_none()
            .min_w_0()
            .child(heading(title, theme).pt_2().pb_1())
            .children(
                (0..shown).map(|at| self.data_column(page, at, shown, samples.get(at), theme, cx)),
            )
            .children(more)
            .children(few.or(left_out).map(|words| {
                Parts::new(theme, Density::Compact)
                    .caption(words.clone())
                    .id("data-few")
                    .debug_selector(|| "data-few".into())
                    .role(Role::Label)
                    .aria_label(words)
                    .py_1()
                    .whitespace_normal()
            }))
    }

    /// What the last run put in a value, or what was answered for it.
    pub(super) fn data_last_value(&self, id: &Id) -> Option<String> {
        if let Some(answer) = self.last_answer(id) {
            if self.hidden_data(id) {
                return Some(hidden(self.locale));
            }
            return Some(preview_text(answer, self.locale));
        }
        let (report, _) = self.last_run()?;
        let (_, value) = report.outputs.iter().find(|(output, _)| output == id)?;
        if self.hidden_data(id) {
            return Some(hidden(self.locale));
        }
        Some(preview_value("", value, self.locale))
    }

    fn data_column(
        &self,
        page: &Page,
        at: usize,
        shown: usize,
        sample: Option<&Sample>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = self.locale;
        let look = &page.look;
        let on = page.column == Some(at);
        let name = match look.names[at].as_str() {
            "" => say(locale, "Without a name", "Không có tên").to_owned(),
            name => name.to_owned(),
        };
        let facts = look.facts[at].as_ref();
        // Only the first rows are there of a table that a later step went on
        // with, and nothing is counted in those.
        let whole = { page.chosen.as_ref() }.is_some_and(|id| self.data_is_whole(id));
        let words = match facts {
            Some(facts) => {
                let [first, second] = facts.holds(locale);
                let all = [
                    facts.reading.words(locale).into(),
                    facts.filled(locale),
                    first,
                    second,
                ];
                let all = all.into_iter().filter(|words| !words.is_empty());
                all.collect::<Vec<_>>().join(", ")
            }
            None if sensitive(&name) => hidden(locale),
            None if !whole => String::new(),
            None if at < look.done => say(locale, "It cannot be counted", "Không đếm được").into(),
            None => say(locale, "Counting…", "Đang đếm…").into(),
        };
        // What is wrong in it comes before what it is.
        let (short, wrong) = match facts {
            Some(facts) if facts.unfit > 0 => (
                format!(
                    "{} {}",
                    locale.quantity(facts.unfit),
                    facts.reading.unfit(locale)
                ),
                true,
            ),
            Some(facts) if facts.empty > 0 => (
                format!(
                    "{} {}",
                    locale.quantity(facts.empty),
                    say(locale, "empty", "ô trống")
                ),
                false,
            ),
            Some(facts) => (facts.reading.words(locale).into(), false),
            None => (words.clone(), false),
        };
        let stop = on || (page.column.is_none() && at == 0);
        let said = match words.is_empty() {
            true => name.clone(),
            false => format!("{name}. {words}"),
        };
        let cell = sample
            .and_then(|s| s.value.as_ref())
            .filter(|v| !wrong && !v.is_empty());
        let short = cell.cloned().unwrap_or(short);
        let row = button_base(theme, ("data-column", at))
            .debug_selector(move || format!("data-column-{at}"))
            .role(Role::ListItem)
            .tooltip(rail::status_tip(theme, &said))
            .aria_label(said)
            .aria_selected(on)
            .aria_expanded(on && facts.is_some())
            .track_focus(&page.columns[at].clone().tab_stop(stop))
            .hover(move |row| row.bg(rgb(if on { theme.selection } else { theme.hover })))
            .when(on, |row| row.bg(rgb(theme.selection)))
            .when_some(sample, |v, sample| {
                let (icon, family) = type_tile(sample.ty);
                v.child(icon.glyph(theme.tone(family).ink).size(px(15.)))
            })
            .h(px(28.))
            .w_full()
            .flex_none()
            .px(px(8.))
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(on, |name| name.font_weight(FontWeight::SEMIBOLD))
                    .child(name.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .max_w(relative(0.6))
                    .when(cell.is_some(), |v| {
                        v.w(px(80.)).max_w(relative(0.48)).text_right()
                    })
                    .truncate()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(if wrong { theme.danger } else { theme.muted }))
                    .child(short),
            )
            .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, c| {
                if event.keystroke.modifiers != Modifiers::default() {
                    return;
                }
                let next = match event.keystroke.key.as_str() {
                    "up" => at.checked_sub(1),
                    "down" => Some(at + 1),
                    "home" => Some(0),
                    "end" => shown.checked_sub(1),
                    _ => return,
                };
                if let Some(next) = next.filter(|next| *next < shown) {
                    s.choose_column(Some(next), w, c);
                }
                c.stop_propagation();
            }));
        let row = in_memory_run::pressed(row, cx, move |s, w, c| {
            s.choose_column((!on).then_some(at), w, c);
        });
        let at = on.then(|| Rc::clone(&page.column_at));
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .min_w_0()
            .ml(px(-8.))
            .children(at.map(|at| {
                let measure = canvas(move |now, _, _| at.set(Some(now)), |_, (), _, _| {});
                measure.absolute().inset_0()
            }))
            .child(row)
            .children(
                facts
                    .filter(|_| on)
                    .map(|facts| self.data_chosen_column(&name, facts, theme)),
            )
    }

    /// The step that fills the chosen one and the steps that use it.
    fn data_around(
        &self,
        draft: &Draft,
        all: &HashMap<&Id, Uses<'_>>,
        variable: &Variable,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = self.locale;
        let uses = all.get(&variable.id);
        let mut around = div().flex().flex_col().min_w_0();
        let mut parts = [
            (
                say(locale, "Made by", "Tạo bởi"),
                uses.map(|uses| &uses.writers),
                "data-from",
            ),
            (
                say(locale, "Used by", "Dùng bởi"),
                uses.map(|uses| &uses.readers),
                "data-by",
            ),
        ];
        if variable.scope == Scope::Input {
            parts.swap(0, 1);
        }
        for (words, steps, id) in parts {
            let steps = steps.map(Vec::as_slice).unwrap_or_default();
            if steps.is_empty() {
                let none = match (id, part(draft.document(), all, variable)) {
                    ("data-from", Part::Config) => {
                        say(locale, "The value saved here.", "Giá trị lưu ở đây.")
                    }
                    ("data-from", Part::Asked) => super::ports::input_source(variable.ty, locale),
                    ("data-from", _) => say(locale, "No step fills it.", "Chưa có bước nào điền."),
                    _ => say(locale, "No step uses it.", "Chưa có bước nào dùng."),
                };
                around = around.child(
                    div()
                        .id(id)
                        .role(Role::Label)
                        .aria_label(none)
                        .whitespace_normal()
                        .text_color(rgb(theme.muted))
                        .child(none),
                );
            }
            for (place, node) in steps.iter().enumerate() {
                around = around.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .w(px(62.))
                                .flex_none()
                                .whitespace_nowrap()
                                .text_size(px(metrics::CAPTION))
                                .text_color(rgb(theme.muted))
                                .child(words),
                        )
                        .child(div().min_w_0().flex_1().child(self.data_step(
                            (id, place),
                            draft,
                            node,
                            theme,
                            cx,
                        ))),
                );
            }
        }
        around
    }

    fn data_step(
        &self,
        (part, at): (&'static str, usize),
        draft: &Draft,
        node: &Node,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let name = draft.localized_title(node, locale).to_owned();
        let number = Self::step_number(draft, node.id()).unwrap_or_default();
        let caption = match locale {
            Locale::En => format!("Step {number}"),
            Locale::Vi => format!("Bước {number}"),
        };
        // The same picture as on the flowchart.
        let tile = node_icon(node)
            .glyph(theme.tone(node_family(node)).ink)
            .flex_none();
        let go = say(locale, "Show the step", "Hiện bước này");
        let step = node.id().clone();
        let row = button_base(theme, (part, at))
            .debug_selector(move || format!("{part}-{at}"))
            .aria_label(format!("{go}: {name}, {caption}"))
            .h_auto()
            .min_h(px(ITEM))
            .w_full()
            .flex_none()
            .px_1()
            .ml(px(-4.))
            .gap_1()
            .hover(move |row| row.bg(rgb(theme.hover)))
            .child(tile)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_normal()
                    .text_color(rgb(theme.accent))
                    .child(name),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(format!("#{number}")),
            );
        in_memory_run::pressed(row, cx, move |s, w, c| s.show_run_step(&step, w, c))
    }

    /// What is in one column, below its name.
    fn data_chosen_column(&self, name: &str, facts: &Facts, theme: Theme) -> Stateful<Div> {
        let locale = self.locale;
        let parts = Parts::new(theme, Density::Compact);
        let pair = |left: AnyElement, right: String| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_h(px(24.))
                .child(div().flex_1().min_w_0().truncate().child(left))
                .child(div().flex_none().text_color(rgb(theme.muted)).child(right))
        };
        let bars = facts.bars.zip(facts.range.as_ref()).map(|(bars, range)| {
            let most = bars.iter().copied().max().unwrap_or(1).max(1);
            let words = match locale {
                Locale::En => format!("How the values lie between {} and {}", range[0], range[2]),
                Locale::Vi => format!("Các giá trị nằm từ {} đến {}", range[0], range[2]),
            };
            div()
                .id("data-bars")
                .debug_selector(|| "data-bars".into())
                .role(Role::Image)
                .aria_label(words)
                .flex()
                .flex_col()
                .gap_1()
                .pt_2()
                .child(
                    div()
                        .flex()
                        .items_end()
                        .h(px(64.))
                        .gap(px(2.))
                        .border_b_1()
                        .border_color(rgb(theme.border))
                        .children(bars.into_iter().map(|count| {
                            let part = count as f32 / most as f32;
                            div()
                                .flex_1()
                                .h(relative(part))
                                .when(count > 0, |bar| bar.min_h(px(2.)))
                                .rounded_t(px(2.))
                                .bg(rgb(theme.tone(Family::Table).ink))
                        })),
                )
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(range[0].clone())
                        .child(range[2].clone()),
                )
        });
        let row = |row: usize| match locale {
            Locale::En => format!("Row {}", locale.quantity(row + 1)),
            Locale::Vi => format!("Hàng {}", locale.quantity(row + 1)),
        };
        let unfit = facts.unfit_cells.iter().map(|(at, cell)| {
            let cell = div()
                .px(px(5.))
                .rounded(px(metrics::SPACE_4))
                .bg(rgb(theme.tone(Family::File).fill))
                .max_w_full()
                .truncate()
                .child(cell.clone());
            pair(div().flex().child(cell).into_any_element(), row(*at))
        });
        let unfit: Vec<_> = unfit.collect();
        let common = facts.common.iter().filter(|(_, times)| *times > 1);
        let common = common.map(|(cell, times)| {
            let cell = div().truncate().child(cell.clone()).into_any_element();
            pair(cell, locale.quantity(*times))
        });
        let common: Vec<_> = common.collect();
        let not = match facts.reading {
            Reading::Date => say(locale, "Not a date", "Không phải ngày"),
            _ => say(locale, "Not a number", "Không phải số"),
        };
        let [first, second] = facts.holds(locale);
        div()
            .id("data-column-detail")
            .debug_selector(|| "data-column-detail".into())
            .role(Role::Group)
            .aria_label(name.to_owned())
            .flex()
            .flex_col()
            .px(px(8.))
            .pt_1()
            .pb_3()
            .min_w_0()
            .child(parts.caption(format!(
                "{}, {}",
                facts.reading.words(locale),
                facts.filled(locale).to_lowercase()
            )))
            .children(bars)
            .when(facts.bars.is_none(), |detail| {
                detail
                    .child(div().pt_2().whitespace_normal().child(first))
                    .child(parts.caption(second))
            })
            .when(!unfit.is_empty(), |detail| {
                detail.child(heading(not, theme).pt_3()).children(unfit)
            })
            .when(!common.is_empty(), |detail| {
                let words = say(locale, "Most common", "Hay gặp nhất");
                detail.child(heading(words, theme).pt_3()).children(common)
            })
            .child(
                div()
                    .pt_3()
                    .whitespace_normal()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(say(
                        locale,
                        "Read this way only to count it. The file does not change.",
                        "Chỉ đọc theo cách này để đếm. Tệp không đổi.",
                    )),
            )
    }
}

pub(super) fn heading(words: impl Into<SharedString>, theme: Theme) -> Stateful<Div> {
    let words = words.into();
    div()
        .id(words.clone())
        .role(Role::Heading)
        .aria_level(3)
        .aria_label(words.clone())
        .text_size(px(metrics::CAPTION))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme.muted))
        .child(words)
}
