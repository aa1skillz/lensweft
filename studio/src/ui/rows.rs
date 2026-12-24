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
    Sizable,
    table::{Column, DataTable as KitTable, TableDelegate, TableState},
};
use lensweft_runtime::csv::DataTable;
use std::sync::Arc;

const NUMBER: f32 = 56.;
const NARROWEST: f32 = 80.;
const WIDEST: f32 = 260.;
/// The rows that say how wide a column has to be.
const MEASURED: usize = 40;
/// More of one cell does not fit on a line.
const SHOWN_TEXT: usize = 200;

struct Grid {
    table: Arc<DataTable>,
    /// Places in the table, or every row of it.
    rows: Option<Vec<usize>>,
    widths: Vec<f32>,
    names: Vec<SharedString>,
    locale: Locale,
}

/// One line of text, with no sign that could turn the line around.
fn one_line(text: &str) -> String {
    let shown = text.chars().take(SHOWN_TEXT).map(|c| match c {
        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '\u{fffd}',
        c if c.is_control() => ' ',
        c => c,
    });
    shown.collect()
}

impl Grid {
    fn new(table: Arc<DataTable>, rows: Option<Vec<usize>>, locale: Locale) -> Self {
        let names: Vec<SharedString> = table.columns().map(|c| one_line(c.name).into()).collect();
        let mut longest: Vec<_> = names.iter().map(|name| name.chars().count()).collect();
        for row in table.rows().iter().take(MEASURED) {
            for (longest, cell) in longest.iter_mut().zip(row.cells()) {
                *longest = (*longest).max(cell.chars().take(SHOWN_TEXT).count());
            }
        }
        let width = |letters| (letters as f32 * 7.5 + 24.).clamp(NARROWEST, WIDEST);
        Self {
            widths: longest.into_iter().map(width).collect(),
            names,
            table,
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

    fn cell(&self, row: usize, column: usize) -> String {
        let Some(place) = self.place(row) else {
            return String::new();
        };
        let Some(column) = column.checked_sub(1) else {
            return self.locale.quantity(place + 1);
        };
        let row = self.table.rows().get(place);
        row.and_then(|row| row.cells().get(column))
            .map_or_else(String::new, |cell| one_line(cell))
    }
}

impl TableDelegate for Grid {
    fn columns_count(&self, _: &App) -> usize {
        self.names.len() + 1
    }

    fn rows_count(&self, _: &App) -> usize {
        let every = self.table.rows().len();
        self.rows.as_ref().map_or(every, Vec::len)
    }

    fn column(&self, column: usize, _: &App) -> Column {
        let Some(at) = column.checked_sub(1) else {
            let name = self.locale.label(Msg::Source("Row", "Hàng"));
            return Column::new("row", name).width(px(NUMBER));
        };
        Column::new(format!("column-{at}"), self.names[at].clone()).width(px(self.widths[at]))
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
        div().w_full().truncate().child(name)
    }

    fn render_tr(
        &mut self,
        row: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        div()
            .id(("rows-row", row))
            .debug_selector(move || format!("rows-row-{row}"))
    }

    fn render_td(
        &mut self,
        row: usize,
        column: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
            .w_full()
            .truncate()
            .when(column == 0, |cell| cell.opacity(0.65))
            .child(self.cell(row, column))
    }

    fn cell_label(&self, row: usize, column: usize, _: &App) -> Option<SharedString> {
        Some(self.cell(row, column).into())
    }
}

pub struct RowsView(Entity<TableState<Grid>>);

impl RowsView {
    pub fn new(
        table: Arc<DataTable>,
        rows: Option<Vec<usize>>,
        locale: Locale,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let grid = Grid::new(table, rows, locale);
        Self(cx.new(|cx| {
            TableState::new(grid, window, cx)
                .col_movable(false)
                .col_selectable(false)
                .sortable(false)
                .loop_selection(false)
        }))
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.0.focus_handle(cx)
    }

    /// `name` is what a screen reader calls the table.
    pub fn view(&self, name: &str) -> impl IntoElement + use<> {
        let table = KitTable::new(&self.0)
            .with_size(px(metrics::ROW_COMPACT))
            .accessibility_label(name.to_owned());
        div()
            .key_context(KIT_SURFACE)
            .size_full()
            .text_size(px(metrics::BODY))
            .child(table)
    }

    #[cfg(all(test, target_os = "linux", debug_assertions))]
    pub(crate) fn all(&self, cx: &App) -> Vec<String> {
        let grid = self.0.read(cx).delegate();
        let count = grid.rows.as_ref().map_or(grid.table.rows().len(), Vec::len);
        (0..count)
            .map(|row| self.cells(row, cx).join(","))
            .collect()
    }

    #[cfg(all(test, target_os = "linux", debug_assertions))]
    pub(crate) fn cells(&self, row: usize, cx: &App) -> Vec<String> {
        let grid = self.0.read(cx).delegate();
        (1..=grid.names.len())
            .map(|at| grid.cell(row, at))
            .collect()
    }
}
