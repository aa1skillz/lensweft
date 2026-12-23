//! Pages of one table output: a block of rows and a block of columns.
//! Every cell is reachable with the same Left and Right as any long value.
use super::*;
use lensweft_runtime::csv::DataTable;

pub(super) const PAGE_ROWS: usize = 20;
pub(super) const PAGE_COLUMNS: usize = 6;
const CELL_CHARACTERS: usize = 160;
const NAMED_COLUMNS: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TablePage {
    pub(super) rows: Range<usize>,
    pub(super) columns: Range<usize>,
}

fn blocks(total: usize, size: usize) -> impl Iterator<Item = Range<usize>> {
    (0..total.div_ceil(size).max(1)).map(move |at| at * size..((at + 1) * size).min(total))
}

/// All columns of a block of rows, before the next block of rows.
pub(super) fn pages(rows: usize, columns: usize) -> Vec<TablePage> {
    blocks(rows, PAGE_ROWS)
        .flat_map(|rows| {
            blocks(columns, PAGE_COLUMNS).map(move |columns| TablePage {
                rows: rows.clone(),
                columns,
            })
        })
        .collect()
}

fn count(locale: Locale, total: usize, one: Msg, many: Msg) -> String {
    let noun = locale.label(if total == 1 { one } else { many });
    format!("{} {noun}", locale.quantity(total))
}

fn rows(locale: Locale, total: usize) -> String {
    count(
        locale,
        total,
        Msg::Source("row", "dòng"),
        Msg::Source("rows", "dòng"),
    )
}

/// One line for the output row: size first, then the first column names.
pub(in crate::studio) fn summary(table: &DataTable, locale: Locale) -> String {
    let columns = table.columns();
    let total = columns.len();
    let names: Vec<_> = columns
        .take(NAMED_COLUMNS)
        .map(|column| bounded(column.name))
        .collect();
    format!(
        "{} · {}: {}{}",
        rows(locale, table.rows().len()),
        count(
            locale,
            total,
            Msg::Source("column", "cột"),
            Msg::Source("columns", "cột"),
        ),
        names.join(", "),
        if total > NAMED_COLUMNS { ", …" } else { "" }
    )
}

pub(super) fn place(table: &DataTable, page: &TablePage, locale: Locale) -> String {
    let total = table.rows().len();
    let columns = table.columns().len();
    let span = |range: &Range<usize>, total: usize| {
        format!(
            "{}–{} / {}",
            locale.quantity(range.start + 1),
            locale.quantity(range.end),
            locale.quantity(total)
        )
    };
    let mut text = if total == 0 {
        rows(locale, 0)
    } else {
        format!(
            "{} {}",
            label(locale, "Rows", "Dòng"),
            span(&page.rows, total)
        )
    };
    if columns > PAGE_COLUMNS {
        text = format!(
            "{text} · {} {}",
            label(locale, "Columns", "Cột"),
            span(&page.columns, columns)
        );
    }
    text
}

fn bounded(text: &str) -> String {
    let shown = readable(text, false);
    let mut start: String = shown.chars().take(CELL_CHARACTERS).collect();
    if start.len() < shown.len() {
        start.push('…');
    }
    start
}

pub(super) fn grid(
    table: &DataTable,
    page: &TablePage,
    name: String,
    locale: Locale,
    theme: Theme,
) -> Stateful<Div> {
    let line = |id: (&'static str, usize)| {
        div()
            .id(id)
            .role(Role::Row)
            .flex()
            .min_w_0()
            .border_b_1()
            .border_color(rgb(theme.border))
    };
    let number = |text: String| {
        div()
            .w(px(44.))
            .flex_none()
            .py_1()
            .text_color(rgb(theme.muted))
            .child(text)
    };
    let cell = |id: (&'static str, usize), role: Role, text: String| {
        div()
            .id(id)
            .role(role)
            .aria_label(text.clone())
            .flex_1()
            .min_w_0()
            .px_2()
            .py_1()
            .whitespace_normal()
            .child(text)
    };
    let columns: Vec<_> = table.columns().collect();
    let head = line(("run-table-row", 0))
        .bg(rgb(theme.panel))
        .child(number("#".into()))
        .children(columns[page.columns.clone()].iter().map(|column| {
            let kind = match column.ty {
                lensweft_editor::Scalar::Integer => "Integer",
                _ => "Text",
            };
            let caption = bounded(column.name);
            div()
                .id(("run-table-column", column.index))
                .debug_selector(move || format!("run-table-column-{}", column.index))
                .role(Role::ColumnHeader)
                .aria_label(format!("{caption} · {kind}"))
                .flex_1()
                .min_w_0()
                .px_2()
                .py_1()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(caption),
                )
                .child(
                    div()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(kind),
                )
        }));
    let body = page.rows.clone().map(|at| {
        let cells = &table.rows()[at].cells()[page.columns.clone()];
        line(("run-table-row", at + 1))
            .debug_selector(move || format!("run-table-row-{}", at + 1))
            .child(number(locale.quantity(at + 1)))
            .children(cells.iter().enumerate().map(|(index, text)| {
                cell(
                    ("run-table-cell", page.columns.start + index),
                    Role::Cell,
                    bounded(text),
                )
            }))
    });
    div()
        .id("run-reader-page")
        .debug_selector(|| "run-reader-page".into())
        .role(Role::Table)
        .aria_label(name)
        .flex()
        .flex_col()
        .flex_none()
        .min_w_0()
        .child(head)
        .children(body)
        .when(table.rows().is_empty(), |grid| {
            grid.child(run_rows::note(
                theme,
                label(
                    locale,
                    "The table has columns but no rows.",
                    "Bảng có cột nhưng không có dòng nào.",
                ),
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_pages_cover_every_cell_once() {
        for (rows, columns) in [(0, 1), (1, 1), (20, 6), (21, 7), (57, 32)] {
            let pages = pages(rows, columns);
            let cells: usize = pages.iter().map(|p| p.rows.len() * p.columns.len()).sum();
            assert_eq!(cells, rows * columns);
            assert_eq!(
                pages[0].columns.start, 0,
                "an empty table still shows its header"
            );
            let first: Vec<_> = pages.iter().take_while(|p| p.rows.start == 0).collect();
            assert_eq!(first.last().unwrap().columns.end, columns);
        }
    }
}
