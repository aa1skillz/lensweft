//! How the page Data looks: the list, the chosen table or value, and what is in
//! the chosen column with the steps around it.
use super::*;
use crate::style::Family;
use crate::ui::parts::{Button, Density, Parts};
use gpui::{Modifiers, relative};

const LIST: f32 = 248.;
const COMPACT_LIST: f32 = 240.;
/// A row of the list has its name and its caption beside each other, and the
/// search has the buttons beside it.
const BROAD_LIST: f32 = 400.;
/// How much of the page the list may take from the chosen one below it.
const LIST_SHARE: f32 = 0.5;
/// The name of the chosen one has all that can be done with it beside it.
const BROAD_TITLE: f32 = 460.;
/// Use compact heading and picker sizing in narrow New value forms.
const COMPACT_NAME_FORM: f32 = 360.;
const SIDE: f32 = 300.;
/// All three parts stand beside each other from here on.
const WIDE: f32 = 1000.;
const ITEM: f32 = metrics::BUTTON;
pub(super) const COLUMN: f32 = 52.;
/// How wide the bar of a column stands, with its heading above it.
const FILLED: f32 = 130.;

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
    match ty {
        Scalar::DataTable => (Icon::Table, Family::Table),
        Scalar::FilePath | Scalar::FolderPath => (Icon::File, Family::File),
        Scalar::Date => (Icon::Calendar, Family::Neutral),
        Scalar::Integer => (Icon::Hash, Family::Number),
        Scalar::Boolean => (Icon::Branch, Family::Logic),
        Scalar::List => (Icon::List, Family::Logic),
        Scalar::Json | Scalar::Record => (Icon::Json, Family::Text),
        _ => (Icon::FormatText, Family::Text),
    }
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

/// How much of the column is filled in, with the cells that do not fit at its
/// end. The words beside it say the same.
fn filled_bar(facts: &Facts, theme: Theme) -> Div {
    let part = |count: usize| count as f32 / facts.rows.max(1) as f32;
    let fit = facts.rows - facts.empty - facts.unfit;
    let piece = |count: usize, tone: u32| {
        (count > 0).then(|| {
            div()
                .h_full()
                .w(relative(part(count)))
                // One bad cell among many thousands can still be seen.
                .min_w(px(2.))
                .bg(rgb(tone))
        })
    };
    div()
        .flex()
        .w_full()
        .max_w(px(120.))
        .h(px(4.))
        .gap(px(1.))
        .rounded(px(metrics::SPACE_4))
        .overflow_hidden()
        .children(piece(fit, theme.wire(Family::Table)))
        .children(piece(facts.empty, theme.control_outline))
        .children(piece(facts.unfit, theme.danger))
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
        let narrow = page.narrow;
        let wide = width >= WIDE;
        // Too little for two columns with a table in one of them.
        let over = !narrow && width < super::BESIDE as f32;
        let root = || {
            div()
                .id("data-page")
                .debug_selector(|| "data-page".into())
                .role(Role::Group)
                .aria_label(locale.label(TITLE))
                .key_context("VariablesTab")
                .flex()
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
        let pane = |at: usize, id: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex()
                .flex_col()
                .min_h_0()
                .min_w_0()
                .overflow_y_scroll()
                .track_scroll(&page.scroll[at])
        };
        // Retain the stable selection for clearing the search, but only
        // render details for a row that is still in the filtered list.
        let all = found(draft, &page.find, cx);
        let shown = { all.iter() }
            .map(|(_, variable)| *variable)
            .find(|variable| Some(&variable.id) == page.chosen.as_ref());
        let detail = page.detail;
        let list_width = if narrow || over {
            width
        } else if wide {
            LIST + metrics::SPACE_16
        } else {
            LIST
        };
        let list = (!narrow || !detail || shown.is_none()).then(|| {
            div()
                .id("data-list-region")
                .flex()
                .flex_col()
                .flex_none()
                .min_h_0()
                .track_focus(&page.list_focus)
                .map(|list| match (narrow, over) {
                    (true, _) => list.w_full().h_full(),
                    (_, true) if shown.is_none() => list.w_full().h_full(),
                    (_, true) => list.w_full().max_h(relative(LIST_SHARE)).border_b_1(),
                    _ => list.w(px(list_width)).h_full().border_r_1(),
                })
                .when(!narrow, |list| {
                    list.bg(rgb(theme.panel)).border_color(rgb(theme.border))
                })
                .child(self.data_head(page, list_width, theme, cx))
                .child(self.data_list(page, draft, all, list_width, theme, cx))
        });
        let one = shown.filter(|_| !narrow || detail).map(|variable| {
            let around = self.data_around(page, draft, variable, theme, cx);
            let side = wide && around.is_some();
            let before = !side && page.rows.is_none() && page.saved.is_none();
            let (before, after) = if before {
                (around, None)
            } else {
                (None, around)
            };
            let room = match (narrow || over, side) {
                (true, _) => width,
                (_, false) => width - list_width,
                (_, true) => width - list_width - SIDE,
            };
            let main = pane(1, "data-main")
                .track_focus(&page.detail_focus)
                .flex_1()
                .child(self.data_title(page, variable, room, theme, cx))
                .children(self.saved_value_view(page, variable, theme, cx))
                .children(before)
                .child(self.data_body(page, variable, theme, cx))
                .when(!side, |main| main.children(after.map(|part| part.pb_4())));
            // Shown once: beside the table, or below it.
            let beside = side.then(|| {
                let around = self.data_around(page, draft, variable, theme, cx);
                pane(2, "data-side")
                    .flex_none()
                    .h_full()
                    .w(px(SIDE))
                    .border_l_1()
                    .border_color(rgb(theme.border))
                    .children(around)
            });
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .child(main)
                .children(beside)
        });
        Some(
            root()
                .when(over, Styled::flex_col)
                .children(list)
                .children(one),
        )
    }

    fn data_head(&self, page: &Page, width: f32, theme: Theme, cx: &Context<Self>) -> Div {
        let locale = self.locale;
        let parts = Parts::new(theme, Density::Compact);
        let new = parts
            .button(
                "data-new",
                Button::Secondary,
                say(locale, "New value", "Thêm giá trị"),
                Some(Icon::Plus),
            )
            .debug_selector(|| "data-new".into())
            .aria_description(say(
                locale,
                "Create a table or another workflow value",
                "Tạo bảng hoặc giá trị khác cho quy trình",
            ))
            .flex_none()
            .track_focus(&page.new);
        let new = in_memory_run::pressed(new, cx, |s, w, c| s.start_data_name(None, w, c));
        let compact = width < COMPACT_LIST;
        let broad = width >= BROAD_LIST;
        let manage = parts
            .button(
                "data-manage",
                if compact || broad {
                    Button::Icon
                } else {
                    Button::Quiet
                },
                say(locale, "Manage data…", "Quản lý dữ liệu…"),
                (compact || broad || width >= 300.).then_some(Icon::Settings),
            )
            .debug_selector(|| "data-manage".into())
            .flex_none()
            .track_focus(&page.manage)
            .text_color(rgb(theme.muted));
        div()
            .flex()
            .map(|head| match broad {
                true => head.items_center(),
                false => head.flex_col(),
            })
            .flex_none()
            .gap_2()
            .px_3()
            .pt_3()
            .pb_2()
            .when(!broad, |head| {
                head.border_b_1().border_color(rgb(theme.border))
            })
            .child(
                div()
                    .relative()
                    .min_w_0()
                    .when(broad, Styled::flex_1)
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
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .flex_none()
                    .gap_1()
                    .child(new)
                    .when(page.naming.is_none(), |actions| {
                        actions.child(in_memory_run::pressed(manage, cx, |s, w, c| {
                            if !s.saved_value_holds(w, c) {
                                s.open_variables(w, c);
                            }
                        }))
                    }),
            )
    }

    fn data_list(
        &self,
        page: &Page,
        draft: &Draft,
        all: Vec<super::Row<'_>>,
        width: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let broad = width >= BROAD_LIST;
        let open = page.shows_unused(cx);
        let order: Rc<[Id]> = { all.iter() }
            .filter(|(part, _)| open || *part != Part::Unused)
            .map(|(_, variable)| variable.id.clone())
            .collect();
        let mut list = div()
            .id("data-list")
            .debug_selector(|| "data-list".into())
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .overflow_y_scroll()
            .track_scroll(&page.scroll[0])
            .role(Role::List)
            .aria_label(say(
                locale,
                "Tables and data items in the workflow",
                "Bảng và mục dữ liệu của quy trình",
            ))
            // As high as what is in it, where another part follows below.
            .flex_initial()
            .px_2()
            .pb_3();
        let mut at = 0;
        for group in Part::ORDER {
            let count = { all[at..].iter() }
                .take_while(|(part, _)| *part == group)
                .count();
            let port = group.port();
            if count == 0 && port.is_none() {
                continue;
            }
            let words = match group {
                Part::Tables => say(locale, "Tables", "Bảng"),
                Part::Asked => say(locale, "Inputs", "Đầu vào"),
                Part::Config => say(locale, "Saved values", "Giá trị lưu sẵn"),
                Part::Variables => say(locale, "Other values", "Giá trị khác"),
                Part::Outputs => say(locale, "Outputs", "Đầu ra"),
                Part::Unused => say(locale, "Not used", "Không dùng đến"),
            };
            let quantity = Parts::new(theme, Density::Compact).caption(locale.quantity(count));
            // A search shows what it found, so there is nothing to close.
            let closes = group == Part::Unused && page.find.read(cx).value().trim().is_empty();
            let label = if closes {
                self.unused_button(page, words, count, open, theme, cx)
            } else {
                heading(words, theme)
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(quantity)
            };
            // The names are what one reads. A heading only parts them, and what
            // it can add is one small button at its end.
            let header = div()
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .gap_2()
                .min_h(px(metrics::ROW_COMPACT))
                .child(label)
                .children(
                    port.filter(|_| page.naming.is_none())
                        .map(|port| self.add_port_button(page, port, theme, cx)),
                );
            let section = div()
                .flex()
                .flex_none()
                .flex_col()
                .px_2()
                .pt_1()
                .child(header)
                .when_some(port, |section, port| {
                    let id = match port {
                        ports::Port::Input => "data-inputs-section",
                        ports::Port::Output => "data-outputs-section",
                    };
                    section.debug_selector(move || id.into())
                });
            list = list.child(section);
            let rows = if group == Part::Unused && !open {
                0
            } else {
                count
            };
            for (offset, (_, variable)) in all[at..at + rows].iter().enumerate() {
                let row = (at + offset, broad);
                list = list.child(self.data_item(page, variable, row, &order, theme, cx));
            }
            at += count;
        }
        if all.is_empty() {
            let words = match draft.document().variables().is_empty() {
                true => say(
                    locale,
                    "Nothing yet. A step that reads a file adds its table here.",
                    "Chưa có gì. Bước đọc tệp sẽ thêm bảng của nó vào đây.",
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
        list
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
            None => type_words(variable.ty, self.locale).into(),
        }
    }

    fn data_saved(&self, variable: &Variable) -> Option<String> {
        let value = self
            .document
            .editable()?
            .document()
            .saved_value(&variable.id)?;
        Some(saved::shown(value, self.locale))
    }

    fn data_rows(&self, id: &Id) -> Option<usize> {
        let (report, at) = self.kept_table(id)?;
        if let Some((_, Value::Table(table))) = at.and_then(|at| report.outputs.get(at)) {
            return Some(table.rows().len());
        }
        Some(results::current_table(&report, id)?.rows)
    }

    fn data_item(
        &self,
        page: &Page,
        variable: &Variable,
        (at, broad): (usize, bool),
        order: &Rc<[Id]>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = variable.id.clone();
        let on = page.chosen.as_ref() == Some(&id);
        // The one stop for Tab: the chosen one, or the first when it is hidden.
        let hidden = page.chosen.as_ref().is_none_or(|id| !order.contains(id));
        let stop = on || (hidden && at == 0);
        let caption = self.data_caption(variable);
        let shown = self.data_saved(variable);
        // The value is there to be seen. Read out is only that there is one.
        let read = match shown {
            Some(_) => format!(
                "{}, {caption}, {}",
                variable.name,
                say(self.locale, "saved in the workflow", "lưu trong quy trình")
            ),
            None => format!("{}, {caption}", variable.name),
        };
        // Keep the full type in the accessible name and the detail pane.
        let shown = match (shown, variable.ty, self.locale) {
            (Some(value), _, _) => value,
            (None, Scalar::List, Locale::Vi) => "DS văn bản".into(),
            _ => caption,
        };
        let (icon, family) = type_tile(variable.ty);
        let selector: SharedString = format!("data-item-{}", id.as_str()).into();
        let focus = page.items.iter().find(|(item, _)| *item == id);
        let focus = focus.map(|(_, focus)| focus.clone().tab_stop(stop));
        let (order, click) = (order.clone(), id.clone());
        let item = button_base(theme, selector.clone())
            .debug_selector(move || selector.to_string())
            .role(Role::ListItem)
            .tooltip(rail::status_tip(theme, &read))
            .aria_label(read)
            .aria_selected(on)
            .when_some(focus, |item, focus| item.track_focus(&focus))
            .hover(move |row| row.bg(rgb(if on { theme.selection } else { theme.hover })))
            .when(on, |row| row.bg(rgb(theme.selection)))
            .h_auto()
            .min_h(px(ITEM))
            .w_full()
            .flex_none()
            .px_2()
            .gap(px(10.))
            .child(icon.glyph(theme.tone(family).ink).flex_none())
            .py_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(broad, |words| words.flex().items_center().gap_3())
                    .child(
                        div()
                            .when(broad, |name| name.flex_1().min_w_0())
                            .whitespace_normal()
                            .when(on, |name| name.font_weight(FontWeight::SEMIBOLD))
                            .child(variable.name.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .when(broad, |shown| shown.flex_none().max_w(relative(0.5)))
                            .text_size(px(metrics::CAPTION))
                            .line_height(px(metrics::CAPTION_LINE))
                            .text_color(rgb(theme.muted))
                            .child(shown),
                    ),
            )
            .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, c| {
                if event.keystroke.modifiers != Modifiers::default() {
                    return;
                }
                let next = match event.keystroke.key.as_str() {
                    "up" => at.checked_sub(1),
                    "down" => Some(at + 1),
                    "home" => Some(0),
                    "end" => order.len().checked_sub(1),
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
        in_memory_run::pressed(item, cx, move |s, w, c| {
            s.choose_data(&click, w, c);
            s.show_detail(true, w, c);
        })
    }

    /// The name, what the last run put in it, and Columns or Rows.
    fn data_title(
        &self,
        page: &Page,
        variable: &Variable,
        room: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Div {
        let locale = self.locale;
        let narrow = page.narrow;
        let parts = Parts::new(theme, Density::Compact);
        let (icon, family) = type_tile(variable.ty);
        let words = if page
            .saved
            .as_ref()
            .is_some_and(|field| field.is_of(&variable.id) && field.pending(cx))
        {
            format!(
                "{}, {}",
                type_words(variable.ty, locale),
                say(locale, "unsaved changes", "chưa lưu thay đổi")
            )
        } else {
            self.data_words(page, variable)
        };
        // The columns have something to say only where the whole table is there.
        let table = page.rows.is_some() && self.data_is_whole(&variable.id);
        let back = narrow.then(|| {
            let words = say(locale, "All data", "Mọi dữ liệu");
            let back = parts
                .button("data-back", Button::Quiet, words, Some(Icon::Back))
                .debug_selector(|| "data-back".into())
                .flex_none()
                .self_start()
                .track_focus(&page.back);
            in_memory_run::pressed(back, cx, |s, w, c| s.show_detail(false, w, c))
        });
        let tab = |cells: bool, id: &'static str, words: &'static str| {
            let tab = parts
                .segment(id, words, page.cells == cells)
                .debug_selector(move || id.into())
                .flex_none()
                .track_focus(&page.tabs[usize::from(cells)]);
            in_memory_run::pressed(tab, cx, move |s, w, c| s.show_cells(cells, w, c))
        };
        let comes = (!narrow)
            .then(|| self.data_comes(variable, theme, cx))
            .flatten();
        let writes = self.data_rename(page, &variable.id, theme, cx);
        let editing = writes.is_some();
        let rename = (!editing).then(|| {
            let id = variable.id.clone();
            let words = say(locale, "Rename", "Đổi tên");
            let rename = parts
                .button("data-rename", Button::Icon, words, Some(Icon::Edit))
                .debug_selector(|| "data-rename".into())
                .flex_none()
                .track_focus(&page.rename);
            in_memory_run::pressed(rename, cx, move |s, w, c| {
                s.start_data_name(Some(id.clone()), w, c);
            })
        });
        let mut tabs = table.then(|| {
            parts
                .segments("data-tabs", say(locale, "Show", "Hiện"))
                .flex_none()
                .child(tab(true, "data-rows", say(locale, "Rows", "Hàng")))
                .child(tab(false, "data-columns", say(locale, "Columns", "Cột")))
        });
        let broad = room >= BROAD_TITLE;
        let beside = tabs.take_if(|_| broad);
        // What can be done with the chosen one, at the end of its name.
        let tools = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .children(beside.map(|tabs| tabs.mr_1()))
            .children(rename)
            .children((!editing).then(|| self.selection_pin(theme, cx)).flatten());
        // To delete it says so in words, and not beside the name.
        let delete = self.delete_port_button(page, variable, theme, cx);
        let below = (tabs.is_some() || delete.is_some()).then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .children(tabs)
                .children(delete)
        });
        div()
            .flex()
            .flex_none()
            .flex_col()
            .gap_2()
            .px_4()
            .py(px(10.))
            .children(back)
            .children(comes)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(parts.tile(icon, family).flex_none())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(writes.unwrap_or_else(|| {
                                div().child(
                                    div()
                                        .id("data-title")
                                        .debug_selector(|| "data-title".into())
                                        .role(Role::Heading)
                                        .aria_level(2)
                                        .aria_label(variable.name.clone())
                                        .whitespace_normal()
                                        .text_size(px(metrics::TITLE))
                                        .line_height(px(metrics::TITLE_LINE))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(variable.name.clone()),
                                )
                            }))
                            .child(
                                div()
                                    .id("data-words")
                                    .debug_selector(|| "data-words".into())
                                    .role(Role::Label)
                                    .aria_label(words.clone())
                                    .whitespace_normal()
                                    .text_size(px(metrics::CAPTION))
                                    .text_color(rgb(theme.muted))
                                    .child(words),
                            ),
                    )
                    .child(tools),
            )
            .children(below)
    }

    /// "Orders · 1,284 rows → Keep overdue" before the name of a table that one step
    /// makes out of another one.
    fn data_comes(&self, variable: &Variable, theme: Theme, cx: &Context<Self>) -> Option<Div> {
        let locale = self.locale;
        let draft = self.document.editable()?;
        let all = uses(draft.document());
        let [step] = all.get(&variable.id)?.writers[..] else {
            return None;
        };
        let tables = draft.document().variables().iter().filter(|one| {
            one.ty == Scalar::DataTable
                && one.id != variable.id
                && (all.get(&one.id))
                    .is_some_and(|uses| uses.readers.iter().any(|node| node.id() == step.id()))
        });
        let tables: Vec<_> = tables.collect();
        if tables.is_empty() || variable.ty != Scalar::DataTable {
            return None;
        }
        let link = |id: SharedString, says: String, words: String| {
            button_base(theme, id.clone())
                .debug_selector(move || id.to_string())
                .aria_label(says)
                .px_2()
                .max_w(px(200.))
                .min_w_0()
                .flex_initial()
                .rounded(px(metrics::CHIP_RADIUS))
                .bg(rgb(theme.panel))
                .hover(move |link| link.bg(rgb(theme.selection)))
                .text_size(px(metrics::CAPTION))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_ellipsis_middle()
                        .child(words),
                )
        };
        let title = draft.localized_title(step, locale).to_owned();
        let step = step.id().clone();
        let arrow = || Icon::Right.glyph(theme.muted).flex_none();
        let show = |words: &str| format!("{}: {words}", say(locale, "Show", "Hiện"));
        // A step that puts two tables together or compares them has both here.
        let sources = tables.iter().enumerate().map(|(at, table)| {
            let rows = self.data_rows(&table.id);
            let words = match rows.filter(|_| tables.len() == 1) {
                Some(rows) => format!("{} · {}", table.name, results::row_words(rows, locale)),
                None => table.name.clone(),
            };
            let id = match at {
                0 => "data-comes-table".into(),
                at => format!("data-comes-table-{at}").into(),
            };
            let from = table.id.clone();
            in_memory_run::pressed(link(id, show(&words), words), cx, move |s, w, c| {
                s.choose_data(&from, w, c);
            })
        });
        let sources: Vec<_> = sources.collect();
        let step = in_memory_run::pressed(
            link("data-comes-step".into(), show(&title), title),
            cx,
            move |s, w, c| s.show_run_step(&step, w, c),
        );
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .flex_wrap()
                .gap_1()
                .children(sources)
                .child(arrow())
                .child(step),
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
        let kind = type_words(variable.ty, locale);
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
    fn about_the_last_run(&self, id: &Id) -> String {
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
        if self.last_run_is_old() {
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

    /// How many rows are kept of a table that is not whole, and how many it had.
    fn data_rows_kept(&self, id: &Id) -> Option<(usize, usize)> {
        let (report, _) = self.kept_table(id)?;
        let table = results::current_table(&report, id)?;
        let kept = report.first_rows.get(&table.node, id)?;
        Some((kept.rows.len(), table.rows))
    }

    /// Only the first rows of a table that a later step went on with stay.
    fn data_is_whole(&self, id: &Id) -> bool {
        self.kept_table(id).is_some_and(|(_, at)| at.is_some())
    }

    fn data_body(
        &self,
        page: &Page,
        variable: &Variable,
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let locale = self.locale;
        let plain = |id: &'static str, words: String| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::Label)
                .aria_label(words.clone())
                .p_4()
                .whitespace_normal()
                .child(words)
        };
        let Some(rows) = &page.rows else {
            let last = self.data_last_value(&variable.id);
            return match last {
                Some(value) => div()
                    .child(
                        heading(
                            format!(
                                "{}{}",
                                say(locale, "In the last run", "Ở lượt chạy vừa rồi"),
                                self.about_the_last_run(&variable.id)
                            ),
                            theme,
                        )
                        .px_4()
                        .pt_4(),
                    )
                    .child(plain("data-value", value).pt_1())
                    .into_any_element(),
                None if variable.scope == Scope::Input
                    && variable.ty != Scalar::DataTable
                    && self.last_run().is_none() =>
                {
                    div().into_any_element()
                }
                None if variable.scope == Scope::Output
                    && self.document.editable().is_some_and(|draft| {
                        lensweft_editor::workflow::column_identity::definable_table(
                            draft.document(),
                            &variable.id,
                        )
                    }) =>
                {
                    let route = locale.label(predicate_picker::OUTPUT_COLUMNS_ROUTE);
                    let words = match locale {
                        Locale::En => format!("Set up columns for later steps in {route}."),
                        Locale::Vi => format!("Thiết lập cột cho các bước sau tại {route}."),
                    };
                    plain("data-output-columns-route", words)
                        .text_color(rgb(theme.muted))
                        .into_any_element()
                }
                None => {
                    let words = match variable.ty {
                        _ if self.last_run().is_some() => say(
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
                    plain("data-not-yet", words.into())
                        .text_color(rgb(theme.muted))
                        .into_any_element()
                }
            };
        };
        let whole = self.data_is_whole(&variable.id);
        let as_rows = page.cells || !whole;
        let (kept, all) = (page.look.names.len(), page.look.facts.len());
        let count = |count: usize| locale.quantity(count);
        let width = self.data_width(&variable.id, kept);
        let few = match (whole, all < kept) {
            (true, true) if !as_rows => Some(match locale {
                Locale::En => format!(
                    "The first {} of {} columns. Rows has all of them.",
                    count(all),
                    count(kept)
                ),
                Locale::Vi => format!(
                    "{} cột đầu trong {} cột. Phần Hàng có đủ.",
                    count(all),
                    count(kept)
                ),
            }),
            (true, _) => None,
            (false, _) => {
                let rows = self.data_rows_kept(&variable.id);
                let rows = rows.filter(|(kept, all)| kept < all);
                let rows = rows.map(|(kept, all)| results::first_rows_words(kept, all, locale));
                let columns = (kept < width).then(|| match locale {
                    Locale::En => format!("First {} of {} columns", count(kept), count(width)),
                    Locale::Vi => format!("{} cột đầu trong {} cột", count(kept), count(width)),
                });
                let words: Vec<_> = rows.into_iter().chain(columns).collect();
                (!words.is_empty()).then(|| words.join(" · "))
            }
        };
        let few = few.map(|words| {
            plain("data-few", words)
                .flex_none()
                .py_2()
                .text_size(px(metrics::CAPTION))
                .text_color(rgb(theme.muted))
        });
        if as_rows {
            // A short table is as high as its rows, and no empty frame below.
            let count = { self.data_rows_kept(&variable.id) }.map(|(kept, _)| kept);
            let count = count.or_else(|| self.data_rows(&variable.id));
            let high = count.filter(|count| *count <= 40).map(|count| {
                let head = if few.is_some() { 2 } else { 1 };
                px((count + head) as f32 * metrics::ROW_COMPACT + 36.)
            });
            return div()
                .flex()
                .flex_col()
                .map(|body| match high {
                    Some(high) => body.flex_initial().h(high),
                    None => body.flex_1(),
                })
                .min_h(px(metrics::ROW_COMPACT * 5.))
                .px_3()
                .pb_3()
                .children(few)
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(rows.view(&variable.name, cx)),
                )
                .into_any_element();
        }
        div()
            .id("data-column-list")
            .debug_selector(|| "data-column-list".into())
            .role(Role::List)
            .aria_label(say(locale, "Columns", "Cột"))
            .flex()
            .flex_col()
            .flex_none()
            .children(few)
            .child(column_heads(locale, theme))
            .children((0..all).map(|at| self.data_column(page, at, theme, cx)))
            .into_any_element()
    }

    /// What the last run put in a value, or what was answered for it.
    pub(super) fn data_last_value(&self, id: &Id) -> Option<String> {
        if let Some(answer) = self.last_answer(id) {
            let answer = Value::Text(answer.to_owned());
            return Some(results::shown_text(&answer, self.locale));
        }
        let (report, _) = self.last_run()?;
        let (_, value) = report.outputs.iter().find(|(output, _)| output == id)?;
        Some(results::shown_text(value, self.locale))
    }

    fn data_column(
        &self,
        page: &Page,
        at: usize,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let look = &page.look;
        let on = page.column == Some(at);
        let name = match look.names[at].as_str() {
            "" => say(locale, "Without a name", "Không có tên").to_owned(),
            name => name.to_owned(),
        };
        let facts = look.facts[at].as_ref();
        let counting = match at < look.done {
            true => say(locale, "It cannot be counted", "Không đếm được"),
            false => say(locale, "Counting…", "Đang đếm…"),
        };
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
            None => counting.into(),
        };
        let stop = on || (page.column.is_none() && at == 0);
        let last = look.facts.len();
        let line = |words: String, muted: bool| {
            div()
                .truncate()
                .when(muted, |line| {
                    line.text_size(px(metrics::CAPTION))
                        .line_height(px(metrics::CAPTION_LINE))
                        .text_color(rgb(theme.muted))
                })
                .child(words)
        };
        let row = button_base(theme, ("data-column", at))
            .debug_selector(move || format!("data-column-{at}"))
            .role(Role::ListItem)
            .aria_label(format!("{name}. {words}"))
            .aria_selected(on)
            .track_focus(&page.columns[at].clone().tab_stop(stop))
            .hover(move |row| row.bg(rgb(if on { theme.selection } else { theme.hover })))
            .when(on, |row| row.bg(rgb(theme.selection)))
            .rounded_none()
            .border_0()
            .border_b_1()
            .border_color(rgb(theme.border))
            .h(px(COLUMN))
            .w_full()
            .flex_none()
            .px_4()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(line(name, false).font_weight(FontWeight::SEMIBOLD))
                    .children(facts.map(|facts| line(facts.reading.words(locale).into(), true))),
            )
            .children(facts.map(|facts| {
                div()
                    .flex()
                    .flex_col()
                    .w(px(FILLED))
                    .flex_none()
                    .gap(px(4.))
                    .child(filled_bar(facts, theme))
                    .child(line(facts.filled(locale), true))
            }))
            .children(facts.map(|facts| {
                let [first, second] = facts.holds(locale);
                div()
                    .flex_1()
                    .min_w_0()
                    .child(line(first, false))
                    .child(line(second, true))
            }))
            .when(facts.is_none(), |row| {
                row.child(line(counting.into(), true).flex_1())
            })
            .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, c| {
                if event.keystroke.modifiers != Modifiers::default() {
                    return;
                }
                let next = match event.keystroke.key.as_str() {
                    "up" => at.checked_sub(1),
                    "down" => Some(at + 1),
                    "home" => Some(0),
                    "end" => last.checked_sub(1),
                    _ => return,
                };
                if let Some(next) = next.filter(|next| *next < last) {
                    s.choose_column(Some(next), w, c);
                }
                c.stop_propagation();
            }));
        in_memory_run::pressed(row, cx, move |s, w, c| {
            s.choose_column(Some(at), w, c);
        })
    }

    /// The chosen column, the step that fills the chosen one and the steps that
    /// use it.
    fn data_around(
        &self,
        page: &Page,
        draft: &Draft,
        variable: &Variable,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let locale = self.locale;
        let column = page.column.filter(|_| page.rows.is_some());
        let column = column.and_then(|at| {
            let facts = page.look.facts.get(at)?.as_ref()?;
            Some(self.data_chosen_column(page, &page.look.names[at], facts, theme, cx))
        });
        let all = uses(draft.document());
        let uses = all.get(&variable.id);
        let mut around = div()
            .flex()
            .flex_col()
            .gap_1()
            .px_4()
            .pt_1()
            .children(column);
        let mut parts = [
            (
                say(locale, "Comes from", "Đến từ"),
                uses.map(|uses| &uses.writers),
                "data-from",
            ),
            (
                say(locale, "Used by", "Được dùng bởi"),
                uses.map(|uses| &uses.readers),
                "data-by",
            ),
        ];
        if variable.scope == Scope::Input {
            parts.swap(0, 1);
        }
        for (words, steps, id) in parts {
            around = around.child(heading(words, theme).pt_3());
            let steps = steps.map(Vec::as_slice).unwrap_or_default();
            if steps.is_empty() {
                let none = match (id, part(draft.document(), &all, variable)) {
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
                around = around.child(self.data_step((id, place), draft, node, theme, cx));
            }
        }
        Some(around)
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
            .gap(px(10.))
            .hover(move |row| row.bg(rgb(theme.hover)))
            .child(tile)
            .child(
                div()
                    .flex_none()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(caption),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(name),
            )
            .child(Icon::Right.glyph(theme.muted).flex_none());
        in_memory_run::pressed(row, cx, move |s, w, c| s.show_run_step(&step, w, c))
    }

    fn data_chosen_column(
        &self,
        page: &Page,
        name: &str,
        facts: &Facts,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = self.locale;
        let parts = Parts::new(theme, Density::Compact);
        let close = parts
            .button(
                "data-column-close",
                Button::Icon,
                say(locale, "Close the column", "Đóng cột"),
                Some(Icon::Close),
            )
            .debug_selector(|| "data-column-close".into())
            .flex_none()
            .track_focus(&page.close);
        let close = in_memory_run::pressed(close, cx, |s, w, c| s.choose_column(None, w, c));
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
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(metrics::TITLE))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name.to_owned()),
                            )
                            .child(parts.caption(facts.reading.words(locale))),
                    )
                    .child(close),
            )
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
                detail
                    .child(heading(words, theme).pt_3())
                    .children(common)
            })
            .child(
                div()
                    .pt_3()
                    .whitespace_normal()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(say(
                        locale,
                        "This is how Studio reads the column to count it. It changes nothing in the file or the steps.",
                        "Đây là cách Studio đọc cột này để đếm. Tệp và các bước không đổi.",
                    )),
            )
    }
}

/// The names over the columns. Each row says them itself to a screen reader.
fn column_heads(locale: Locale, theme: Theme) -> Div {
    let head = |words: &'static str| div().truncate().child(words);
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_4()
        .px_4()
        .h(px(metrics::ROW_COMPACT))
        .bg(rgb(theme.panel))
        .border_b_1()
        .border_color(rgb(theme.border))
        .text_size(px(metrics::CAPTION))
        .font_weight(FontWeight::SEMIBOLD)
        .child(head(say(locale, "Column", "Cột")).flex_1().min_w_0())
        .child(
            head(say(locale, "Filled in", "Đã điền"))
                .w(px(FILLED))
                .flex_none(),
        )
        .child(
            head(say(locale, "What is in it", "Trong cột có gì"))
                .flex_1()
                .min_w_0(),
        )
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
