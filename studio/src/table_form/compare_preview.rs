//! The same table surface as other previews, with one mark on each changed cell.
use super::*;
use crate::ui::rows::{cell_text, cell_words, number_columns};
use gpui_component::{
    ActiveTheme, Sizable,
    table::{Column, DataTable as KitTable, TableDelegate, TableState},
};
use lensweft_runtime::csv::DataTable;
use std::sync::Arc;

pub(super) struct CompareGrid {
    table: Arc<DataTable>,
    headers: Vec<(String, Option<String>)>,
    numbers: Vec<bool>,
    masks: Vec<u16>,
    keys: usize,
    locale: Locale,
}

impl CompareGrid {
    fn raw(&self, row: usize, column: usize) -> &str {
        self.table
            .rows()
            .get(row)
            .and_then(|row| row.cells().get(column))
            .map_or("", String::as_str)
    }

    fn changed(&self, row: usize, column: usize) -> bool {
        let Some(value) = column.checked_sub(self.keys).map(|at| at / 2) else {
            return false;
        };
        column + 1 < self.headers.len()
            && self
                .masks
                .get(row)
                .is_some_and(|mask| mask & (1 << value) != 0)
    }
}

impl TableDelegate for CompareGrid {
    fn columns_count(&self, _: &App) -> usize {
        self.headers.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.table.rows().len()
    }

    fn column(&self, column: usize, _: &App) -> Column {
        let (heading, source) = &self.headers[column];
        let name = source
            .as_ref()
            .map_or_else(|| heading.clone(), |source| format!("{heading} ({source})"));
        let longest = self
            .table
            .rows()
            .iter()
            .take(40)
            .filter_map(|row| row.cells().get(column))
            .map(|cell| cell.chars().take(30).count())
            .max()
            .unwrap_or_default()
            .max(heading.chars().count());
        let measured = longest as f32 * 7. + 22.;
        Column::new(format!("compare-column-{column}"), name).width(px(measured.clamp(82., 150.)))
    }

    fn render_th(
        &mut self,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let (title, source) = &self.headers[column];
        div()
            .w_full()
            .min_w_0()
            .child(div().truncate().child(title.clone()))
            .children(source.as_ref().map(|source| {
                div()
                    .truncate()
                    .font_weight(FontWeight::NORMAL)
                    .text_size(px(metrics::CAPTION))
                    .text_color(cx.theme().muted_foreground)
                    .child(source.clone())
            }))
    }

    fn render_td(
        &mut self,
        row: usize,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let changed = self.changed(row, column);
        let warning = cx.theme().warning;
        div()
            .debug_selector(move || format!("compare-preview-cell-{row}-{column}"))
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap_1()
            .when(changed, |cell| {
                cell.text_color(warning).child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("≠"),
                )
            })
            .child(cell_text(
                self.raw(row, column),
                self.numbers[column],
                warning,
            ))
    }

    fn cell_label(&self, row: usize, column: usize, _: &App) -> Option<SharedString> {
        let words = cell_words(self.raw(row, column), self.locale);
        let differs = self.locale.label(Msg::Source("Different", "Khác"));
        Some(
            if self.changed(row, column) {
                format!("{differs}, {words}")
            } else {
                words
            }
            .into(),
        )
    }
}

pub(super) struct CompareRowsView(Entity<TableState<CompareGrid>>);

impl CompareRowsView {
    pub(super) fn new(
        table: Arc<DataTable>,
        join: &Join,
        masks: Vec<u16>,
        locale: Locale,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let keys = join.pairs.len();
        let headers: Vec<_> = table
            .columns()
            .enumerate()
            .map(|(at, column)| {
                let name = &column.name;
                let source = at
                    .checked_sub(keys)
                    .filter(|_| at + 1 < table.columns().len())
                    .map(|offset| &join.sides[offset % 2].name);
                let split = source.and_then(|source| {
                    name.strip_suffix(&format!(" ({source})"))
                        .map(|base| (base.to_owned(), Some(source.clone())))
                });
                split.unwrap_or_else(|| (name.to_string(), None))
            })
            .collect();
        let numbers = number_columns(headers.len(), table.rows().iter().map(|row| row.cells()));
        let grid = CompareGrid {
            table,
            headers,
            numbers,
            masks,
            keys,
            locale,
        };
        Self(cx.new(|cx| {
            TableState::new(grid, window, cx)
                .col_movable(false)
                .col_selectable(false)
                .sortable(false)
                .loop_selection(false)
        }))
    }

    pub(super) fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.0.focus_handle(cx)
    }

    pub(super) fn view(&self, name: &str) -> Div {
        div()
            .key_context("LensweftKit")
            .size_full()
            .text_size(px(metrics::BODY))
            .child(
                KitTable::new(&self.0)
                    .with_size(px(metrics::ROW_COMPACT))
                    .header_row_height(px(44.))
                    .accessibility_label(name.to_owned()),
            )
    }
}
