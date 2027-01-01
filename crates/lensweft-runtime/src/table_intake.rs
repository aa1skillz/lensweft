//! Local table inspection for an explicit OS file selection. Results are
//! authoring evidence, with the same parsing limits as a file read at run time.
use crate::{
    check_budget,
    csv::{self, DataTable, Delimiter},
    file_encoding::FileEncoding,
    workbook, Check, ReadError, SelectedFile,
};
use lensweft_wait::{Deadline, WaitControl};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Format {
    Csv {
        delimiter: Delimiter,
        encoding: FileEncoding,
    },
    Excel {
        sheet: String,
    },
}

pub enum Preview {
    ChooseSeparator,
    ChooseSheet(Vec<String>),
    Ready(Format, DataTable),
}

#[derive(Clone)]
pub struct WorkbookSheet {
    pub name: String,
    pub rows: Option<usize>,
}

pub struct WorkbookPreview {
    pub sheets: Vec<WorkbookSheet>,
    pub table: Option<DataTable>,
}

/// Inspect only an explicitly chosen file. Use the same sheet and range reader as a run.
pub fn workbook_preview(
    file: &SelectedFile,
    sheet: &str,
    range: Option<&str>,
    control: &WaitControl,
    deadline: Deadline,
) -> Result<WorkbookPreview, ReadError> {
    let check = || check_budget(control, deadline);
    let snapshot = file.share()?.capture_with(&check)?;
    let mut table = None;
    let area = range.map(workbook::Area::parse);
    let mut sheets = Vec::new();
    for entry in workbook::sheet_names(&snapshot.bytes, &check)? {
        check()?;
        let whole = workbook::populated_sheet(&snapshot.bytes, &entry.name, None, &check);
        let rows = match &whole {
            Ok(Some(data)) => Some(data.rows().len()),
            Ok(None) => Some(0),
            Err(error @ ReadError::Wait(_)) => return Err(*error),
            Err(_) => None,
        };
        if entry.name == sheet {
            table = match area {
                None => whole.ok().flatten(),
                Some(Some(area)) => {
                    match workbook::populated_sheet(&snapshot.bytes, sheet, Some(area), &check) {
                        Ok(table) => table,
                        Err(error @ ReadError::Wait(_)) => return Err(error),
                        Err(_) => None,
                    }
                }
                Some(None) => None,
            };
        }
        sheets.push(WorkbookSheet {
            name: entry.name,
            rows,
        });
    }
    snapshot.compare(&check)?;
    Ok(WorkbookPreview { sheets, table })
}

pub fn csv(
    file: &SelectedFile,
    delimiter: Option<Delimiter>,
    control: &WaitControl,
    deadline: Deadline,
) -> Result<Preview, ReadError> {
    let sample = csv::check_held(file, control, deadline)?;
    let Some(delimiter) = delimiter
        .or(sample.delimiter)
        .or_else(|| sample.single_column.then_some(Delimiter::Comma))
    else {
        return Ok(Preview::ChooseSeparator);
    };
    let check = || check_budget(control, deadline);
    let snapshot = file.share()?.capture_with(&check)?;
    let table = csv::parse_file(&snapshot.bytes, Some(delimiter), sample.encoding, &check)?;
    snapshot.compare(&check)?;
    Ok(Preview::Ready(
        Format::Csv {
            delimiter,
            encoding: sample.encoding,
        },
        table,
    ))
}

pub fn excel(
    file: &SelectedFile,
    chosen: Option<&str>,
    control: &WaitControl,
    deadline: Deadline,
) -> Result<Preview, ReadError> {
    let check = || check_budget(control, deadline);
    let snapshot = file.share()?.capture_with(&check)?;
    let preview = sheets(&snapshot.bytes, chosen, &check);
    snapshot.compare(&check)?;
    preview
}

fn sheets(bytes: &[u8], chosen: Option<&str>, check: &Check<'_>) -> Result<Preview, ReadError> {
    if let Some(sheet) = chosen {
        let table = workbook::sheet(bytes, sheet, None, check)?;
        return Ok(Preview::Ready(
            Format::Excel {
                sheet: sheet.to_owned(),
            },
            table,
        ));
    }
    let worksheets = workbook::sheet_names(bytes, check)?;
    let mut found = None;
    let mut options = Vec::new();
    for sheet in worksheets {
        match workbook::populated_sheet(bytes, &sheet.name, None, check) {
            Ok(None) => continue,
            Ok(Some(table)) if options.is_empty() => found = Some(Ok(table)),
            Ok(Some(_)) | Err(ReadError::InvalidHeader) if !options.is_empty() => {
                // Only the first candidate's data is needed for auto-selection.
                found = None;
            }
            Err(ReadError::InvalidHeader) => found = Some(Err(ReadError::InvalidHeader)),
            Err(error) => return Err(error),
            Ok(Some(_)) => unreachable!(),
        }
        options.push(sheet.name);
    }
    if options.len() > 1 {
        return Ok(Preview::ChooseSheet(options));
    }
    let table = found.ok_or(ReadError::InvalidHeader)??;
    let sheet = options.pop().ok_or(ReadError::MissingSheet)?;
    Ok(Preview::Ready(Format::Excel { sheet }, table))
}
