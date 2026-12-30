//! The same table surface as other previews, with one mark on each changed cell.
use super::*;
use crate::ui::rows::{cell_text, cell_words, number_columns};
use gpui_component::{
    ActiveTheme, Sizable,
    table::{Column, DataTable as KitTable, TableDelegate, TableState},
};
use lensweft_runtime::csv::DataTable;
use std::sync::Arc;

const HEADER_HEIGHT: f32 = 44.;
const PINNED_KEY_WIDTH: f32 = 132.;
const PINNED_ANSWER_WIDTH: f32 = 136.;
const VALUE_COLUMN_WIDTH: f32 = 176.;

pub(super) struct CompareGrid {
    table: Arc<DataTable>,
    headers: Vec<(String, Option<String>)>,
    numbers: Vec<bool>,
    masks: Vec<u16>,
    keys: usize,
    locale: Locale,
    widths: Vec<f32>,
    last_width: f32,
    pinned_keys: usize,
    theme: Theme,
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
        let width = if column + 1 == self.headers.len() {
            self.last_width
        } else if column < self.pinned_keys {
            self.widths[column].min(PINNED_KEY_WIDTH)
        } else {
            self.widths[column]
        };
        let field = Column::new(format!("compare-column-{column}"), name).width(px(width));
        if column < self.pinned_keys {
            field.fixed_left()
        } else if self.pinned_keys > 0 && column + 1 == self.headers.len() {
            field.fixed_right()
        } else {
            field
        }
    }

    fn render_th(
        &mut self,
        column: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let (title, source) = &self.headers[column];
        let label = source
            .as_ref()
            .map_or_else(|| title.clone(), |source| format!("{title} ({source})"));
        div()
            .id(("compare-preview-heading", column))
            .w_full()
            .min_w_0()
            .tooltip(commands::tip(self.theme, &label))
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
        let id = format!("compare-preview-cell-{row}-{column}");
        let raw = self.raw(row, column);
        let pinned_or_status = column < self.pinned_keys || column + 1 == self.headers.len();
        div()
            .id(id.clone())
            .debug_selector(move || id)
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap_1()
            .when(pinned_or_status && !raw.is_empty(), |cell| {
                cell.tooltip(commands::tip(self.theme, &cell_words(raw, self.locale)))
            })
            .when(changed, |cell| {
                cell.bg(rgb(self.theme.warning).opacity(0.13))
                    .text_color(rgb(self.theme.ink))
                    .rounded(px(metrics::SPACE_4))
                    .px_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("≠"),
                    )
            })
            .child(cell_text(raw, self.numbers[column], warning))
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

pub(super) struct CompareRowsView {
    table: Entity<TableState<CompareGrid>>,
    height: Pixels,
    pub(super) counts: [String; 4],
}

#[derive(IntoElement)]
pub(super) struct CompareSurface {
    table: Entity<TableState<CompareGrid>>,
    width: Pixels,
    label: String,
}

impl RenderOnce for CompareSurface {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        self.table.update(cx, |table, cx| {
            let grid = table.delegate_mut();
            let Some((&last, leading)) = grid.widths.split_last() else {
                return;
            };
            let width = f32::from(self.width);
            let natural_width = leading.iter().sum::<f32>();
            // Keep enough room to reveal one complete value column between the
            // pinned edges, so a partially visible number cannot be mistaken
            // for the value it contains.
            let mut remaining = width - PINNED_ANSWER_WIDTH - VALUE_COLUMN_WIDTH;
            let pinned = if natural_width + last > width && leading.len() > grid.keys {
                leading
                    .iter()
                    .take(grid.keys)
                    .take_while(|&&key| {
                        remaining -= key.min(PINNED_KEY_WIDTH);
                        remaining >= 0.
                    })
                    .count()
            } else {
                0
            };
            let last_width = if pinned > 0 {
                PINNED_ANSWER_WIDTH
            } else {
                last.max(width - natural_width)
            };
            if grid.last_width != last_width || grid.pinned_keys != pinned {
                grid.last_width = last_width;
                grid.pinned_keys = pinned;
                table.refresh(cx);
            }
        });
        div()
            .key_context("LensweftKit")
            .size_full()
            .text_size(px(metrics::BODY))
            .child(
                KitTable::new(&self.table)
                    .with_size(px(metrics::ROW_COMPACT))
                    .header_row_height(px(HEADER_HEIGHT))
                    .accessibility_label(self.label),
            )
    }
}

impl CompareRowsView {
    pub(super) fn new(
        table: Arc<DataTable>,
        join: &Join,
        masks: Vec<u16>,
        counts: [String; 4],
        appearance: (Locale, Theme),
        window: &mut Window,
        cx: &mut Context<Studio>,
    ) -> Self {
        let (locale, theme) = appearance;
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
        let widths: Vec<_> = headers
            .iter()
            .enumerate()
            .map(|(at, (title, source))| {
                let heading = title
                    .chars()
                    .count()
                    .max(source.as_ref().map_or(0, |source| source.chars().count()));
                let cells = table
                    .rows()
                    .iter()
                    .take(40)
                    .map(|row| row.cells()[at].chars().take(30).count())
                    .max()
                    .unwrap_or_default();
                (f32::max(heading as f32 * 8. + 20., cells as f32 * 7. + 22.)).clamp(
                    82.,
                    if at + 1 == headers.len() {
                        260.
                    } else {
                        VALUE_COLUMN_WIDTH
                    },
                )
            })
            .collect();
        let height =
            px(HEADER_HEIGHT + metrics::ROW_COMPACT * table.rows().len().clamp(1, 14) as f32 + 2.);
        let last_width = widths.last().copied().unwrap_or_default();
        let grid = CompareGrid {
            table,
            headers,
            numbers,
            masks,
            keys,
            locale,
            widths,
            last_width,
            pinned_keys: 0,
            theme,
        };
        Self {
            table: cx.new(|cx| {
                TableState::new(grid, window, cx)
                    .col_movable(false)
                    .sortable(false)
                    .loop_selection(false)
            }),
            height,
            counts,
        }
    }

    pub(super) fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.table.focus_handle(cx)
    }

    pub(super) fn height(&self) -> Pixels {
        self.height
    }

    pub(super) fn view(&self, name: &str, width: Pixels) -> CompareSurface {
        CompareSurface {
            table: self.table.clone(),
            width,
            label: name.to_owned(),
        }
    }
}
