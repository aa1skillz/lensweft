//! Compare tables. Plan the full outer join before copying any result cells.
use super::{
    caption, fits, key, position, text, Check, Columns, DataTable, Failure, KeyCells, Read, Row,
    Scalar,
};
use crate::runtime_v1::comparison_snapshot::ComparisonSnapshot;
use crate::runtime_v1::{
    CompareColumnKind, CompareColumnPlace, CompareColumnProblem, CompareSide, CompareSummary,
    ComparedRows, StepNotes, UnreadCells,
};
use lensweft_editor::workflow::typed_join::{
    CompareRows, CompareTables, JoinCompare, LABEL_SEPARATOR,
};
use std::collections::{HashMap, HashSet};

struct Pair {
    names: [String; 2],
    compare: JoinCompare,
}

pub(in crate::runtime_v1::table) struct Compare {
    step: CompareTables,
    pairs: Vec<Pair>,
    columns: Vec<String>,
}

type Reads = Vec<(usize, Read)>;

/// The pairs of all rows, as long as they are few enough to be kept.
struct Pairs {
    rows: Option<Vec<ComparedRows>>,
    most: usize,
}

impl Pairs {
    fn new([left, right]: [&DataTable; 2], most: usize) -> Self {
        let (left, right) = (left.rows.len(), right.rows.len());
        // Every row of both tables is in one of them.
        let fits = left.max(right) <= most;
        Self {
            rows: fits.then(|| Vec::with_capacity((left + right).min(most))),
            most,
        }
    }

    fn add(&mut self, line: Line) {
        self.rows = self.rows.take().filter(|rows| rows.len() < self.most);
        if let Some(rows) = &mut self.rows {
            rows.push(ComparedRows::new(line.left, line.right, line.changed != 0));
        }
    }
}

/// A cell for display only.
fn shortened(cell: &str) -> String {
    let mut short: String = cell.chars().take(100).collect();
    if short.len() != cell.len() {
        short.push('…');
    }
    short
}

/// Keep the first differing character visible when the common prefix is long.
pub(in crate::runtime_v1::table) fn duplicate_spellings(cells: [&str; 2]) -> [String; 2] {
    let common = cells[0]
        .chars()
        .zip(cells[1].chars())
        .take_while(|(a, b)| a == b)
        .count();
    let start = if cells[0] != cells[1] && common >= 100 {
        common - 50
    } else {
        0
    };
    cells.map(|cell| {
        if start == 0 {
            return shortened(cell);
        }
        let mut excerpt = String::from("…");
        let mut chars = cell.chars().skip(start);
        excerpt.extend(chars.by_ref().take(100));
        if chars.next().is_some() {
            excerpt.push('…');
        }
        excerpt
    })
}

#[derive(Clone, Copy)]
struct Line {
    left: Option<usize>,
    right: Option<usize>,
    changed: u16,
}

impl Compare {
    pub(in crate::runtime_v1::table) fn admit(
        step: CompareTables,
        columns: &Columns,
    ) -> Result<Self, Failure> {
        let [left, right] = step.references();
        let rules = step
            .pairs
            .iter()
            .map(|p| p.compare)
            .chain(step.values.iter().map(|v| v.compare));
        let mut pairs = Vec::new();
        for ((l, r), compare) in left.into_iter().zip(right).zip(rules) {
            pairs.push(Pair {
                names: [caption(columns, l)?, caption(columns, r)?],
                compare,
            });
        }
        let keys = &pairs[..step.pairs.len()];
        let mut seen = HashSet::new();
        if !keys.iter().all(|p| seen.insert(&p.names[1])) {
            return Err(Failure::InvalidBinding);
        }
        let columns: Vec<_> = step
            .result_names(keys.iter().map(|p| p.names[0].as_str()))
            .map(str::to_owned)
            .collect();
        if columns.iter().collect::<HashSet<_>>().len() != columns.len() {
            return Err(Failure::ColumnCollision);
        }
        Ok(Self {
            step,
            pairs,
            columns,
        })
    }

    pub(in crate::runtime_v1::table) fn missing_column(
        &self,
        tables: [Option<&DataTable>; 2],
    ) -> Option<(&str, CompareColumnPlace, CompareColumnProblem)> {
        for (index, pair) in self.pairs.iter().enumerate() {
            for (side, table) in [CompareSide::Left, CompareSide::Right]
                .into_iter()
                .zip(tables)
            {
                let Some(table) = table else { continue };
                let name = &pair.names[side as usize];
                let format = pair.compare.sides()[side as usize];
                if position(table, name, format).is_err() {
                    let mut columns = table.columns.iter().filter(|column| *column == name);
                    let problem = match (columns.next(), columns.next()) {
                        (None, _) => CompareColumnProblem::Missing,
                        (_, Some(_)) => CompareColumnProblem::Ambiguous,
                        _ => CompareColumnProblem::Format(format),
                    };
                    let (kind, index) = match index.checked_sub(self.step.pairs.len()) {
                        Some(index) => (CompareColumnKind::Value, index),
                        None => (CompareColumnKind::Match, index),
                    };
                    return Some((name, CompareColumnPlace { kind, side, index }, problem));
                }
            }
        }
        None
    }

    pub(in crate::runtime_v1::table) fn evaluate(
        &self,
        tables: [&DataTable; 2],
        notes: &mut StepNotes,
        check: Check<'_>,
    ) -> Result<DataTable, Failure> {
        let n = self.step.pairs.len();
        let mut reads = [Vec::new(), Vec::new()];
        let mut counts = [Vec::new(), Vec::new()];
        for pair in &self.pairs {
            let parsers = Read::sides(pair.compare)?;
            for side in 0..2 {
                let name = &pair.names[side];
                let compare = pair.compare.sides()[side];
                let at = position(tables[side], name, compare)?;
                reads[side].push((at, parsers[side]));
                counts[side].push(KeyCells {
                    column: name.clone(),
                    compare,
                    empty: 0,
                    unfit: 0,
                });
            }
        }
        let [left, right] = tables;
        let mut summary = CompareSummary::default();
        let mut plan = Vec::new();
        let mut paired = Pairs::new(tables, ComparedRows::MOST);
        let mut size = text(&self.columns);
        let mut include = |line: Line| -> Result<(), Failure> {
            let mut bytes = 0;
            self.cells(tables, &reads, line, |cell| bytes += cell.len());
            self.status(line, |piece| bytes += piece.len());
            size += bytes;
            fits(self.columns.len(), plan.len() + 1, size)?;
            plan.push(line);
            Ok(())
        };
        enum Seen {
            Right(usize),
            Left(usize),
        }
        let mut index = HashMap::new();
        let mut matched = vec![false; right.rows.len()];
        let mut examples = vec![[None, None]; self.pairs.len()];
        let duplicate = |side: usize, first: usize, second: usize, notes: &mut StepNotes| {
            let rows = [first, second].map(|at| &tables[side].rows[at]);
            let mut keys = [Vec::new(), Vec::new()];
            for &(at, _) in &reads[side][..n] {
                let [first, second] = duplicate_spellings(rows.map(|row| row.cells[at].as_str()));
                keys[0].push(first);
                keys[1].push(second);
            }
            notes.duplicate = Some(crate::runtime_v1::DuplicateKeyRows {
                right: side == 1,
                lines: rows.map(|row| row.end_line()),
                keys,
            });
            Failure::DuplicateKey
        };
        for (at, row) in right.rows.iter().enumerate() {
            check()?;
            if let Some(k) = key(row, &reads[1][..n], &mut counts[1][..n]) {
                if let Some(Seen::Right(first)) = index.insert(k, Seen::Right(at)) {
                    return Err(duplicate(1, first, at, notes));
                }
            }
        }
        for (at, row) in left.rows.iter().enumerate() {
            check()?;
            let partner = match key(row, &reads[0][..n], &mut counts[0][..n]) {
                None => None,
                Some(k) => match index.insert(k, Seen::Left(at)) {
                    Some(Seen::Left(first)) => return Err(duplicate(0, first, at, notes)),
                    Some(Seen::Right(partner)) => Some(partner),
                    None => None,
                },
            };
            let mut line = Line {
                left: Some(at),
                right: partner,
                changed: 0,
            };
            if let Some(other) = partner {
                matched[other] = true;
                for i in n..self.pairs.len() {
                    let (a, read_a) = reads[0][i];
                    let (b, read_b) = reads[1][i];
                    let (a, b) = (&row.cells[a], &right.rows[other].cells[b]);
                    let x = read_a.part(a, &mut counts[0][i]);
                    let y = read_b.part(b, &mut counts[1][i]);
                    for (side, cell) in [a, b].into_iter().enumerate() {
                        if counts[side][i].unfit == 1 && examples[i][side].is_none() {
                            examples[i][side] = Some(shortened(cell));
                        }
                    }
                    let equal = match (x, y) {
                        (Some(x), Some(y)) => x == y,
                        (None, None) => {
                            a == b || matches!(self.pairs[i].compare, JoinCompare::Text { .. })
                        }
                        // The same text means something else to each side when
                        // only one of them can read it.
                        _ => false,
                    };
                    if !equal {
                        line.changed |= 1 << (i - n);
                    }
                }
                paired.add(line);
                if line.changed == 0 {
                    summary.same += 1;
                    if self.step.rows == CompareRows::Different {
                        continue;
                    }
                } else {
                    summary.different += 1;
                }
            } else {
                summary.only_left += 1;
                paired.add(line);
            }
            include(line)?;
        }
        drop(index);
        for (at, found) in matched.into_iter().enumerate() {
            check()?;
            if !found {
                summary.only_right += 1;
                let line = Line {
                    left: None,
                    right: Some(at),
                    changed: 0,
                };
                paired.add(line);
                include(line)?;
            }
        }
        fits(self.columns.len(), plan.len(), size)?;
        summary.pairs = paired.rows.map(Into::into);
        let pairs = self.pairs.iter().enumerate().map(|(i, pair)| {
            let label = if i < n {
                pair.names[0].clone()
            } else {
                self.step.values[i - n].label.clone()
            };
            (label, pair.compare, [reads[0][i].0, reads[1][i].0])
        });
        let mut export = ComparisonSnapshot::new(tables, pairs, n);
        let mut rows = Vec::with_capacity(plan.len());
        for line in plan {
            check()?;
            let mut cells = Vec::with_capacity(self.columns.len());
            self.cells(tables, &reads, line, |cell| cells.push(cell.to_owned()));
            let mut status = String::new();
            self.status(line, |piece| status.push_str(piece));
            cells.push(status);
            let source = line.left.map_or_else(
                || &right.rows[line.right.expect("right-only row")],
                |at| &left.rows[at],
            );
            match (line.left, line.right) {
                (Some(_), None) => export.add_alone(0, source),
                (None, Some(_)) => export.add_alone(1, source),
                _ => {}
            }
            rows.push(Row {
                line: source.line,
                cells: cells.into(),
            });
            summary.changed.push(line.changed);
        }
        for (i, sides) in examples.into_iter().enumerate() {
            for (side, example) in sides.into_iter().enumerate() {
                let Some(example) = example else { continue };
                let count = &counts[side][i];
                if summary.unread.iter().any(|kept| {
                    kept.side == side
                        && kept.column == count.column
                        && kept.compare == count.compare
                }) {
                    continue;
                }
                summary.unread.push(UnreadCells {
                    side,
                    column: count.column.clone(),
                    compare: count.compare,
                    count: count.unfit,
                    example,
                });
            }
        }
        let [a, b] = counts;
        notes.cells = a
            .into_iter()
            .zip(b)
            .take(n)
            .flat_map(|(a, b)| [a, b])
            .collect();
        notes.right_alone = Some(summary.only_right);
        summary.snapshot = Some(export.into());
        notes.compare = Some(summary);
        Ok(DataTable {
            columns: self.columns.clone(),
            kinds: vec![Scalar::Text; self.columns.len()],
            rows,
        })
    }

    fn cells(
        &self,
        tables: [&DataTable; 2],
        reads: &[Reads; 2],
        line: Line,
        mut emit: impl FnMut(&str),
    ) {
        let row = [line.left, line.right];
        let cell = |side: usize, i: usize| {
            row[side].map_or("", |at| {
                tables[side].rows[at].cells[reads[side][i].0].as_str()
            })
        };
        let n = self.step.pairs.len();
        for i in 0..n {
            emit(cell(usize::from(line.left.is_none()), i));
        }
        for i in n..self.pairs.len() {
            emit(cell(0, i));
            emit(cell(1, i));
        }
    }

    fn status(&self, line: Line, mut emit: impl FnMut(&str)) {
        let s = &self.step.status;
        match (line.left, line.right, line.changed) {
            (None, ..) => emit(&s.only_right),
            (_, None, _) => emit(&s.only_left),
            (_, _, 0) => emit(&s.same),
            (_, _, mask) => {
                let mut separator = "";
                for (i, value) in self.step.values.iter().enumerate() {
                    if mask & (1 << i) != 0 {
                        emit(separator);
                        emit(&value.label);
                        separator = LABEL_SEPARATOR;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime_v1::StepCells;
    use lensweft_editor::{
        workflow::{
            column_identity::ColumnRef,
            typed_join::{CompareStatus, CompareValue, JoinPair},
        },
        Id,
    };
    use lensweft_wait::WaitError;
    use std::cell::Cell;

    fn fixture() -> Compare {
        let column = |table: &str, serial: usize, name: &str| {
            ColumnRef::new(
                Id::new(table).unwrap(),
                "p".into(),
                "s".into(),
                "r".into(),
                format!("column_p_{serial:016x}:{name}"),
            )
            .unwrap()
        };
        let compare = JoinCompare::Text {
            ignore_case: false,
            ignore_spaces: false,
            normalize_nfc: false,
            ignore_leading_zeros: false,
        };
        let step = CompareTables {
            pairs: vec![JoinPair {
                left: column("a", 1, "key"),
                right: column("b", 1, "key"),
                compare,
            }],
            values: (0..16)
                .map(|i| CompareValue {
                    left: column("a", 2, "v"),
                    right: column("b", 2, "v"),
                    compare,
                    label: format!("v{i}"),
                    left_name: format!("a{i}"),
                    right_name: format!("b{i}"),
                })
                .collect(),
            rows: CompareRows::All,
            status: CompareStatus {
                name: "status".into(),
                only_left: "A".into(),
                only_right: "B".into(),
                same: "same".into(),
            },
        };
        step.check().unwrap();
        Compare::admit(step, &[]).unwrap()
    }

    fn table(count: usize) -> DataTable {
        DataTable {
            columns: vec!["key".into(), "v".into()],
            kinds: vec![Scalar::Text; 2],
            rows: (0..count)
                .map(|line| Row {
                    line,
                    cells: [line.to_string(), "amount".into()].into(),
                })
                .collect(),
        }
    }

    fn workbook_inputs() -> Compare {
        use lensweft_editor::workflow::typed_table::NumberFormat;
        let mut step = fixture().step;
        step.values.truncate(2);
        step.values[0].compare = JoinCompare::Number {
            left: NumberFormat::PLAIN,
            right: NumberFormat::PLAIN,
        };
        let note = |table| {
            ColumnRef::new(
                Id::new(table).unwrap(),
                "p".into(),
                "s".into(),
                "r".into(),
                "column_p_0000000000000003:note".into(),
            )
            .unwrap()
        };
        step.values[1].left = note("a");
        step.values[1].right = note("b");
        Compare::admit(step, &[]).unwrap()
    }

    fn workbook_fixture(side: usize, seed: usize) -> DataTable {
        let rows = (0..12)
            .filter(|id| (id + seed) % 4 != side)
            .map(|id| {
                let amount = id * 100 + seed + side * (id % 3);
                let note = if side == 0 {
                    "=1+2"
                } else {
                    "<Đã đi & về>"
                };
                Row {
                    line: id + 2,
                    cells: [
                        format!("{id:04}"),
                        format!("{}.{:02}", amount / 100, amount % 100),
                        note.to_owned(),
                        format!("_x0041_ · {side}/{id}"),
                    ]
                    .into(),
                }
            })
            .collect();
        DataTable {
            columns: ["key", "v", "note", "unused"].map(str::to_owned).into(),
            kinds: vec![Scalar::Text; 4],
            rows,
        }
    }

    #[test]
    fn comparison_workbook_reads_back_every_generated_result_cell() {
        use crate::table_file::{write_comparison_workbook, ComparisonWorkbook, WorkbookLanguage};
        use calamine::{Data, Reader as _, Xlsx};
        use std::{io::Cursor, time::UNIX_EPOCH};

        let step = workbook_inputs();
        for seed in 0..13 {
            let [first, second] = [0, 1].map(|side| workbook_fixture(side, seed));
            let mut notes = StepNotes::default();
            let result = step
                .evaluate([&first, &second], &mut notes, &|| Ok(()))
                .unwrap();
            let summary = notes.compare.as_ref().unwrap();
            let write = || {
                let mut bytes = Cursor::new(Vec::new());
                write_comparison_workbook(
                    &result,
                    summary,
                    ComparisonWorkbook {
                        names: ["Tệp A", "Tệp B"],
                        started: UNIX_EPOCH,
                        utc_offset_seconds: Some(7 * 3600),
                        earlier: false,
                        partial: false,
                        language: WorkbookLanguage::English,
                    },
                    &mut bytes,
                    &|| Ok(()),
                )
                .unwrap();
                bytes.into_inner()
            };
            let bytes = write();
            assert_eq!(bytes, write());
            let mut book = Xlsx::new(Cursor::new(&bytes)).unwrap();
            assert_eq!(
                book.sheet_names(),
                ["Summary", "Differences", "Only in Tệp A", "Only in Tệp B"]
            );
            let summary_sheet = book.worksheet_range("Summary").unwrap();
            let started = summary_sheet
                .rows()
                .find(|row| row[0] == Data::String("Run started (UTC+07:00)".into()))
                .unwrap();
            let Data::DateTime(date) = &started[1] else {
                panic!("expected an Excel date-time");
            };
            assert_eq!(date.as_f64(), 25_569.291_666_67);
            assert_eq!(
                summary_sheet.rows().next().unwrap()[0],
                Data::String("Comparison · Tệp A ↔ Tệp B".into())
            );
            assert_eq!(
                summary_sheet
                    .rows()
                    .skip(1)
                    .take(4)
                    .filter(|row| { matches!(row[1], Data::Float(_)) })
                    .count(),
                4
            );
            assert_eq!(
                summary_sheet
                    .rows()
                    .filter(|row| row[1] == Data::String("unused".into()))
                    .count(),
                2
            );
            let numbers = |value: &str| Data::Float(value.parse().unwrap());
            let texts = |value: &str| Data::String(value.to_owned());
            let diff_sheet = book.worksheet_range("Differences").unwrap();
            let differences: Vec<_> = result
                .rows
                .iter()
                .zip(&summary.changed)
                .filter(|(_, mask)| **mask != 0)
                .map(|(row, _)| {
                    let row = &row.cells;
                    let key = row[0].parse::<usize>().unwrap();
                    [
                        texts(&row[0]),
                        numbers(&row[1]),
                        numbers(&row[2]),
                        Data::Float((key % 3) as f64 / 100.0),
                        texts(&row[3]),
                        texts(&row[4]),
                    ]
                })
                .collect();
            assert_eq!(diff_sheet.rows().skip(1).collect::<Vec<_>>(), differences);
            for (data, other, sheet) in [
                (&first, &second, "Only in Tệp A"),
                (&second, &first, "Only in Tệp B"),
            ] {
                let range = book.worksheet_range(sheet).unwrap();
                let alone: Vec<_> = data
                    .rows
                    .iter()
                    .filter(|row| {
                        !other
                            .rows
                            .iter()
                            .any(|candidate| candidate.cells[0] == row.cells[0])
                    })
                    .map(|row| {
                        let row = &row.cells;
                        [
                            texts(&row[0]),
                            numbers(&row[1]),
                            texts(&row[2]),
                            texts(&row[3]),
                        ]
                    })
                    .collect();
                assert_eq!(range.rows().skip(1).collect::<Vec<_>>(), alone);
            }
            assert!(book.worksheet_formula("Differences").unwrap().is_empty());
            assert!(book.worksheet_formula("Only in Tệp A").unwrap().is_empty());
        }
    }

    #[test]
    fn comparison_workbook_summary_reports_unread_values_from_the_run() {
        use crate::table_file::{write_comparison_workbook, ComparisonWorkbook, WorkbookLanguage};
        use calamine::{Data, Reader as _, Xlsx};
        use std::{io::Cursor, time::UNIX_EPOCH};

        let mut first = workbook_fixture(0, 0);
        first.rows.truncate(1);
        let mut second = workbook_fixture(0, 0);
        second.rows.truncate(1);
        std::sync::Arc::make_mut(&mut first.rows[0].cells)[1] = "1,000".into();
        std::sync::Arc::make_mut(&mut second.rows[0].cells)[1] = "1000".into();
        let mut notes = StepNotes::default();
        let result = workbook_inputs()
            .evaluate([&first, &second], &mut notes, &|| Ok(()))
            .unwrap();
        let summary = notes.compare.as_ref().unwrap();
        assert_eq!(summary.different, 1);
        assert_eq!(summary.unread.len(), 1);
        assert_eq!(summary.unread[0].count, 1);
        assert_eq!(summary.unread[0].side, 0);
        assert_eq!(summary.unread[0].column, "v");

        for (language, sheet, label) in [
            (
                WorkbookLanguage::English,
                "Summary",
                "Values that could not be read in v (A.csv) · Number",
            ),
            (
                WorkbookLanguage::Vietnamese,
                "Tổng quan",
                "Giá trị không đọc được ở cột v (A.csv) · Số",
            ),
        ] {
            let mut bytes = Cursor::new(Vec::new());
            write_comparison_workbook(
                &result,
                summary,
                ComparisonWorkbook {
                    names: ["A.csv", "B.csv"],
                    started: UNIX_EPOCH,
                    utc_offset_seconds: None,
                    earlier: false,
                    partial: false,
                    language,
                },
                &mut bytes,
                &|| Ok(()),
            )
            .unwrap();
            let mut workbook = Xlsx::new(bytes).unwrap();
            let range = workbook.worksheet_range(sheet).unwrap();
            let count_rows: Vec<_> = range
                .rows()
                .filter(|row| {
                    matches!(&row[0], Data::String(text)
                        if text.starts_with("Values that could not be read")
                            || text.starts_with("Giá trị không đọc được"))
                })
                .collect();
            assert_eq!(
                count_rows,
                [&[Data::String(label.into()), Data::Float(1.0)]]
            );
        }
    }

    #[test]
    fn large_comparison_workbook_is_refused_before_accessing_output() {
        use crate::{
            limits::Quantity,
            table_file::{
                write_comparison_workbook, ComparisonWorkbook, SheetError, WorkbookLanguage,
            },
        };
        use lensweft_editor::workflow::typed_table::NumberFormat;
        use std::{io::Cursor, time::UNIX_EPOCH};

        let clock = std::time::Instant::now();
        let mut step = workbook_inputs().step;
        step.values.truncate(1);
        step.pairs[0].compare = JoinCompare::Number {
            left: NumberFormat::PLAIN,
            right: NumberFormat::PLAIN,
        };
        let step = Compare::admit(step, &[]).unwrap();
        let columns: Vec<_> = ["key".into(), "v".into()]
            .into_iter()
            .chain((1..=17).map(|i| format!("Text {i}")))
            .collect();
        let kinds = vec![Scalar::Text; columns.len()];
        let second = DataTable {
            columns: columns.clone(),
            kinds: kinds.clone(),
            rows: Vec::new(),
        };
        let first = DataTable {
            columns,
            kinds,
            rows: (1..=100_000)
                .map(|i| Row {
                    line: i + 1,
                    cells: [i.to_string(), "1000".into()]
                        .into_iter()
                        .chain((0..17).map(|_| "abcdefghijklmno".to_owned()))
                        .collect(),
                })
                .collect(),
        };
        let mut notes = StepNotes::default();
        let result = step
            .evaluate([&first, &second], &mut notes, &|| Ok(()))
            .unwrap();
        let summary = notes.compare.as_ref().unwrap();
        assert_eq!(summary.only_left, 100_000);
        assert_eq!(summary.only_right, 0);

        let build = clock.elapsed();
        let mut output = Cursor::new(b"keep".to_vec());
        let clock = std::time::Instant::now();
        let export = write_comparison_workbook(
            &result,
            summary,
            ComparisonWorkbook {
                names: ["A.csv", "B.csv"],
                started: UNIX_EPOCH,
                utc_offset_seconds: None,
                earlier: false,
                partial: false,
                language: WorkbookLanguage::English,
            },
            &mut output,
            &|| Ok(()),
        );
        eprintln!(
            "Build and compare: {build:?}. Export: {:?}.",
            clock.elapsed()
        );
        assert!(matches!(export, Err(SheetError::OverLimit(excess))
            if excess.what == Quantity::DecodedBytes && excess.limit == 128 * 1024 * 1024));
        assert_eq!(output.position(), 0);
        assert_eq!(output.into_inner(), b"keep");
    }

    #[test]
    fn comparison_workbook_golden_parts_and_disclosed_cut() {
        use crate::table_file::{write_comparison_workbook, ComparisonWorkbook, WorkbookLanguage};
        use std::{
            io::{Cursor, Read},
            time::UNIX_EPOCH,
        };
        use zip::ZipArchive;

        let [first, second] = [0, 1].map(|side| workbook_fixture(side, 2));
        let mut notes = StepNotes::default();
        let output = workbook_inputs()
            .evaluate([&first, &second], &mut notes, &|| Ok(()))
            .unwrap();
        let mut summary = notes.compare.unwrap();
        std::sync::Arc::make_mut(summary.snapshot.as_mut().unwrap()).cut();
        let mut bytes = Cursor::new(Vec::new());
        write_comparison_workbook(
            &output,
            &summary,
            ComparisonWorkbook {
                names: ["Tệp A.xlsx", "Tệp B.csv"],
                started: UNIX_EPOCH,
                utc_offset_seconds: Some(7 * 3600),
                earlier: true,
                partial: true,
                language: WorkbookLanguage::Vietnamese,
            },
            &mut bytes,
            &|| Ok(()),
        )
        .unwrap();
        let mut book = ZipArchive::new(bytes).unwrap();
        assert_eq!(book.len(), 7);
        let mut xml = |path: &str| {
            let mut text = String::new();
            book.by_name(path)
                .unwrap()
                .read_to_string(&mut text)
                .unwrap();
            text
        };
        assert_eq!(
            xml("xl/workbook.xml"),
            concat!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
                r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
                r#"<bookViews><workbookView/></bookViews><sheets><sheet name="Tổng quan" sheetId="1" r:id="rId1"/><sheet name="Khác biệt" sheetId="2" r:id="rId2"/></sheets></workbook>"#,
            )
        );
        let summary_xml = xml("xl/worksheets/sheet1.xml");
        assert!(summary_xml.contains("Kết quả của lượt chạy trước · Lượt chạy một phần · Một số dòng nguồn không được giữ lại"));
        assert!(summary_xml.contains("So sánh · Tệp A.xlsx ↔ Tệp B.csv"));
        assert!(summary_xml.contains("Bắt đầu lượt chạy (UTC+07:00)"));
        assert!(summary_xml.contains("Cột được so sánh · v</t>"));
        assert!(summary_xml.contains(
            r#"<hyperlinks><hyperlink ref="A3" location="'Khác biệt'!A1"/></hyperlinks>"#
        ));
        assert!(!summary_xml.contains(r#"ref="A4" location="#));
        assert!(!summary_xml.contains(r#"ref="A5" location="#));
        assert!(xml("xl/styles.xml").contains(r#"formatCode="+0;-0;0""#));
        let differences = xml("xl/worksheets/sheet2.xml");
        assert!(differences.contains(
            r#"<pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/>"#
        ));
        assert!(differences.contains(r#"<autoFilter ref="A1:F7"/>"#));
        assert!(differences.contains(
            r#"<c r="E2" s="3" t="inlineStr"><is><t xml:space="preserve">=1+2</t></is></c>"#
        ));
        assert!(differences.contains("Tệp B − Tệp A"));
        assert!(!differences.contains("<f>"));
    }

    #[test]
    fn stop_during_index_planning_or_copy_never_publishes() {
        let step = fixture();
        let data = table(50);
        for at in [25, 75, 125, 175] {
            let calls = Cell::new(0);
            let mut notes = StepNotes::default();
            let result = step.evaluate([&data, &data], &mut notes, &|| {
                calls.set(calls.get() + 1);
                if calls.get() == at {
                    Err(Failure::Wait(WaitError::Stopped))
                } else {
                    Ok(())
                }
            });
            assert!(matches!(result, Err(Failure::Wait(WaitError::Stopped))));
            assert_eq!(calls.get(), at);
            assert!(notes.compare.is_none());
        }
    }

    #[test]
    fn more_rows_than_the_limit_keep_no_pairs() {
        let line = |left, right| Line {
            left,
            right,
            changed: 0,
        };
        let [three, two] = [table(3), table(2)];
        let mut pairs = Pairs::new([&three, &two], 4);
        for at in 0..3 {
            pairs.add(line(Some(at), None));
        }
        pairs.add(line(None, Some(0)));
        assert_eq!(pairs.rows.as_ref().unwrap().len(), 4);
        // One more, and what was there is given back too.
        pairs.add(line(None, Some(1)));
        assert!(pairs.rows.is_none());
        pairs.add(line(None, Some(1)));
        assert!(pairs.rows.is_none());
        assert!(Pairs::new([&three, &two], 2).rows.is_none());
        assert!(Pairs::new([&two, &three], 2).rows.is_none());
    }

    #[test]
    fn a_run_keeps_the_pairs_of_its_latest_comparisons() {
        let summary = |rows: usize| {
            let pair = ComparedRows::new(Some(0), Some(0), false);
            Some(CompareSummary {
                pairs: Some(vec![pair; rows].into()),
                ..CompareSummary::default()
            })
        };
        let part = |tenths: usize| ComparedRows::MOST / 10 * tenths;
        // Each run: the step, its rows, and which steps have their pairs then.
        type Runs = Vec<(&'static str, usize, Vec<bool>)>;
        let cases: [Runs; 3] = [
            vec![
                ("one", part(5), vec![true]),
                ("two", part(5), vec![true, true]),
                // Again in the next round of a loop: it takes its own place.
                ("two", part(5), vec![true, true]),
                ("three", 1, vec![false, true, true]),
                ("three", part(10), vec![false, false, true]),
            ],
            // The oldest goes first, also when a newer one would do alone.
            vec![
                ("one", part(4), vec![true]),
                ("two", part(5), vec![true, true]),
                ("three", part(6), vec![false, false, true]),
            ],
            // The first step ran again, so the second one is the oldest now.
            vec![
                ("one", part(5), vec![true]),
                ("two", part(5), vec![true, true]),
                ("one", part(5), vec![true, true]),
                ("three", 1, vec![true, false, true]),
            ],
        ];
        for runs in cases {
            let mut steps = Vec::new();
            for (node, rows, left) in runs {
                StepCells::add(
                    &mut steps,
                    &Id::new(node).unwrap(),
                    Vec::new(),
                    summary(rows),
                    None,
                );
                let kept = steps.iter().map(|step| {
                    let summary = step.compare.as_ref().unwrap();
                    summary.pairs.is_some()
                });
                assert_eq!(kept.collect::<Vec<_>>(), left, "{node} {rows}");
            }
        }
    }

    #[test]
    fn a_summary_says_how_many_pairs_it_has_and_not_which() {
        let pair = ComparedRows::new(Some(7), Some(9), true);
        let summary = CompareSummary {
            different: 1_000,
            changed: vec![1; 1_000],
            pairs: Some(vec![pair; 1_000].into()),
            ..CompareSummary::default()
        };
        let words = format!("{summary:?}");
        assert!(words.contains("pairs: Some(1000)"), "{words}");
        assert!(words.len() < 200, "{words}");
    }

    #[test]
    fn a_pair_takes_eight_bytes_and_keeps_its_places() {
        assert_eq!(size_of::<ComparedRows>(), 8);
        let last = Some(ComparedRows::MOST - 1);
        for (left, right, differs) in [
            (Some(0), Some(0), false),
            (last, last, true),
            (last, None, false),
            (None, last, false),
        ] {
            let pair = ComparedRows::new(left, right, differs);
            let kept = (pair.left(), pair.right(), pair.differs());
            assert_eq!(kept, (left, right, differs));
        }
    }

    #[test]
    fn too_many_result_cells_or_bytes_fail_during_planning() {
        let step = fixture();
        let empty = table(0);
        let mut wide = table(1);
        wide.rows[0].cells = ["0".to_owned(), "x".repeat(2 * 1024 * 1024)].into();
        for data in [wide, table(60_000)] {
            let calls = Cell::new(0);
            let mut notes = StepNotes::default();
            let result = step.evaluate([&data, &empty], &mut notes, &|| {
                calls.set(calls.get() + 1);
                Ok(())
            });
            assert!(matches!(result, Err(Failure::OverLimit(_))));
            assert!(notes.compare.is_none());
            assert!(calls.get() <= data.rows.len());
        }
    }
}
