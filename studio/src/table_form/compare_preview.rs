//! The same table surface as other previews, with one mark on each changed cell.
use super::*;
use crate::ui::rows::{cell_text, cell_words, number_columns};
use gpui::{AvailableSpace, Edges, Font, TextRun};
use gpui_component::{
    ActiveTheme, Sizable,
    table::{Column, DataTable as KitTable, TableDelegate, TableState},
};
use lensweft_runtime::csv::DataTable;
use std::sync::Arc;

const HEADER_HEIGHT: f32 = 44.;
const HEADER_PADDING: f32 = 4.;
const PINNED_KEY_WIDTH: f32 = 132.;
const MIN_ANSWER_WIDTH: f32 = 96.;
const MAX_PINNED_ANSWER_WIDTH: f32 = 136.;
const MAX_VALUE_WIDTH: f32 = 188.;
const MAX_HEADING_WIDTH: f32 = 112.;
const CELL_TEXT_SIZE: f32 = metrics::CAPTION;
const CELL_PADDING: f32 = 6.;
const CELL_GAP: f32 = 3.;
const CHANGED_PADDING: f32 = 3.;

// Match the shared cell renderer's 6 px marks and 1 px gaps.
fn space_marks_width(raw: &str) -> f32 {
    let before = raw
        .chars()
        .take(4)
        .take_while(|ch| ch.is_whitespace())
        .count();
    let after = if raw.trim().is_empty() {
        0
    } else {
        raw.chars()
            .rev()
            .take(4)
            .take_while(|ch| ch.is_whitespace())
            .count()
    };
    (before + after) as f32 * 7.
}

fn text_width(window: &Window, text: &str, size: f32, weight: FontWeight) -> f32 {
    let run = TextRun {
        len: text.len(),
        font: Font {
            weight,
            ..crate::style::interface_font()
        },
        color: rgb(0).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(
        window
            .text_system()
            .shape_line(text.to_owned().into(), px(size), &[run], None)
            .width,
    )
}

pub(super) struct CompareGrid {
    table: Arc<DataTable>,
    headers: Vec<(String, Option<String>)>,
    numbers: Vec<bool>,
    masks: Vec<u16>,
    order: Vec<usize>,
    answers: Vec<Option<String>>,
    keys: usize,
    locale: Locale,
    widths: Vec<f32>,
    last_width: f32,
    pinned_keys: usize,
    pinned_answer: bool,
    change_mark: f32,
    ellipsis: Pixels,
    theme: Theme,
}

impl CompareGrid {
    fn raw(&self, row: usize, column: usize) -> &str {
        let Some(&row) = self.order.get(row) else {
            return "";
        };
        if column + 1 == self.headers.len()
            && let Some(Some(answer)) = self.answers.get(row)
        {
            return answer;
        }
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
                .get(self.order[row])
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
        let field = Column::new(format!("compare-column-{column}"), name)
            .width(px(width))
            .paddings(Edges {
                top: px(HEADER_PADDING),
                right: px(CELL_PADDING),
                bottom: px(HEADER_PADDING),
                left: px(CELL_PADDING),
            });
        if column < self.pinned_keys {
            field.fixed_left()
        } else if self.pinned_answer && column + 1 == self.headers.len() {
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
        let lines = div()
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .justify_center()
            .child(div().truncate().child(title.clone()))
            .children(source.as_ref().map(|source| {
                div()
                    .truncate()
                    // The names of the two tables often begin alike.
                    .text_ellipsis_middle()
                    .font_weight(FontWeight::NORMAL)
                    .text_size(px(metrics::CAPTION))
                    .text_color(cx.theme().muted_foreground)
                    .child(source.clone())
            }));
        #[cfg(test)]
        let lines = lines.debug_selector(move || format!("compare-preview-heading-{column}"));
        div()
            .id(("compare-preview-heading", column))
            .w_full()
            .min_w_0()
            .tooltip(commands::tip(
                crate::ui::shown_theme(cx).unwrap_or(self.theme),
                &label,
            ))
            .child(clipped_content(
                px(HEADER_HEIGHT - 2. * HEADER_PADDING),
                move |_, _| Some(lines.into_any_element()),
            ))
    }

    fn render_td(
        &mut self,
        row: usize,
        column: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let changed = self.changed(row, column);
        let warning = cx.theme().warning;
        let id = format!("compare-preview-cell-{row}-{column}");
        let raw = self.raw(row, column);
        let empty = raw.is_empty();
        let theme = crate::ui::shown_theme(cx).unwrap_or(self.theme);
        let decorate = move |cell: Div| {
            cell.when(changed, |cell| {
                cell.bg(rgb(theme.warning).opacity(0.13))
                    .text_color(rgb(theme.ink))
                    .rounded(px(metrics::SPACE_4))
                    .font_weight(FontWeight::SEMIBOLD)
            })
        };
        let base = || {
            div()
                .w_full()
                .h_full()
                .min_w_0()
                .flex()
                .items_center()
                .text_size(px(CELL_TEXT_SIZE))
        };
        let shown = shorten(raw);
        let number = self.numbers[column];
        let full = decorate(base().gap(px(CELL_GAP)))
            .when(changed, |cell| {
                cell.px(px(CHANGED_PADDING))
                    .child(div().flex_none().child("≠"))
            })
            .child(match column + 1 == self.headers.len() {
                // "Only in" and the name of a table, which counts at its end.
                true => div()
                    .min_w_0()
                    .truncate()
                    .text_ellipsis_middle()
                    .child(shown.trim().to_owned()),
                false => cell_text(&shown, number, warning),
            });
        let reflows = !number || column + 1 == self.headers.len();
        let ellipsis = self.ellipsis;
        let minimum = if empty { px(0.) } else { ellipsis }
            + px(space_marks_width(raw) + if changed { self.change_mark } else { 0. });
        let mark_width = px(self.change_mark - CELL_GAP - 2. * CHANGED_PADDING);
        #[cfg(test)]
        let edge_id = id.clone();
        div()
            .id(id.clone())
            .debug_selector(move || id)
            .w_full()
            .min_w_0()
            .when(!empty, |cell| {
                let text = run_results::readable(raw);
                cell.hoverable_tooltip(move |window, cx| rail::status_tip(theme, &text)(window, cx))
            })
            .child(clipped_content(
                window.line_height().max(px(15.)),
                move |width, natural| {
                    // Reflow text to the slice. For numbers keep the whole
                    // amount or a visible ellipsis when the column scrolls away.
                    if width >= minimum && (reflows || width + px(CELL_PADDING) >= natural) {
                        return Some(full.into_any_element());
                    }
                    let edge = decorate(base().justify_center());
                    let edge = if !empty && width >= ellipsis {
                        edge.child("…")
                    } else if changed && width >= mark_width {
                        edge.child("≠")
                    } else if changed {
                        edge.border_l_2().border_color(warning)
                    } else {
                        return None;
                    };
                    #[cfg(test)]
                    let edge = edge.debug_selector(move || format!("{edge_id}-edge"));
                    Some(edge.into_any_element())
                },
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

// Keep the shared cell renderer's space marks and put an ellipsis before its
// display limit when a cell is unusually long.
fn shorten(raw: &str) -> std::borrow::Cow<'_, str> {
    let value = raw.trim();
    let mut chars = value.char_indices();
    let Some((cut, _)) = chars.nth(199).filter(|_| chars.next().is_some()) else {
        return raw.into();
    };
    let start = raw.len() - raw.trim_start().len();
    format!("{}…{}", &raw[..start + cut], &raw[start + value.len()..]).into()
}

// Lay out text inside the current scroll mask so the renderer can mark
// truncation before the scroller clips the cell.
fn clipped_content(
    height: Pixels,
    render: impl FnOnce(Pixels, Pixels) -> Option<AnyElement> + 'static,
) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let visible = bounds.intersect(&window.content_mask().bounds);
            if visible.size.width <= px(0.) || visible.size.height <= px(0.) {
                return None;
            }
            let mut cell = render(visible.size.width, bounds.size.width)?;
            cell.prepaint_as_root(
                point(visible.left(), bounds.top()),
                size(
                    AvailableSpace::Definite(visible.size.width),
                    AvailableSpace::Definite(height),
                ),
                window,
                cx,
            );
            Some(cell)
        },
        |_, cell, window, cx| {
            if let Some(mut cell) = cell {
                cell.paint(window, cx);
            }
        },
    )
    .w_full()
    .h(height)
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
            let pair_width = leading.iter().skip(grid.keys).take(2).sum::<f32>();
            let first_key = leading
                .first()
                .copied()
                .unwrap_or_default()
                .min(PINNED_KEY_WIDTH);
            let overflow = natural_width + last > width && pair_width > 0.;
            // The first comparison pair gets room before the status column.
            let answer_room = width - first_key - pair_width;
            let pinned_answer = overflow && answer_room >= MIN_ANSWER_WIDTH;
            let answer_width = last
                .clamp(MIN_ANSWER_WIDTH, MAX_PINNED_ANSWER_WIDTH)
                .min(answer_room);
            let mut remaining = if pinned_answer {
                width - pair_width - answer_width
            } else {
                (width - pair_width).max(first_key)
            };
            let pinned = if overflow {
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
            let last_width = if pinned_answer {
                answer_width
            } else {
                last.max(width - natural_width)
            };
            if grid.last_width != last_width
                || grid.pinned_keys != pinned
                || grid.pinned_answer != pinned_answer
            {
                grid.last_width = last_width;
                grid.pinned_keys = pinned;
                grid.pinned_answer = pinned_answer;
                table.refresh(cx);
            }
        });
        div()
            .key_context("LensweftKit")
            .size_full()
            .font(crate::style::interface_font())
            .font_weight(FontWeight::NORMAL)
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
        (masks, deltas): (Vec<u16>, Vec<Vec<String>>),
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
        let order: Vec<_> = [true, false]
            .into_iter()
            .flat_map(|different| {
                let masks = &masks;
                (0..table.rows().len())
                    .filter(move |&row| masks.get(row).is_some_and(|&mask| mask != 0) == different)
            })
            .collect();
        let answers: Vec<_> = deltas
            .into_iter()
            .enumerate()
            .map(|(row, deltas)| {
                if deltas.is_empty() {
                    return None;
                }
                let signed = deltas
                    .iter()
                    .map(|text| {
                        if let Some(magnitude) = text.strip_prefix('-') {
                            format!("−{}", locale.grouped(magnitude))
                        } else {
                            format!("+{}", locale.grouped(text))
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" · ");
                let mask = masks.get(row).copied().unwrap_or(0);
                if deltas.len() == mask.count_ones() as usize {
                    Some(signed)
                } else {
                    let status = table.rows()[row].cells().last().map_or("", String::as_str);
                    Some(format!("{signed} · {status}"))
                }
            })
            .collect();
        let padding = 2. * CELL_PADDING + 2.;
        let measure = |text: &str, size, weight| {
            let line: String = text
                .chars()
                .take(48)
                .map(|ch| if ch.is_control() { ' ' } else { ch })
                .collect();
            text_width(window, &line, size, weight)
        };
        let change_mark =
            measure("≠", CELL_TEXT_SIZE, FontWeight::SEMIBOLD) + CELL_GAP + 2. * CHANGED_PADDING;
        let ellipsis = [FontWeight::NORMAL, FontWeight::SEMIBOLD]
            .into_iter()
            .map(|weight| measure("…", CELL_TEXT_SIZE, weight))
            .fold(0., f32::max);
        let widths: Vec<_> = headers
            .iter()
            .enumerate()
            .map(|(at, (title, source))| {
                let heading = measure(title, metrics::BODY, FontWeight::SEMIBOLD)
                    .max(source.as_ref().map_or(0., |source| {
                        measure(source, metrics::CAPTION, FontWeight::NORMAL)
                    }))
                    .min(MAX_HEADING_WIDTH - padding);
                let is_value = at >= keys && at + 1 < headers.len();
                let cells = table
                    .rows()
                    .iter()
                    .take(40)
                    .enumerate()
                    .map(|(row, data)| {
                        let changed = is_value
                            && masks
                                .get(row)
                                .is_some_and(|mask| mask & (1 << ((at - keys) / 2)) != 0);
                        let raw = &data.cells()[at];
                        let text = measure(
                            raw.trim(),
                            CELL_TEXT_SIZE,
                            if changed {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            },
                        );
                        text + space_marks_width(raw) + if changed { change_mark } else { 0. }
                    })
                    .fold(0., f32::max);
                (heading.max(cells).ceil() + padding).clamp(
                    56.,
                    if at + 1 == headers.len() {
                        260.
                    } else {
                        MAX_VALUE_WIDTH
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
            order,
            answers,
            keys,
            locale,
            widths,
            last_width,
            pinned_keys: 0,
            pinned_answer: false,
            change_mark,
            ellipsis: px(ellipsis.ceil() + 1.),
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
