//! What is in one column of a finished table, for the eye only. Everything is
//! counted over all rows. It holds places of rows and no text of a cell.
use super::typed::{ordered, reads, Day, Reader};
use super::{typed_join::text_part, Failure};
use crate::csv::DataTable;
use crate::runtime_v1::{KeyCells, ViewOrderError};
use lensweft_editor::workflow::{
    column_identity::SortDirection,
    typed_table::{CellCompare, NumberFormat, Separator},
};
use lensweft_wait::WaitError;

/// The most rows that [`ColumnSummary::unfit_rows`] and `common` name.
pub const SUMMARY_EXAMPLES: usize = 5;
pub const SUMMARY_BARS: usize = 10;

/// Rows are positions in `DataTable::rows`. A value counts as one when the
/// chosen comparison calls its cells equal: `7` and `7.0` are one number.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ColumnSummary {
    pub rows: usize,
    /// Cells without any text.
    pub empty: usize,
    /// Other cells that are not such a number or date.
    pub unfit: usize,
    /// The first rows with such a cell.
    pub unfit_rows: Vec<usize>,
    /// Cells that Join and Group compare as if spaces were removed: a space at
    /// an end, more than one between words, or one of another kind, such as a
    /// line break. Only counted when the column is read as text.
    pub extra_spaces: usize,
    /// How many different values there are. This and the rest leave out the
    /// empty and the unfit cells.
    pub different: usize,
    /// A row with each of the most frequent values and how often it is there,
    /// the most frequent first.
    pub common: Vec<(usize, usize)>,
    /// The row with the smallest value, the middle one and the largest one.
    /// The middle one is a real cell: the lower one of two.
    pub range: Option<[usize; 3]>,
    /// How many values lie in each of ten equal parts between the smallest and
    /// the largest number or date. For a picture: the borders are rounded.
    /// None for text, for one value only, and for numbers without a picture.
    pub bars: Option<[usize; SUMMARY_BARS]>,
}

/// Days since a fixed day, for the distance between two dates.
fn day_number((year, month, day): Day) -> f64 {
    // The year begins in March, so that the leap day is its last one.
    let (year, month) = match month {
        1 | 2 => (i32::from(year) - 1, i32::from(month) + 9),
        _ => (i32::from(year), i32::from(month) - 3),
    };
    let leap_days = year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    f64::from(365 * year + leap_days + (153 * month + 2) / 5 + i32::from(day))
}

/// A number that is known to have this format, rounded.
fn rounded(format: NumberFormat, cell: &str) -> Option<f64> {
    let group = format.group().map(sign);
    let digits = cell.chars().filter(|&c| Some(c) != group);
    let plain = digits.map(|c| if c == sign(format.decimal()) { '.' } else { c });
    let number = plain.collect::<String>().parse::<f64>().ok()?;
    number.is_finite().then_some(number)
}

fn sign(separator: Separator) -> char {
    match separator {
        Separator::Dot => '.',
        Separator::Comma => ',',
    }
}

/// Look at one column by the rules of Sort version 2; nothing is guessed from
/// the cells. `stopped` is asked at every row and regularly in between. A
/// large table takes noticeable time: call it in the background.
pub fn column_summary(
    table: &DataTable,
    column: usize,
    compare: CellCompare,
    stopped: &dyn Fn() -> bool,
) -> Result<ColumnSummary, ViewOrderError> {
    let kind = table.kinds.get(column).ok_or(ViewOrderError::Column)?;
    if !reads(compare, *kind) {
        return Err(ViewOrderError::Column);
    }
    let reader = Reader::new(compare).map_err(|_| ViewOrderError::Column)?;
    let check = || {
        if stopped() {
            Err(Failure::Wait(WaitError::Stopped))
        } else {
            Ok(())
        }
    };
    let pause = || check().map_err(|_| ViewOrderError::Stopped);
    let cell = |row: usize| table.rows[row].cells[column].as_str();
    let mut cells = [KeyCells {
        column: String::new(),
        compare,
        empty: 0,
        unfit: 0,
    }];
    let keys = [(column, reader, SortDirection::Asc)];
    let mut rows =
        ordered(table, &keys, &mut cells, &check).map_err(|_| ViewOrderError::Stopped)?;
    // The empty and the unfit cells keep the order of the table.
    let mut found = ColumnSummary {
        rows: rows.len(),
        ..ColumnSummary::default()
    };
    let mut values = Vec::with_capacity(rows.len());
    for row in rows.drain(..) {
        pause()?;
        if cell(row).is_empty() {
            found.empty += 1;
        } else if !reader.fits(cell(row)) {
            found.unfit += 1;
            if found.unfit_rows.len() < SUMMARY_EXAMPLES {
                found.unfit_rows.push(row);
            }
        } else {
            if matches!(compare, CellCompare::Text { .. })
                && text_part(cell(row), false, true) != cell(row)
            {
                found.extra_spaces += 1;
            }
            values.push(row);
        }
    }
    let (Some(&smallest), Some(&largest)) = (values.first(), values.last()) else {
        return Ok(found);
    };
    found.range = Some([smallest, values[(values.len() - 1) / 2], largest]);

    let place = |row: usize| match reader {
        Reader::Number(format) => rounded(format, cell(row)),
        Reader::Date(pattern) => Reader::day(pattern, cell(row)).map(day_number),
        _ => None,
    };
    let ends = place(smallest).zip(place(largest));
    let ends = ends.filter(|(first, last)| last > first && (last - first).is_finite());
    let mut bars = ends.map(|_| [0; SUMMARY_BARS]);
    let mut start = 0;
    for (at, &row) in values.iter().enumerate() {
        pause()?;
        if let (Some((first, last)), Some(bars), Some(here)) = (ends, bars.as_mut(), place(row)) {
            let part = (here - first) / (last - first) * SUMMARY_BARS as f64;
            // The largest value belongs to the last part.
            bars[(part as usize).min(SUMMARY_BARS - 1)] += 1;
        }
        let next = values.get(at + 1);
        if next.is_none_or(|&next| {
            reader
                .order(SortDirection::Asc, cell(row), cell(next))
                .is_ne()
        }) {
            found.different += 1;
            let count = at + 1 - start;
            let more = found.common.iter().take_while(|(_, other)| *other >= count);
            let rank = more.count();
            if rank < SUMMARY_EXAMPLES {
                found.common.insert(rank, (values[start], count));
                found.common.truncate(SUMMARY_EXAMPLES);
            }
            start = at + 1;
        }
    }
    found.bars = bars;
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::csv::Row;
    use lensweft_editor::{workflow::typed_table::DatePattern, Scalar};
    use std::cell::Cell;

    const EXACT: CellCompare = CellCompare::Text { ignore_case: false };

    fn table<'a>(cells: impl IntoIterator<Item = &'a str>) -> DataTable {
        let rows = cells.into_iter().enumerate().map(|(line, cell)| Row {
            line: line + 2,
            cells: vec!["other".to_owned(), cell.to_owned()].into(),
        });
        DataTable {
            columns: vec!["A".into(), "B".into()],
            kinds: vec![Scalar::Text; 2],
            rows: rows.collect(),
        }
    }

    fn look(cells: &[&str], compare: CellCompare) -> ColumnSummary {
        column_summary(&table(cells.iter().copied()), 1, compare, &|| false).unwrap()
    }

    #[test]
    fn text_is_counted_with_its_spaces_and_most_frequent_values() {
        let cells = [
            "North", "", "South", "north", "South ", "a  b", "North", "South",
        ];
        let found = look(&cells, EXACT);
        assert_eq!((found.rows, found.empty, found.unfit), (8, 1, 0));
        assert_eq!((found.extra_spaces, found.different), (2, 5));
        assert_eq!(found.common, [(0, 2), (2, 2), (4, 1), (5, 1), (3, 1)]);
        assert_eq!((found.range, found.bars), (Some([0, 7, 3]), None));
        let found = look(&cells, CellCompare::Text { ignore_case: true });
        assert_eq!((found.different, found.common[0]), (4, (0, 3)));
    }

    #[test]
    fn numbers_and_dates_name_what_does_not_fit() {
        let german = NumberFormat::new(Separator::Comma, Some(Separator::Dot)).unwrap();
        let cells = ["1.000", "x", "0", "", "1000,0", "99,9", "-", "100", "1.2.3"];
        let found = look(&cells, CellCompare::Number(german));
        assert_eq!((found.empty, found.unfit), (1, 3));
        assert_eq!(found.unfit_rows, [1, 6, 8]);
        assert_eq!((found.different, found.extra_spaces), (4, 0));
        assert_eq!(found.common[0], (0, 2));
        assert_eq!(found.range, Some([2, 7, 4]));
        // 100 begins the second part.
        assert_eq!(found.bars, Some([2, 1, 0, 0, 0, 0, 0, 0, 0, 2]));

        let day = CellCompare::Date(DatePattern::new("dd/MM/yyyy").unwrap());
        let cells = [
            "28/02/2028",
            "01/03/2028",
            "29/02/2028",
            "next week",
            "09/03/2028",
        ];
        let found = look(&cells, day);
        assert_eq!(
            (found.unfit_rows.as_slice(), found.different),
            (&[3][..], 4)
        );
        assert_eq!(found.range, Some([0, 2, 4]));
        // Ten days, one of them the leap day.
        assert_eq!(found.bars, Some([1, 1, 1, 0, 0, 0, 0, 0, 0, 1]));
    }

    #[test]
    fn a_column_without_a_picture_has_no_bars() {
        let plain = CellCompare::Number(NumberFormat::PLAIN);
        let huge = "9".repeat(400);
        for cells in [&["", ""][..], &["7", "7.0"], &["0", &huge], &[]] {
            assert_eq!(look(cells, plain).bars, None);
        }
        assert_eq!(look(&["7", "7.0"], plain).different, 1);
        assert_eq!(look(&["", ""], EXACT).range, None);
        let table = table(["1"]);
        let of = |column| column_summary(&table, column, plain, &|| false);
        assert_eq!(of(2), Err(ViewOrderError::Column));
    }

    /// Every count agrees with one that is made by hand, and Stop ends it soon.
    #[test]
    fn the_counts_agree_with_simple_ones() {
        let cells: Vec<_> = (0..3000_i64)
            .map(|n| match n * 7919 % 101 {
                0 => String::new(),
                1 => "none".to_owned(),
                n => (n % 37 - 9).to_string(),
            })
            .collect();
        let numbers: Vec<i64> = cells.iter().filter_map(|cell| cell.parse().ok()).collect();
        let plain = CellCompare::Number(NumberFormat::PLAIN);
        let table = table(cells.iter().map(String::as_str));
        let found = column_summary(&table, 1, plain, &|| false).unwrap();
        let count = |value: i64| numbers.iter().filter(|&&n| n == value).count();
        let mut sorted = numbers.clone();
        sorted.sort_unstable();
        let shown = |row: usize| cells[row].parse::<i64>().unwrap();
        let middle = sorted[(sorted.len() - 1) / 2];
        assert_eq!(
            found.range.unwrap().map(shown),
            [sorted[0], middle, sorted[sorted.len() - 1]]
        );
        sorted.dedup();
        assert_eq!(found.different, sorted.len());
        let mut counts: Vec<_> = sorted.iter().map(|&n| count(n)).collect();
        counts.sort_unstable_by(|a, b| b.cmp(a));
        for (&(row, times), most) in found.common.iter().zip(&counts) {
            assert_eq!((times, times), (count(shown(row)), *most));
        }
        assert_eq!(found.bars.unwrap().iter().sum::<usize>(), numbers.len());
        assert_eq!(found.empty + found.unfit + numbers.len(), 3000);

        let asked = Cell::new(0);
        let run = |stop_at: usize| {
            asked.set(0);
            let stopped = || {
                asked.set(asked.get() + 1);
                asked.get() == stop_at
            };
            column_summary(&table, 1, plain, &stopped)
        };
        run(0).unwrap();
        let checks = asked.get();
        for stop_at in [1, 3001, 4000, checks] {
            assert_eq!(run(stop_at), Err(ViewOrderError::Stopped));
            assert_eq!(asked.get(), stop_at, "it ends at once");
        }
    }
}
