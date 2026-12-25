//! The first rows that a step gave in the last run, in its Properties. The run
//! keeps them; nothing is read again for this.
use super::*;
use crate::{catalog::Msg, ui::rows};
use lensweft_runtime::runtime_v1::{RunReport, ShortText, StepRows};

/// The room beside the form is narrow, and Results has the whole table.
const COLUMNS: usize = 6;
/// The run can hold more. The results under the workflow show them all.
const ROWS: usize = 5;
const INDEX_WIDTH: f32 = 32.;

fn shown(cell: &ShortText) -> String {
    let end = if cell.cut { "…" } else { "" };
    format!("{}{end}", run_results::readable(&cell.text))
}

impl Studio {
    pub(in crate::studio) fn step_rows(&self, step: &Id, theme: Theme, height: f32) -> Div {
        let locale = self.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let title = say("Rows in the last run", "Các hàng ở lượt chạy vừa rồi");
        let root = div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(rgb(theme.border))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title));
        let words = |words: String| {
            div()
                .id("step-rows-words")
                .debug_selector(|| "step-rows-words".into())
                .role(Role::Status)
                .aria_label(words.clone())
                .whitespace_normal()
                .text_size(px(metrics::CAPTION))
                .text_color(rgb(theme.muted))
                .child(words)
        };
        let Some((report, _)) = self.last_run() else {
            let run = say(
                "Run the workflow to see its rows here.",
                "Chạy quy trình để xem các hàng ở đây.",
            );
            return root.child(words(run.to_owned()));
        };
        let Some(size) = report.tables.iter().rev().find(|size| size.node == *step) else {
            let none = say(
                "This step gave no rows in the last run.",
                "Bước này không cho hàng nào ở lượt chạy vừa rồi.",
            );
            return root.child(words(none.to_owned()));
        };
        let rows = kept(&report, step, &size.output);
        let count = rows.map_or(0, |rows| rows.rows.len().min(ROWS));
        let mut about = match count {
            0 => results::row_words(size.rows, locale),
            count => results::first_rows_words(count, size.rows, locale),
        };
        if self.last_run_is_old() {
            about += say(", before your last change", ", trước lần sửa vừa rồi");
        }
        root.child(words(about))
            .children(rows.map(|rows| table(rows, title, locale, theme, height)))
    }
}

fn kept<'a>(report: &'a RunReport, step: &Id, output: &Id) -> Option<&'a StepRows> {
    report.first_rows.get(step, output)
}

/// One width for the header and the cells of each column.
fn widths(names: &[String], rows: &[Vec<String>]) -> Vec<f32> {
    let wide = |text: &String| {
        let units = text.chars().take(24).fold(0., |width, ch| {
            width
                + match ch {
                    'A'..='Z' | 'm' | 'w' | '@' | '%' => 11.,
                    _ if ch.is_ascii() => 8.,
                    _ => metrics::BODY,
                }
        });
        (20. + units).clamp(64., 240.)
    };
    let of = |(at, name): (usize, &String)| {
        let cells = rows.iter().filter_map(|row| row.get(at));
        cells.map(wide).fold(wide(name), f32::max)
    };
    names.iter().enumerate().map(of).collect()
}

fn table(
    rows: &StepRows,
    title: &'static str,
    locale: Locale,
    theme: Theme,
    height: f32,
) -> impl IntoElement + use<> {
    let names: Vec<_> = rows.columns.iter().take(COLUMNS).map(shown).collect();
    let cells = rows.rows.iter().take(ROWS);
    let cells = cells.map(|row| row.iter().take(COLUMNS).map(shown).collect());
    let cells: Vec<Vec<String>> = cells.collect();
    let widths = widths(&names, &cells);
    let numbers = rows::number_columns(names.len(), cells.iter().map(Vec::as_slice));
    let line = |index: usize, values: &[String]| {
        let header = index == 0;
        let number = if header {
            "#".into()
        } else {
            index.to_string()
        };
        let row = div()
            .id(("step-row", index))
            .role(Role::Row)
            .flex()
            .flex_none()
            .items_center()
            .h(px(height))
            .border_b_1()
            .border_color(rgb(theme.border))
            .when(header, |r| {
                r.bg(rgb(theme.panel)).font_weight(FontWeight::SEMIBOLD)
            })
            .child(
                div()
                    .w(px(INDEX_WIDTH))
                    .flex_none()
                    .text_center()
                    .text_color(rgb(theme.muted))
                    .child(number),
            );
        let cells = values.iter().zip(&widths).enumerate();
        row.children(cells.map(|(at, (value, width))| {
            div()
                .id(("step-cell", at))
                .role(if header {
                    Role::ColumnHeader
                } else {
                    Role::Cell
                })
                .aria_label(rows::cell_words(value, locale))
                .w(px(*width))
                .flex_none()
                .px_2()
                .overflow_hidden()
                .child(rows::cell_text(
                    value,
                    numbers[at],
                    rgb(theme.warning).into(),
                ))
        }))
    };
    div()
        .id("step-rows-table")
        .debug_selector(|| "step-rows-table".into())
        .role(Role::Table)
        .aria_label(title)
        .min_w_0()
        .w_full()
        .flex_none()
        .overflow_x_scroll()
        .bg(rgb(theme.canvas))
        .text_color(rgb(theme.ink))
        .text_size(px(metrics::BODY))
        .child(
            div()
                .flex()
                .flex_col()
                .w(px(INDEX_WIDTH + widths.iter().sum::<f32>()))
                .child(line(0, &names))
                .children(cells.iter().enumerate().map(|(at, row)| line(at + 1, row))),
        )
}

#[test]
fn columns_are_as_wide_as_their_text_within_bounds() {
    let names = ["id".to_owned(), "city".to_owned()];
    assert_eq!(widths(&names, &[]), [64., 64.]);
    let rows = [vec!["007".to_owned(), "x".repeat(64)]];
    assert!(widths(&["DH-001".to_owned()], &[])[0] >= 74.);
    assert_eq!(widths(&names, &rows), [64., 212.]);
}
