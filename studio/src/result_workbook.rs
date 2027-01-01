//! Capture export labels from the same draft and file choices as the run.
use crate::catalog::{Locale, Msg};
use crate::studio::{Action, Draft, Node, results};
use lensweft_editor::{Id, Input};
use lensweft_runtime::{
    csv::DataTable,
    limits::Quantity,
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

    pub(in crate::studio) fn is_comparison(&self, at: usize) -> bool {
        self.comparisons.contains_key(&at)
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
    pub(super) fn is_comparison(&self) -> bool {
        self.comparison.is_some()
    }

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
    let action = say(
        "Save as CSV or leave out some columns and try again.",
        "Hãy lưu dưới dạng CSV hoặc bỏ bớt cột rồi thử lại.",
    );
    let message = match error {
        SheetError::Io(error) => return error,
        SheetError::Cell { row, column } => {
            let limit = say(
                "An Excel cell can hold at most 32,767 characters.",
                "Một ô Excel chứa tối đa 32.767 ký tự.",
            );
            let row_label = say("Row", "Dòng");
            let col_label = say("column", "cột");
            format!(
                "{limit} {row_label} {}, {col_label} {}. {action}",
                row + 1,
                column + 1
            )
        }
        SheetError::Rows { limit } => format!(
            "{} ({}). {}",
            say(
                "A worksheet exceeds the row limit including its header",
                "Một trang tính vượt giới hạn số dòng tính cả tiêu đề"
            ),
            locale.quantity(limit),
            say(
                "Save as CSV or export fewer rows.",
                "Hãy lưu dưới dạng CSV hoặc xuất ít dòng hơn."
            ),
        ),
        SheetError::Sheets { limit } => format!(
            "{} ({limit}). {}",
            say(
                "The workbook exceeds the worksheet count limit",
                "Sổ làm việc vượt giới hạn số trang tính"
            ),
            say(
                "Save as CSV or export fewer sheets.",
                "Hãy lưu dưới dạng CSV hoặc xuất ít trang tính hơn."
            ),
        ),
        SheetError::OverLimit(excess) => {
            let limit = match excess.what {
                Quantity::TableCells => say(
                    "A worksheet exceeds the cell count limit",
                    "Một trang tính vượt giới hạn số ô",
                ),
                Quantity::TableColumns => say(
                    "A worksheet exceeds the column limit",
                    "Một trang tính vượt giới hạn số cột",
                ),
                Quantity::DecodedBytes => say(
                    "The uncompressed worksheet data exceeds the size limit",
                    "Dữ liệu trang tính chưa nén vượt giới hạn dung lượng",
                ),
                Quantity::FileBytes => say(
                    "The compressed Excel file exceeds the size limit",
                    "Tệp Excel đã nén vượt giới hạn dung lượng",
                ),
                Quantity::TableText => say(
                    "The text in a worksheet exceeds the size limit",
                    "Văn bản trong một trang tính vượt giới hạn dung lượng",
                ),
                _ => say(
                    "The workbook exceeds the export size limit",
                    "Sổ làm việc vượt giới hạn dung lượng xuất",
                ),
            };
            let maximum = match excess.what {
                Quantity::TableCells | Quantity::TableColumns => {
                    locale.quantity(excess.limit as usize)
                }
                _ => format!("{} MiB", excess.limit / (1024 * 1024)),
            };
            format!("{limit} ({maximum}). {action}")
        }
        SheetError::Name | SheetError::Kinds | SheetError::Comparison => say(
            "This result could not be written as an Excel file.",
            "Không thể ghi kết quả này thành tệp Excel.",
        )
        .to_owned(),
    };
    io::Error::other(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::result_export::{
        Cancellation, Destination, SaveError, save_staged, tests::read_report,
    };
    use std::{fs, time::UNIX_EPOCH};

    #[test]
    fn workbook_xml_refusal_leaves_existing_destination_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("existing.xlsx");
        fs::write(&path, b"keep").unwrap();
        // The source is below the table limit. Each ampersand takes five bytes in XML.
        let row = format!("{}\n", "&".repeat(20_000));
        let report = read_report(format!("Text\n{}", row.repeat(1_400)).as_bytes(), vec![]);
        assert_eq!(
            report.terminal,
            lensweft_runtime::runtime_v1::Terminal::Succeeded
        );
        let Value::Table(table) = &report.outputs[0].1 else {
            panic!("expected a table");
        };
        for (locale, limit, action) in [
            (
                Locale::En,
                "The uncompressed worksheet data",
                "Save as CSV or leave out some columns",
            ),
            (
                Locale::Vi,
                "Dữ liệu trang tính chưa nén",
                "Hãy lưu dưới dạng CSV hoặc bỏ bớt cột",
            ),
        ] {
            let selection = Selection {
                comparison: None,
                started: UNIX_EPOCH,
                utc_offset_seconds: None,
                partial: false,
                earlier: false,
                locale,
            };
            let cancel = Cancellation::default();
            let dest = Destination::inspect(path.clone(), &cancel).unwrap();
            let result = save_staged(
                &dest,
                &cancel,
                |stage| {
                    let result = selection.write(&report, table, &mut *stage, &|| cancel.check());
                    assert!(stage.file.is_none());
                    result
                },
                |_, _, _| panic!("publish after refusal"),
            );
            let Err(SaveError::Io(error)) = result else {
                panic!("expected workbook size error");
            };
            let message = error.to_string();
            assert!(
                message.contains(limit) && message.contains("128 MiB") && message.contains(action),
                "{message}"
            );
            assert_eq!(fs::read(&path).unwrap(), b"keep");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }
}
