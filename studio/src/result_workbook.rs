//! Capture export labels from the same draft and file choices as the run.
use crate::catalog::{Locale, Msg};
use crate::studio::{Action, Draft, Node, results};
use lensweft_editor::{Id, Input};
use lensweft_runtime::{
    csv::DataTable,
    runtime_v1::{RunReport, Value},
    table_file::{self, CellKind, ComparisonWorkbook, SheetError, WorkbookLanguage},
};
use std::{
    collections::HashMap,
    io::{self, Seek, Write},
    time::SystemTime,
};

#[derive(Clone)]
struct Comparison {
    step: Id,
    names: [String; 2],
}

pub(in crate::studio) struct Run {
    started: SystemTime,
    utc_offset_seconds: Option<i32>,
    partial: bool,
    comparisons: HashMap<usize, Comparison>,
}

impl Run {
    #[cfg(all(test, target_os = "linux", debug_assertions))]
    pub(in crate::studio) fn started(&self) -> SystemTime {
        self.started
    }

    #[cfg(all(test, target_os = "linux", debug_assertions))]
    pub(in crate::studio) fn utc_offset_seconds(&self) -> Option<i32> {
        self.utc_offset_seconds
    }

    pub(in crate::studio) fn capture(
        draft: &Draft,
        report: &RunReport,
        files: &HashMap<Id, String>,
        started: SystemTime,
        utc_offset_seconds: Option<i32>,
        partial: bool,
    ) -> Self {
        let variables = results::names(draft);
        let comparisons = report
            .outputs
            .iter()
            .enumerate()
            .filter_map(|(at, (id, value))| {
                let Value::Table(table) = value else {
                    return None;
                };
                let writer = results::current_table(report, id)?;
                if writer.rows != table.rows().len() || writer.columns != table.columns().len() {
                    return None;
                }
                report
                    .cells
                    .iter()
                    .find(|entry| entry.node == writer.node)?
                    .compare
                    .as_ref()?;
                let Node::Action {
                    action: Action::Catalog(action),
                    ..
                } = draft.node(&writer.node)?
                else {
                    return None;
                };
                let [a, b] = ["left", "right"].map(|key| {
                    let Input::Variable(input) = action.bindings().inputs.get(key)? else {
                        return None;
                    };
                    let source = report
                        .tables
                        .iter()
                        .take_while(|step| !std::ptr::eq(*step, writer))
                        .filter(|step| step.output == *input)
                        .last();
                    source
                        .and_then(|step| files.get(&step.node))
                        .or_else(|| variables.get(input))
                        .cloned()
                });
                Some((
                    at,
                    Comparison {
                        step: writer.node.clone(),
                        names: [
                            a.unwrap_or_else(|| "A".into()),
                            b.unwrap_or_else(|| "B".into()),
                        ],
                    },
                ))
            })
            .collect();
        Self {
            started,
            utc_offset_seconds,
            partial: partial || !report.caught.is_empty(),
            comparisons,
        }
    }

    pub(in crate::studio) fn select(&self, at: usize, earlier: bool, locale: Locale) -> Selection {
        Selection {
            comparison: self.comparisons.get(&at).cloned(),
            started: self.started,
            utc_offset_seconds: self.utc_offset_seconds,
            partial: self.partial,
            earlier,
            locale,
        }
    }
}

pub(in crate::studio) struct Selection {
    comparison: Option<Comparison>,
    started: SystemTime,
    utc_offset_seconds: Option<i32>,
    partial: bool,
    earlier: bool,
    locale: Locale,
}

impl Selection {
    pub(super) fn write(
        &self,
        report: &RunReport,
        table: &DataTable,
        out: impl Write + Seek,
        check: &dyn Fn() -> io::Result<()>,
    ) -> io::Result<usize> {
        let result = if let Some(comparison) = &self.comparison {
            let summary = report
                .cells
                .iter()
                .find(|entry| entry.node == comparison.step)
                .and_then(|entry| entry.compare.as_ref())
                .ok_or_else(|| reason(self.locale, SheetError::Comparison))?;
            let language = match self.locale {
                Locale::En => WorkbookLanguage::English,
                Locale::Vi => WorkbookLanguage::Vietnamese,
            };
            table_file::write_comparison_workbook(
                table,
                summary,
                ComparisonWorkbook {
                    names: comparison.names.each_ref().map(String::as_str),
                    started: self.started,
                    utc_offset_seconds: self.utc_offset_seconds,
                    earlier: self.earlier,
                    partial: self.partial,
                    language,
                },
                out,
                check,
            )
        } else {
            let kinds: Vec<_> = table
                .columns()
                .map(|column| CellKind::of(column.ty))
                .collect();
            let sheet = self.locale.label(Msg::Source("Results", "Kết quả"));
            table_file::write_workbook(table, &kinds, sheet, out, check).map(|_| ())
        };
        result
            .map(|()| 0)
            .map_err(|error| reason(self.locale, error))
    }
}

fn reason(locale: Locale, error: SheetError) -> io::Error {
    let say = |en, vi| locale.label(Msg::Source(en, vi));
    let message = match error {
        SheetError::Io(error) => return error,
        SheetError::Cell { row, column } => {
            let limit = say(
                "An Excel cell can hold at most 32,767 characters.",
                "Một ô Excel chứa tối đa 32.767 ký tự.",
            );
            let row_label = say("Row", "Dòng");
            let col_label = say("column", "cột");
            format!("{limit} {row_label} {}, {col_label} {}.", row + 1, column + 1)
        }
        SheetError::Sheet => say(
            "An Excel sheet can hold at most 1,048,576 rows (including the header) and 16,384 columns.",
            "Một trang tính Excel chứa tối đa 1.048.576 dòng (gồm tiêu đề) và 16.384 cột.",
        ).to_owned(),
        SheetError::OverLimit(excess) => format!(
            "{} ({excess:?})",
            say("The workbook exceeds the export size limit.", "Sổ làm việc vượt giới hạn dung lượng xuất."),
        ),
        SheetError::Name | SheetError::Kinds | SheetError::Comparison => say(
            "This result could not be represented as an Excel workbook.",
            "Không thể biểu diễn kết quả này dưới dạng sổ làm việc Excel.",
        ).to_owned(),
    };
    io::Error::other(message)
}
