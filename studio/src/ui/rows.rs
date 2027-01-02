//! The rows of a finished table, for the eye only. Every place that shows rows
//! uses this one view. The table of the Kit draws only the cells in sight, so a
//! long or a wide table costs no more than a small one.
use super::KIT_SURFACE;
use crate::{
    catalog::{Locale, Msg},
    style::metrics,
};
use gpui::{prelude::*, *};
use gpui_component::{
    ActiveTheme, FocusableExt as _, Sizable,
    table::{Column, ColumnSort, DataTable as KitTable, TableDelegate, TableState},
};
use lensweft_runtime::{
    csv::DataTable,
    runtime_v1::{RunReport, Value},
};
use std::sync::Arc;

const NUMBER: f32 = 56.;
const NARROWEST: f32 = 80.;
const WIDEST: f32 = 260.;
/// The rows that say how wide a column has to be.
const MEASURED: usize = 40;
/// More of one cell does not fit on a line.
const SHOWN_TEXT: usize = 200;
/// More cells than this are not looked at for the line about spaces.
const LOOKED_AT: usize = 2_000_000;
/// More spaces in a row do not say more.
const MARKS: usize = 4;
const MARK: f32 = 7.;
/// The name of a column and the table that it is from.
const TWO_LINES: f32 = 46.;

/// Where the cells are. A large table is never copied for the screen.
#[derive(Clone)]
pub enum Cells {
    Table(Arc<DataTable>),
    /// The table at this place in the results of a run.
    Result(Arc<RunReport>, usize),
    /// A few short lines, such as the first rows of a step or a list.
    Few {
        names: Vec<String>,
        rows: Vec<Vec<String>>,
    },
}

impl Cells {
    fn table(&self) -> Option<&DataTable> {
        match self {
            Self::Table(table) => Some(table),
            Self::Result(report, at) => match report.outputs.get(*at) {
                Some((_, Value::Table(table))) => Some(table),
                _ => None,
            },
            Self::Few { .. } => None,
        }
    }

    pub(crate) fn names(&self) -> Vec<&str> {
        match self {
            Self::Few { names, .. } => names.iter().map(String::as_str).collect(),
            _ => match self.table() {
                Some(table) => table.columns().map(|column| column.name).collect(),
                None => Vec::new(),
            },
        }
    }

    /// The columns that are known to hold whole numbers.
    fn whole_numbers(&self) -> Vec<bool> {
        let columns = self.table().into_iter().flat_map(DataTable::columns);
        columns
            .enumerate()
            .map(|(at, column)| {
                column.ty == lensweft_editor::Scalar::Integer && self.whole_column(at)
            })
            .collect()
    }

    // A decimal point can be the grouping mark in the reader's language.
    // Never mix grouped integers and verbatim decimals in the same column.
    fn whole_column(&self, at: usize) -> bool {
        (0..self.count()).all(|row| {
            self.row(row).get(at).is_some_and(|cell| {
                let digits = cell.strip_prefix('-').unwrap_or(cell);
                !digits.is_empty() && digits.bytes().all(|c| c.is_ascii_digit())
            })
        })
    }

    pub(crate) fn count(&self) -> usize {
        match self {
            Self::Few { rows, .. } => rows.len(),
            _ => self.table().map_or(0, |table| table.rows().len()),
        }
    }

    fn row(&self, at: usize) -> &[String] {
        let row = match self {
            Self::Few { rows, .. } => rows.get(at).map(Vec::as_slice),
            _ => self
                .table()
                .and_then(|table| Some(table.rows().get(at)?.cells())),
        };
        row.unwrap_or_default()
    }
}

struct Grid {
    masked: Vec<bool>,
    // A private Results list retains the original snapshot for explicit export.
    hide_list: bool,
    preview: Option<fn(&str, Locale) -> String>,
    // Native labels and painted cells share only sanitized text. Key by
    // source position so changing the sort order cannot mix up two rows.
    previews: std::cell::RefCell<std::collections::HashMap<(usize, usize), String>>,
    // Only the current final output has a reader. Preview cells never enter clipboard code.
    reader: Option<Arc<dyn crate::studio::table_view::Source>>,
    sorting: Option<Task<()>>,
    cells: Cells,
    /// Places in the table, or every row of it.
    rows: Option<Vec<usize>>,
    widths: Vec<f32>,
    fitted: Option<i32>,
    measure: Option<(usize, f32)>,
    natural: Vec<f32>,
    names: Vec<SharedString>,
    /// Columns with nothing but numbers.
    numbers: Vec<bool>,
    /// Those that a step has made as whole numbers, not cells that look so.
    counts: Vec<bool>,
    /// The table that each column is from, when there is more than one.
    origins: Vec<SharedString>,
    locale: Locale,
}

/// One line of text, with no sign that could turn the line around.
fn one_line(text: &str) -> String {
    let mut characters = text.chars();
    let shown = characters.by_ref().take(SHOWN_TEXT).map(|c| match c {
        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '\u{fffd}',
        c if c.is_control() => ' ',
        c => c,
    });
    let mut shown: String = shown.collect();
    if characters.next().is_some() {
        shown.push('…');
    }
    shown
}

/// A number is read from its end. A code such as 007 is no number.
pub(crate) fn is_number(cell: &str) -> bool {
    let plain = cell.trim();
    let digits = plain.strip_prefix(['-', '+']).unwrap_or(plain);
    let mut signs = digits.chars();
    let code = digits.len() > 1
        && digits.starts_with('0')
        && !digits.starts_with("0.")
        && !digits.starts_with("0,");
    signs.next().is_some_and(|c| c.is_ascii_digit())
        && digits.ends_with(|c: char| c.is_ascii_digit())
        && signs.all(|c| c.is_ascii_digit() || matches!(c, '.' | ','))
        && !code
}

/// The columns whose first cells are all numbers.
pub(crate) fn number_columns<'a>(
    columns: usize,
    rows: impl Iterator<Item = &'a [String]>,
) -> Vec<bool> {
    let mut found = vec![None; columns];
    for row in rows.take(MEASURED) {
        for (found, cell) in found.iter_mut().zip(row) {
            if !cell.trim().is_empty() {
                *found = Some(found.unwrap_or(true) && is_number(cell));
            }
        }
    }
    let found = found.into_iter();
    found.map(|found| found.unwrap_or(false)).collect()
}

/// How many spaces a cell has before its text and after it.
fn outer_spaces(cell: &str) -> (usize, usize) {
    let before = cell.chars().take_while(|c| c.is_whitespace()).count();
    let after = cell.chars().rev().take_while(|c| c.is_whitespace());
    let only_spaces = cell.trim_start().is_empty();
    (before, if only_spaces { 0 } else { after.count() })
}

pub(crate) fn has_outer_spaces(cell: &str) -> bool {
    outer_spaces(cell) != (0, 0)
}

/// Spaces are not seen, and still they make two codes differ.
fn space_mark(warning: Hsla) -> Div {
    div()
        .flex_none()
        .w(px(MARK - 1.))
        .h(px(15.))
        .rounded(px(2.))
        .bg(warning.opacity(0.22))
        .border_b_2()
        .border_color(warning)
}

/// The text of a cell, with a mark for each space around it.
pub(crate) fn cell_text(cell: &str, number: bool, warning: Hsla) -> Div {
    let (before, after) = outer_spaces(cell);
    let marks = |count: usize| (0..count.min(MARKS)).map(move |_| space_mark(warning));
    div()
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(1.))
        .when(number, |cell| cell.justify_end())
        .children(marks(before))
        .child(div().min_w_0().truncate().child(one_line(cell.trim())))
        .children(marks(after))
}

/// What a screen reader says of a cell.
pub(crate) fn cell_words(cell: &str, locale: Locale) -> String {
    let mut text = one_line(cell.trim());
    if cell.trim().chars().nth(SHOWN_TEXT).is_some() {
        text.push_str(locale.label(Msg::Source(
            ", shortened for display",
            ", rút gọn khi hiển thị",
        )));
    }
    let around = match outer_spaces(cell) {
        (0, 0) => return text,
        _ if text.is_empty() => {
            return locale
                .label(Msg::Source("only spaces", "chỉ có khoảng trắng"))
                .into();
        }
        (_, 0) => Msg::Source("space at the start", "khoảng trắng ở đầu"),
        (0, _) => Msg::Source("space at the end", "khoảng trắng ở cuối"),
        _ => Msg::Source(
            "spaces at the start and the end",
            "khoảng trắng ở đầu và cuối",
        ),
    };
    format!("{text}, {}", locale.label(around))
}

/// What the marks of spaces say, under the table.
pub(crate) fn spaces_line(locale: Locale, cx: &App) -> Stateful<Div> {
    let words = locale.label(Msg::Source(
        "marks a space at the start or end of a cell",
        "là khoảng trắng ở đầu hoặc cuối ô",
    ));
    div()
        .id("rows-spaces")
        .debug_selector(|| "rows-spaces".into())
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .text_size(px(metrics::CAPTION))
        .text_color(cx.theme().muted_foreground)
        .child(space_mark(cx.theme().warning))
        .child(div().min_w_0().whitespace_normal().child(words))
}

impl Grid {
    fn new(cells: Cells, rows: Option<Vec<usize>>, locale: Locale, masked: Vec<bool>) -> Self {
        let names = cells.names().into_iter();
        let names: Vec<SharedString> = names.map(|name| one_line(name).into()).collect();
        let mut longest: Vec<_> = names.iter().map(|name| name.chars().count()).collect();
        for row in 0..cells.count().min(MEASURED) {
            for (at, (longest, cell)) in longest.iter_mut().zip(cells.row(row)).enumerate() {
                if masked.get(at) == Some(&true) {
                    *longest = (*longest).max(8);
                    continue;
                }
                *longest = (*longest).max(cell.chars().take(SHOWN_TEXT).count());
            }
        }
        let width = |letters| (letters as f32 * 7.5 + 24.).clamp(NARROWEST, WIDEST);
        let measured = (0..cells.count()).map(|row| cells.row(row));
        let counts = if masked.is_empty() {
            cells.whole_numbers()
        } else {
            Vec::new()
        };
        // Room for the signs between the thousands.
        for (longest, _) in longest.iter_mut().zip(&counts).filter(|(_, count)| **count) {
            *longest += *longest / 3;
        }
        Self {
            fitted: None,
            measure: None,
            natural: longest.iter().copied().map(width).collect(),
            widths: longest.into_iter().map(width).collect(),
            numbers: if masked.is_empty() {
                number_columns(names.len(), measured)
            } else {
                vec![false; names.len()]
            }
            .into_iter()
            .enumerate()
            .map(|(at, looks)| looks || counts.get(at) == Some(&true))
            .collect(),
            counts,
            masked,
            hide_list: false,
            preview: None,
            previews: Default::default(),
            reader: None,
            sorting: None,
            origins: Vec::new(),
            names,
            cells,
            rows,
            locale,
        }
    }

    /// The place in the table of a row in the view.
    fn place(&self, row: usize) -> Option<usize> {
        match &self.rows {
            Some(rows) => rows.get(row).copied(),
            None => Some(row),
        }
    }

    /// The cell as it is in the table. The first column of the view is not of it.
    fn raw(&self, row: usize, column: usize) -> &str {
        if self.masked.get(column) == Some(&true) {
            return self.locale.label(Msg::Source("Hidden", "Đã ẩn"));
        }
        let place = self.place(row);
        let cell = place.and_then(|place| self.cells.row(place).get(column));
        cell.map_or("", String::as_str)
    }

    fn visible(&self, row: usize, column: usize) -> std::borrow::Cow<'_, str> {
        if self.hide_list {
            return self.locale.label(Msg::Source("Hidden", "Đã ẩn")).into();
        }
        let cell = self.raw(row, column);
        match self.preview {
            Some(preview) => {
                let key = (self.place(row).unwrap_or(usize::MAX), column);
                let mut cache = self.previews.borrow_mut();
                if let Some(text) = cache.get(&key) {
                    return text.clone().into();
                }
                // Keep at most a viewport of entries even on a very long table.
                if cache.len() >= 512 {
                    cache.clear();
                }
                let text = preview(cell, self.locale);
                cache.insert(key, text.clone());
                text.into()
            }
            None => cell.into(),
        }
    }

    /// The cell as it is read here. What is saved or copied is `raw`.
    fn shown(&self, row: usize, column: usize) -> std::borrow::Cow<'_, str> {
        let cell = self.visible(row, column);
        match self.counts.get(column) {
            Some(true) => self.locale.grouped(&cell).into(),
            _ => cell,
        }
    }

    /// The place of a row in the table, as it is said.
    fn number(&self, row: usize) -> String {
        let place = self.place(row);
        place.map_or_else(String::new, |place| self.locale.quantity(place + 1))
    }

    fn marks_spaces(&self) -> bool {
        let count = self.rows.as_ref().map_or(self.cells.count(), Vec::len);
        let rows = count.min(LOOKED_AT / self.names.len().max(1));
        let mut rows = (0..rows).filter_map(|row| self.place(row));
        rows.any(|place| {
            self.cells
                .row(place)
                .iter()
                .enumerate()
                .any(|(i, cell)| self.masked.get(i) != Some(&true) && has_outer_spaces(cell))
        })
    }
}

impl TableDelegate for Grid {
    fn columns_count(&self, _: &App) -> usize {
        self.names.len() + 1
    }

    fn rows_count(&self, _: &App) -> usize {
        let every = || self.cells.count();
        self.rows.as_ref().map_or_else(every, Vec::len)
    }

    fn column(&self, column: usize, _: &App) -> Column {
        let Some(at) = column.checked_sub(1) else {
            let name = self.locale.label(Msg::Source("Row", "Hàng"));
            return Column::new("row", name).width(px(NUMBER));
        };
        let column = Column::new(format!("column-{at}"), self.names[at].clone());
        let column = column.width(px(self.widths[at]));
        let column = if self.reader.is_some() {
            column.sortable()
        } else {
            column
        };
        if self.numbers[at] {
            column.text_right()
        } else {
            column
        }
    }

    fn perform_sort(
        &mut self,
        column: usize,
        sort: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        use crate::studio::table_view::{Order, ordered_indices};
        let (Some(source), Some(col)) = (self.reader.clone(), column.checked_sub(1)) else {
            return;
        };
        // Dropping the task detaches the obsolete answer from this grid.
        self.sorting = None;
        if sort == ColumnSort::Default {
            self.rows = None;
            cx.notify();
            return;
        }
        let order = Order {
            col,
            descending: sort == ColumnSort::Descending,
        };
        let indices = cx.background_spawn(async move {
            ordered_indices(source.as_ref(), order, &Default::default())
        });
        self.sorting = Some(cx.spawn(async move |this, cx| {
            let rows = indices.await;
            let _ = this.update(cx, |table, cx| {
                table.clear_selection(cx);
                let grid = table.delegate_mut();
                grid.rows = Some(rows);
                grid.sorting = None;
                cx.notify();
            });
        }));
    }

    fn render_header(
        &mut self,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        div().id("rows-header")
    }

    fn render_th(
        &mut self,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let name = self.column(column, cx).name;
        let origin = column.checked_sub(1).and_then(|at| self.origins.get(at));
        let header = div();
        #[cfg(test)]
        let header = header.debug_selector(move || format!("result-row-header-{column}"));
        let number = column.checked_sub(1).is_some_and(|at| self.numbers[at]);
        header
            .w_full()
            .min_w_0()
            .when(number, Styled::text_right)
            .child(
                div()
                    .truncate()
                    .child(if column > 0 && self.fitted.is_some() {
                        let mark = if number { "#" } else { "Aa" };
                        format!("{mark}  {name}")
                    } else {
                        name.to_string()
                    }),
            )
            .children(origin.map(|origin| {
                div()
                    .truncate()
                    .font_weight(FontWeight::NORMAL)
                    .text_size(px(metrics::CAPTION))
                    .text_color(cx.theme().muted_foreground)
                    .child(origin.clone())
            }))
    }

    fn render_tr(
        &mut self,
        row: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        div()
            .id(("rows-row", row))
            .border_color(cx.theme().table_hover)
            .debug_selector(move || format!("rows-row-{row}"))
    }

    fn render_td(
        &mut self,
        row: usize,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let cell = match column.checked_sub(1) {
            None => cell_text(&self.number(row), false, cx.theme().warning).opacity(0.65),
            Some(at) => {
                // Align figures with the header text before Kit's sort button
                // (12 px icon with 2 px padding on each side).
                let value = cell_text(&self.shown(row, at), self.numbers[at], cx.theme().warning)
                    .when(self.numbers[at] && self.reader.is_some(), |value| {
                        value.pr(px(16.))
                    });
                if let Some((_, max)) = self.measure.filter(|(i, _)| *i == at) {
                    let ratio = self.raw(row, at).parse::<f32>().unwrap_or_default() / max;
                    div()
                        .relative()
                        .w_full()
                        .child(
                            div()
                                .absolute()
                                .right_0()
                                .h_full()
                                .w(relative(ratio))
                                .bg(rgb(super::shown_theme(cx)
                                    .unwrap_or(crate::style::Theme::LIGHT)
                                    .tone(crate::style::Family::Table)
                                    .fill)),
                        )
                        .child(value)
                } else {
                    value
                }
            }
        };
        #[cfg(test)]
        let cell = cell.debug_selector(move || format!("result-row-cell-{row}-{column}"));
        cell
    }

    fn cell_label(&self, row: usize, column: usize, _: &App) -> Option<SharedString> {
        let words = match column.checked_sub(1) {
            None => self.number(row),
            Some(at) => cell_words(&self.visible(row, at), self.locale),
        };
        Some(words.into())
    }
}

pub struct RowsView {
    table: Entity<TableState<Grid>>,
    /// Some cell has a space before its text or after it.
    marks: bool,
    /// The header has a second line with the table of each column.
    two_lines: bool,
    locale: Locale,
}

#[derive(IntoElement)]
struct ResultGrid {
    room: f32,
    table: Entity<TableState<Grid>>,
    view: Div,
}

impl RenderOnce for ResultGrid {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        self.table.update(cx, |table, cx| {
            table.col_selectable = true;
            let grid = table.delegate_mut();
            let room = self.room.floor() as i32;
            if grid.fitted != Some(room) {
                grid.fitted = Some(room);
                let minimum = grid
                    .natural
                    .iter()
                    .zip(&grid.names)
                    .map(|(w, n)| w.max(n.chars().count() as f32 * 8. + 66.))
                    .collect::<Vec<_>>();
                let minimum = if minimum.iter().sum::<f32>() + NUMBER > self.room
                    && grid.natural.iter().sum::<f32>() + NUMBER <= self.room
                {
                    &grid.natural
                } else {
                    &minimum
                };
                let extra = ((self.room - NUMBER - 12. - minimum.iter().sum::<f32>())
                    / minimum.len().max(1) as f32)
                    .max(0.)
                    .floor();
                grid.widths = minimum.iter().map(|w| w + extra).collect();
                table.refresh(cx);
            }
        });
        self.view
    }
}

impl RowsView {
    pub fn new(
        table: Arc<DataTable>,
        rows: Option<Vec<usize>>,
        locale: Locale,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        Self::of(Cells::Table(table), rows, locale, window, cx)
    }

    pub fn of(
        cells: Cells,
        rows: Option<Vec<usize>>,
        locale: Locale,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        Self::with_mask(cells, rows, locale, Vec::new(), None, window, cx)
    }

    pub(crate) fn with_mask(
        cells: Cells,
        rows: Option<Vec<usize>>,
        locale: Locale,
        masked: Vec<bool>,
        preview: Option<fn(&str, Locale) -> String>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let mut grid = Grid::new(cells, rows, locale, masked);
        grid.preview = preview;
        let marks = grid.marks_spaces();
        let table = cx.new(|cx| {
            TableState::new(grid, window, cx)
                .col_movable(false)
                .col_selectable(false)
                .sortable(false)
                .loop_selection(false)
        });
        Self {
            table,
            marks,
            two_lines: false,
            locale,
        }
    }

    pub(crate) fn enable_result(
        &self,
        source: Arc<dyn crate::studio::table_view::Source>,
        measure: Option<usize>,
        cx: &mut App,
    ) {
        self.table.update(cx, |table, cx| {
            let grid = table.delegate_mut();
            grid.reader = Some(source);
            // This comes only from a verified, complete filter preview.
            if let Some(at) = measure
                && grid.cells.whole_column(at)
            {
                grid.counts.resize(grid.names.len(), false);
                grid.counts[at] = true;
            }
            grid.measure = measure.and_then(|at| {
                let mut max = 0f32;
                for row in 0..grid.cells.count() {
                    let n = grid.raw(row, at).parse::<f32>().ok()?;
                    if !n.is_finite() || n < 0. {
                        return None;
                    }
                    max = max.max(n);
                }
                (max > 0.).then_some((at, max))
            });
            table.sortable = true;
            table.cell_selectable = true;
            table.row_header = false;
            table.refresh(cx);
        });
    }

    /// Kit owns the selection. Only the existing bounded writer can publish its text.
    pub(crate) fn copy_range(&self, cx: &App) -> Option<std::io::Result<(String, usize)>> {
        use crate::studio::table_view::{Index, RangeSelection, copy_selection};
        let table = self.table.read(cx);
        let grid = table.delegate();
        let source = grid.reader.as_ref().filter(|reader| reader.allows_copy())?;
        let (rows, cols) = table.selected_cells()?;
        let start = cols.start.max(1);
        if rows.is_empty()
            || start >= cols.end
            || rows.end > source.row_count()
            || cols.end > source.column_count() + 1
        {
            return None;
        }
        let selection = RangeSelection {
            anchor: Index {
                row: rows.start,
                col: start - 1,
            },
            active: Index {
                row: rows.end - 1,
                col: cols.end - 2,
            },
        };
        Some(copy_selection(
            source.as_ref(),
            grid.rows.as_deref().unwrap_or_default(),
            selection,
        ))
    }

    /// Says under the name of each column which table it is from.
    pub fn with_tables(mut self, table_of: impl Fn(&str) -> String, cx: &mut App) -> Self {
        self.two_lines = true;
        self.table.update(cx, |table, cx| {
            let from = self.locale.label(Msg::Source("from", "từ"));
            let grid = table.delegate_mut();
            let names = grid.cells.names().into_iter();
            let origins: Vec<SharedString> = names
                .map(|name| format!("{from} {}", one_line(&table_of(name))).into())
                .collect();
            for (width, origin) in grid.widths.iter_mut().zip(&origins) {
                let letters = origin.chars().count() as f32;
                *width = width.max((letters * 6.5 + 24.).min(WIDEST));
            }
            grid.origins = origins;
            table.refresh(cx);
        });
        self
    }

    /// Language changes keep the reader's scroll, widths and native focus.
    pub(crate) fn set_locale(&mut self, locale: Locale, cx: &mut App) {
        self.locale = locale;
        self.table.update(cx, |table, cx| {
            let grid = table.delegate_mut();
            grid.locale = locale;
            grid.previews.get_mut().clear();
            table.refresh(cx);
        });
    }

    /// The chosen row, and how far it is scrolled down.
    #[cfg(test)]
    pub(crate) fn looked(&self, cx: &App) -> (Option<usize>, f32) {
        let table = self.table.read(cx);
        let down = table
            .vertical_scroll_handle
            .0
            .borrow()
            .base_handle
            .offset()
            .y;
        (table.selected_row(), -f32::from(down))
    }

    #[cfg(test)]
    pub(crate) fn look_at(&self, row: usize, down: f32, cx: &mut App) {
        self.table.update(cx, |table, cx| {
            table.set_selected_row(row, cx);
            let scroll = table.vertical_scroll_handle.0.borrow();
            scroll
                .base_handle
                .set_offset(gpui::point(px(0.), px(-down)));
        });
    }

    /// The head of a list, which has one column and no name of its own.
    pub(crate) fn replace_check(&self, cells: Cells, cx: &mut App) {
        self.table.update(cx, |table, cx| {
            let grid = table.delegate_mut();
            grid.names = cells
                .names()
                .into_iter()
                .map(|n| one_line(n).into())
                .collect();
            grid.cells = cells;
            grid.previews.get_mut().clear();
            table.refresh(cx);
        });
    }

    pub(crate) fn visible_count(&self, cx: &App) -> usize {
        self.table.read(cx).delegate().rows_count(cx)
    }
    pub(crate) fn sorted(&self, cx: &App) -> bool {
        self.table.read(cx).delegate().rows.is_some()
    }
    pub(crate) fn snapshot(
        &self,
        cx: &App,
    ) -> (
        Vec<String>,
        impl ExactSizeIterator<Item = Vec<String>> + Send + use<>,
    ) {
        let grid = self.table.read(cx).delegate();
        let cells = grid.cells.clone();
        let order = grid.rows.clone();
        let mask = grid.masked.clone();
        let preview = grid.preview;
        let locale = grid.locale;
        let hidden = grid.locale.label(Msg::Source("Hidden", "Đã ẩn"));
        let names = cells.names().into_iter().map(str::to_owned).collect();
        (
            names,
            (0..grid.rows_count(cx)).map(move |row| {
                cells
                    .row(order.as_ref().map_or(row, |v| v[row]))
                    .iter()
                    .enumerate()
                    .map(|(i, value)| {
                        if mask.get(i) == Some(&true) {
                            hidden.to_owned()
                        } else if let Some(preview) = preview {
                            preview(value, locale)
                        } else {
                            value.clone()
                        }
                    })
                    .collect::<Vec<_>>()
            }),
        )
    }

    pub(crate) fn hide_list_values(&self, cx: &mut App) {
        self.table
            .update(cx, |table, _| table.delegate_mut().hide_list = true);
    }

    pub(crate) fn rename(&self, name: &str, cx: &mut App) {
        self.table.update(cx, |table, cx| {
            let grid = table.delegate_mut();
            if let Cells::Few { names, .. } = &mut grid.cells {
                *names = vec![name.to_owned()];
                grid.names = vec![one_line(name).into()];
            }
            table.refresh(cx);
        });
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.table.focus_handle(cx)
    }

    /// The width of the result columns, including any widths adjusted by the reader.
    pub(crate) fn result_width(&self, cx: &App) -> f32 {
        let table = self.table.read(cx);
        let widths = std::iter::once(NUMBER).chain(table.delegate().widths.iter().copied());
        widths
            .enumerate()
            .map(|(column, width)| table.col_width(column).map_or(width, f32::from))
            .sum()
    }

    /// Result readers can use the Kit's column selection keys to reveal offscreen cells.
    pub(crate) fn result_view(&self, name: &str, room: f32, cx: &App) -> impl IntoElement + use<> {
        ResultGrid {
            room,
            table: self.table.clone(),
            view: self.view_with_border(name, false, cx),
        }
    }

    /// `name` is what a screen reader calls the table.
    pub fn view(&self, name: &str, cx: &App) -> Div {
        self.view_with_border(name, true, cx)
    }

    fn view_with_border(&self, name: &str, bordered: bool, cx: &App) -> Div {
        let table = KitTable::new(&self.table)
            .with_size(px(metrics::ROW_COMPACT))
            .bordered(bordered)
            .focus_ring(bordered)
            .accessibility_label(name.to_owned())
            .when(self.two_lines, |table| {
                table.header_row_height(px(TWO_LINES))
            });
        div()
            .key_context(KIT_SURFACE)
            .size_full()
            .text_size(px(metrics::BODY))
            .flex()
            .flex_col()
            .child(div().flex_1().min_h_0().child(table))
            .children(self.marks.then(|| spaces_line(self.locale, cx)))
    }

    /// What the header says of the table of each column.
    #[cfg(all(test, target_os = "linux", debug_assertions))]
    pub(crate) fn tables(&self, cx: &App) -> Vec<SharedString> {
        self.table.read(cx).delegate().origins.clone()
    }

    #[cfg(all(test, target_os = "linux", debug_assertions))]
    pub(crate) fn right_columns(&self, cx: &App) -> Vec<bool> {
        self.table.read(cx).delegate().numbers.clone()
    }

    #[cfg(all(test, target_os = "linux", debug_assertions))]
    pub(crate) fn all(&self, cx: &App) -> Vec<String> {
        let grid = self.table.read(cx).delegate();
        let count = grid.rows.as_ref().map_or(grid.cells.count(), Vec::len);
        (0..count)
            .map(|row| self.cells(row, cx).join(","))
            .collect()
    }

    #[cfg(all(test, target_os = "linux", debug_assertions))]
    pub(crate) fn cells(&self, row: usize, cx: &App) -> Vec<String> {
        let grid = self.table.read(cx).delegate();
        (1..=grid.names.len())
            .map(|at| one_line(&grid.visible(row, at - 1)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Cells, Grid, Locale, cell_words, is_number, number_columns, outer_spaces};

    #[test]
    fn data_paint_and_label_share_one_scan() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SCANS: AtomicUsize = AtomicUsize::new(0);
        let mut grid = Grid::new(
            Cells::Few {
                names: vec!["Info".into()],
                rows: vec![vec!["x".repeat(8192)]],
            },
            None,
            Locale::En,
            vec![],
        );
        grid.preview = Some(|_, _| {
            SCANS.fetch_add(1, Ordering::Relaxed);
            "Hidden".into()
        });
        assert_eq!(grid.shown(0, 0), "Hidden");
        assert_eq!(cell_words(&grid.visible(0, 0), Locale::En), "Hidden");
        assert_eq!(SCANS.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn distinct_plain_numbers_remain_distinct_in_both_languages() {
        for locale in [Locale::En, Locale::Vi] {
            for decimals in [false, true] {
                let rows = (-2000..=2000)
                    .map(|n: i32| {
                        let value = if decimals && n % 2 != 0 {
                            format!("{:.3}", f64::from(n) / 1000.)
                        } else {
                            n.to_string()
                        };
                        vec![value]
                    })
                    .collect();
                let cells = Cells::Few {
                    names: vec!["Amount".into()],
                    rows,
                };
                let mut grid = Grid::new(cells, None, locale, vec![]);
                grid.counts = vec![grid.cells.whole_column(0)];
                let distinct: std::collections::HashSet<_> = (0..grid.cells.count())
                    .map(|row| grid.shown(row, 0))
                    .collect();
                assert_eq!(distinct.len(), grid.cells.count());
            }
            for other in ["1.250", "1,250", "1251", "code", "-1.250", "1 250"] {
                let cells = Cells::Few {
                    names: vec!["Amount".into()],
                    rows: vec![vec!["1250".into()], vec![other.into()]],
                };
                let mut grid = Grid::new(cells, None, locale, vec![]);
                grid.measure = Some((0, 1251.));
                grid.counts = vec![grid.cells.whole_column(0)];
                assert_ne!(grid.shown(0, 0), grid.shown(1, 0));
                if other != "1251" {
                    assert_eq!(grid.shown(0, 0), "1250");
                    assert_eq!(grid.shown(1, 0), other);
                }
            }
        }
    }

    #[test]
    fn shortened_cells_are_marked_visually_and_for_accessibility() {
        let exact = "Đ".repeat(200);
        let longer = format!("{exact}x");
        assert_eq!(super::one_line(&exact), exact);
        assert_eq!(super::one_line(&longer), format!("{exact}…"));
        assert!(cell_words(&longer, Locale::En).ends_with("…, shortened for display"));
        assert!(cell_words(&longer, Locale::Vi).ends_with("…, rút gọn khi hiển thị"));
    }

    #[test]
    fn numbers_and_spaces_are_told_apart_from_text() {
        for number in ["0", "7", "-1,250.50", "1.250.000", " 480 ", "0.5", "+3"] {
            assert!(is_number(number), "{number}");
        }
        for text in ["007", "DH-003", "2026-12-01", "1,", "-", "", "12 000 kg"] {
            assert!(!is_number(text), "{text}");
        }
        let rows = [["7", "", "007", ""], ["", "x", "12", ""]];
        let rows = rows.map(|row| row.map(str::to_owned));
        let found = number_columns(4, rows.iter().map(<[String; 4]>::as_slice));
        assert_eq!(found, [true, false, false, false]);
        assert_eq!(outer_spaces("  dh 2 "), (2, 1));
        assert_eq!(outer_spaces("   "), (3, 0));
        let words = |cell| cell_words(cell, Locale::En);
        assert_eq!(words("A 1"), "A 1");
        assert_eq!(words("A-1 "), "A-1, space at the end");
        assert_eq!(words("  "), "only spaces");
    }
}
