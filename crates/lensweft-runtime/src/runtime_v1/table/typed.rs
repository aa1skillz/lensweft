//! Sort and Filter version 2: cells compared as Text, Number or Date, as the
//! step itself says. A cell that is no such value is never dropped and never
//! compared in another way. It is counted for the run report.
use super::{caption, like, split, Columns, Failure};
use crate::csv::{DataTable, Row};
use crate::portable_date::runtime_v1::parse_format::Pattern;
use crate::runtime_v1::{KeyCells, Value};
use lensweft_editor::workflow::{
    column_identity::SortDirection,
    typed_table::{
        CellCompare, ExactNumber, MatchingRows, NumberFormat, RuleMatch, RuleOperator, RuleValue,
        TypedTableConfig,
    },
};
use lensweft_editor::{Date, Id, Scalar};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashSet;
use unicase::UniCase;

/// A step of version 2 with the name of each column it uses.
pub(super) struct Typed {
    config: TypedTableConfig,
    names: Vec<String>,
}

/// Year, month and day, in the order of the calendar.
type Day = (u16, u8, u8);

/// A comparison that is ready to read cells.
#[derive(Clone, Copy)]
enum Reader {
    Exact,
    IgnoreCase,
    Number(NumberFormat),
    Date(Pattern),
}

impl Reader {
    fn new(compare: CellCompare) -> Result<Self, Failure> {
        Ok(match compare {
            CellCompare::Text { ignore_case: false } => Self::Exact,
            CellCompare::Text { ignore_case: true } => Self::IgnoreCase,
            CellCompare::Number(format) => Self::Number(format),
            CellCompare::Date(pattern) => Self::Date(Pattern::token(pattern.as_str())?),
        })
    }

    fn day(pattern: Pattern, cell: &str) -> Option<Day> {
        pattern.parse(cell).map(Date::components)
    }

    /// A rough rank of a cell, read once before sorting: no cell stands after
    /// one of a greater rank. Cells of one rank still have to be compared.
    /// The last rank is for the cells that do not fit.
    fn rank(self, direction: SortDirection, cell: &str) -> u64 {
        const LAST: u64 = u64::MAX >> 1;
        // The first bytes of a text as a number.
        let start = |text: &str| {
            let bytes = text.bytes().chain(std::iter::repeat(0)).take(8);
            bytes.fold(0, |rank, byte| rank << 8 | u64::from(byte)) >> 1
        };
        let rank = match self {
            Self::Exact => Some(start(cell)),
            Self::IgnoreCase => {
                // Folding never makes a character shorter than one byte.
                let end = cell.char_indices().nth(8).map_or(cell.len(), |(at, _)| at);
                Some(start(&folded(&cell[..end])))
            }
            Self::Number(format) => ExactNumber::parse(format, cell).map(|number| number.rank()),
            Self::Date(pattern) => Self::day(pattern, cell).map(|(year, month, day)| {
                u64::from(year) << 16 | u64::from(month) << 8 | u64::from(day)
            }),
        };
        match (rank, direction) {
            (Some(rank), SortDirection::Asc) => rank,
            (Some(rank), SortDirection::Desc) => LAST - rank,
            (None, _) => u64::MAX,
        }
    }

    /// Cells that fit come first in both directions; the others are equal.
    fn order(self, direction: SortDirection, a: &str, b: &str) -> Ordering {
        fn both<T: Ord>(direction: SortDirection, a: Option<T>, b: Option<T>) -> Ordering {
            match (a, b) {
                (Some(a), Some(b)) => match direction {
                    SortDirection::Asc => a.cmp(&b),
                    SortDirection::Desc => b.cmp(&a),
                },
                (a, b) => b.is_some().cmp(&a.is_some()),
            }
        }
        match self {
            Self::Exact => both(direction, Some(a), Some(b)),
            Self::IgnoreCase => {
                let (a, b) = different_ends(a, b);
                both(direction, Some(UniCase::new(a)), Some(UniCase::new(b)))
            }
            Self::Number(format) => both(
                direction,
                ExactNumber::parse(format, a),
                ExactNumber::parse(format, b),
            ),
            Self::Date(pattern) => both(direction, Self::day(pattern, a), Self::day(pattern, b)),
        }
    }
}

/// The values of a rule in the form its cells are compared in. The values of
/// "is one of" are sorted, so that a long list costs little.
enum Test<'v> {
    /// Only whether the cell is empty.
    Empty(bool),
    Exact(Vec<&'v str>),
    IgnoreCase(Vec<UniCase<&'v str>>),
    /// Look for this part. The part and the cell are folded alike.
    Part {
        ignore_case: bool,
        part: String,
    },
    Number(NumberFormat, Vec<ExactNumber<'v>>),
    Date(Pattern, Vec<Day>),
}

struct Rule<'v> {
    column: usize,
    operator: RuleOperator,
    test: Test<'v>,
}

fn compares<T: Ord>(operator: RuleOperator, cell: &T, values: &[T]) -> bool {
    let first = &values[0];
    match operator {
        RuleOperator::Is => cell == first,
        RuleOperator::IsNot => cell != first,
        RuleOperator::Less => cell < first,
        RuleOperator::AtMost => cell <= first,
        RuleOperator::Greater => cell > first,
        RuleOperator::AtLeast => cell >= first,
        RuleOperator::Between => first <= cell && cell <= &values[1],
        RuleOperator::OneOf => values.binary_search(cell).is_ok(),
        // The other operators have tests of their own.
        _ => false,
    }
}

/// Both texts without the characters they have in common at the start. Folding
/// takes each character alone, so equal ones do not need it.
fn different_ends<'t>(a: &'t str, b: &'t str) -> (&'t str, &'t str) {
    // Whole pieces first: long texts often begin alike.
    const PIECE: usize = 8;
    let (pieces, _) = a.as_bytes().as_chunks::<PIECE>();
    let (others, _) = b.as_bytes().as_chunks::<PIECE>();
    let pieces = pieces.iter().zip(others);
    let mut start = PIECE * pieces.take_while(|(a, b)| a == b).count();
    let rest = a.as_bytes()[start..].iter().zip(&b.as_bytes()[start..]);
    start += rest.take_while(|(a, b)| a == b).count();
    while !a.is_char_boundary(start) || !b.is_char_boundary(start) {
        start -= 1;
    }
    (&a[start..], &b[start..])
}

fn folded(text: &str) -> String {
    UniCase::new(text).to_folded_case()
}

impl<'v> Rule<'v> {
    fn new(
        column: usize,
        compare: CellCompare,
        operator: RuleOperator,
        values: &'v [String],
    ) -> Result<Self, Failure> {
        fn list<T: Ord>(operator: RuleOperator, mut values: Vec<T>) -> Vec<T> {
            if operator == RuleOperator::OneOf {
                values.sort_unstable();
            }
            values
        }
        let texts = || values.iter().map(String::as_str);
        let test = match compare {
            _ if operator == RuleOperator::IsEmpty => Test::Empty(true),
            _ if operator == RuleOperator::IsNotEmpty => Test::Empty(false),
            CellCompare::Text { ignore_case } if operator.searches() => {
                // An empty text is part of every cell. The editor refuses it,
                // so it can only come from a variable.
                let part = values.first().filter(|part| !part.is_empty());
                let part = part.ok_or(Failure::EmptyPattern)?;
                Test::Part {
                    ignore_case,
                    part: if ignore_case {
                        folded(part)
                    } else {
                        part.clone()
                    },
                }
            }
            CellCompare::Text { ignore_case: false } => {
                Test::Exact(list(operator, texts().collect()))
            }
            CellCompare::Text { ignore_case: true } => {
                Test::IgnoreCase(list(operator, texts().map(UniCase::new).collect()))
            }
            CellCompare::Number(format) => {
                let numbers = texts().map(|text| ExactNumber::parse(NumberFormat::PLAIN, text));
                let numbers = numbers.collect::<Option<_>>();
                Test::Number(
                    format,
                    list(operator, numbers.ok_or(Failure::InvalidBinding)?),
                )
            }
            CellCompare::Date(pattern) => {
                let days = texts().map(|text| Date::from_wire(text).map(Date::components));
                let days = days.collect::<Option<_>>().ok_or(Failure::InvalidBinding)?;
                Test::Date(Pattern::token(pattern.as_str())?, list(operator, days))
            }
        };
        Ok(Self {
            column,
            operator,
            test,
        })
    }

    /// Whether the rule holds for a cell; None when the cell does not fit.
    fn holds(&self, cell: &str) -> Option<bool> {
        let operator = self.operator;
        Some(match &self.test {
            Test::Empty(empty) => cell.is_empty() == *empty,
            Test::Exact(values) => compares(operator, &cell, values),
            Test::IgnoreCase(values) => compares(operator, &UniCase::new(cell), values),
            Test::Part { ignore_case, part } => {
                let folded = ignore_case.then(|| folded(cell));
                let cell = folded.as_deref().unwrap_or(cell);
                match operator {
                    RuleOperator::Contains => cell.contains(part),
                    RuleOperator::StartsWith => cell.starts_with(part),
                    _ => cell.ends_with(part),
                }
            }
            Test::Number(format, values) => {
                compares(operator, &ExactNumber::parse(*format, cell)?, values)
            }
            Test::Date(pattern, values) => {
                compares(operator, &Reader::day(*pattern, cell)?, values)
            }
        })
    }
}

/// The one column with this exact name, if this comparison can read it.
fn position(table: &DataTable, name: &str, compare: CellCompare) -> Result<usize, Failure> {
    let numbers = matches!(compare, CellCompare::Number(_));
    super::position_of(table, name, |kind| {
        kind == Scalar::Text || numbers && kind == Scalar::Integer
    })
}

impl Typed {
    pub(super) fn admit(config: TypedTableConfig, columns: &Columns) -> Result<Self, Failure> {
        let names = config.columns().into_iter();
        let names = names.map(|(column, _)| caption(columns, column));
        let names = names.collect::<Result<Vec<_>, _>>()?;
        // A column is found by its name, so one name is one key: this keeps
        // the ranks of a sort within the cells of the table.
        let mut seen = HashSet::new();
        if matches!(config, TypedTableConfig::Sort(_)) && !names.iter().all(|n| seen.insert(n)) {
            return Err(Failure::InvalidBinding);
        }
        Ok(Self { names, config })
    }

    pub(super) fn variables(&self) -> Vec<(&Id, Scalar)> {
        self.config.variables()
    }

    pub(super) fn missing_column(&self, table: &DataTable) -> Option<&str> {
        let mut columns = self.names.iter().zip(self.config.columns());
        let missing = columns.find(|(name, (_, by))| position(table, name, *by).is_err());
        missing.map(|(name, _)| name.as_str())
    }

    pub(super) fn evaluate<'v>(
        &self,
        table: &DataTable,
        value: impl Fn(&Id) -> Option<&'v Value>,
        check: &dyn Fn() -> Result<(), Failure>,
    ) -> Result<(DataTable, Vec<KeyCells>), Failure> {
        let columns = self.config.columns();
        let mut cells = Vec::with_capacity(columns.len());
        let mut places = Vec::with_capacity(columns.len());
        for (name, &(_, compare)) in self.names.iter().zip(&columns) {
            places.push(position(table, name, compare)?);
            cells.push(KeyCells {
                column: name.clone(),
                compare,
                empty: 0,
                unfit: 0,
            });
        }
        let table = match &self.config {
            TypedTableConfig::Sort(keys) => {
                let keys = keys
                    .iter()
                    .zip(places)
                    .map(|(key, at)| Ok((at, Reader::new(key.compare)?, key.direction)))
                    .collect::<Result<Vec<_>, Failure>>()?;
                // One rank for each key of each row: at most one for each
                // cell of the table.
                let mut ranks = Vec::with_capacity(table.rows.len() * keys.len());
                for row in &table.rows {
                    check()?;
                    for (&(at, reader, direction), count) in keys.iter().zip(&mut cells) {
                        let cell = &row.cells[at];
                        let rank = reader.rank(direction, cell);
                        count.add(cell, rank != u64::MAX);
                        ranks.push(rank);
                    }
                }
                let order = |&a: &usize, &b: &usize| {
                    let first = keys.len() * a;
                    let second = keys.len() * b;
                    keys.iter()
                        .enumerate()
                        .map(|(key, &(at, reader, direction))| {
                            let ranks = ranks[first + key].cmp(&ranks[second + key]);
                            ranks.then_with(|| {
                                let cell = |row: usize| &table.rows[row].cells[at];
                                reader.order(direction, cell(a), cell(b))
                            })
                        })
                        .find(|order| order.is_ne())
                        .unwrap_or(Ordering::Equal)
                };
                let rows = super::sort::merge_sort((0..table.rows.len()).collect(), check, order)?;
                like(
                    table,
                    rows.into_iter()
                        .map(|row| table.rows[row].clone())
                        .collect(),
                )
            }
            TypedTableConfig::Filter(condition) => {
                let values = condition.rules.iter().map(|rule| {
                    let values = rule.values.iter().map(|given| match given {
                        RuleValue::Literal(text) => Ok(text.clone()),
                        RuleValue::Variable(id) => match value(id) {
                            Some(Value::Text(text)) => Ok(text.clone()),
                            Some(Value::Integer(number)) => Ok(number.to_string()),
                            Some(Value::Date(date)) => Ok(date.to_string()),
                            _ => Err(Failure::MissingValue),
                        },
                    });
                    values.collect::<Result<Vec<_>, _>>()
                });
                let values = values.collect::<Result<Vec<_>, _>>()?;
                let rules = condition.rules.iter().zip(places).zip(&values);
                let rules = rules
                    .map(|((rule, at), values)| Rule::new(at, rule.compare, rule.operator, values))
                    .collect::<Result<Vec<_>, _>>()?;
                let keep = condition.rows == MatchingRows::Keep;
                let counts = RefCell::new(&mut cells);
                let kept = |row: &Row| {
                    let mut counts = counts.borrow_mut();
                    let (mut all, mut any) = (true, false);
                    // Every rule sees every row, so that the counts are of
                    // whole columns.
                    for (rule, count) in rules.iter().zip(counts.iter_mut()) {
                        let cell = &row.cells[rule.column];
                        let holds = rule.holds(cell);
                        count.add(cell, holds.is_some());
                        all &= holds == Some(true);
                        any |= holds == Some(true);
                    }
                    let matches = match condition.rule_match {
                        RuleMatch::All => all,
                        RuleMatch::Any => any,
                    };
                    matches == keep
                };
                split(table, &kept, check)?.0
            }
        };
        Ok((table, cells))
    }
}

impl KeyCells {
    fn add(&mut self, cell: &str, fits: bool) {
        if cell.is_empty() {
            self.empty += 1;
        } else if !fits {
            self.unfit += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_editor::workflow::typed_table::{DatePattern, Separator, DATE_PATTERNS};

    /// A rank only saves time: it never says other than the full comparison.
    #[test]
    fn ranks_agree_with_the_full_comparison() {
        let long = "9".repeat(300);
        let cells = [
            "",
            " ",
            "a",
            "a\0",
            "a\0b",
            "A",
            "aaaaaaaa",
            "aaaaaaaaa",
            "AAAAAAAAB",
            "ß",
            "SS",
            "ẞa",
            "straße 1",
            "STRASSE 2",
            "ΐΐΐΐ",
            "\u{3b9}\u{308}\u{301}",
            "İ",
            "i\u{307}",
            "ı",
            "ﬃ",
            "FFI",
            "Đ",
            "đ",
            "\u{10ffff}",
            "0",
            "-0",
            "-0.00",
            "0.05",
            "0.5",
            "-0.5",
            "-0.05",
            "9",
            "10",
            "-9",
            "-10",
            "1,000",
            "1000.0",
            "12345678901234567",
            "12345678901234568",
            "-12345678901234567",
            "-12345678901234568",
            &long,
            "31/12/1999",
            "01/01/2000",
            "02/01/2000",
            "30/02/2000",
        ];
        let number = NumberFormat::new(Separator::Dot, Some(Separator::Comma)).unwrap();
        for compare in [
            CellCompare::Text { ignore_case: false },
            CellCompare::Text { ignore_case: true },
            CellCompare::Number(number),
            CellCompare::Date(DatePattern::new("dd/MM/yyyy").unwrap()),
        ] {
            let reader = Reader::new(compare).unwrap();
            for direction in [SortDirection::Asc, SortDirection::Desc] {
                for (a, b) in cells.iter().flat_map(|a| cells.iter().map(move |b| (a, b))) {
                    let ranks = reader.rank(direction, a).cmp(&reader.rank(direction, b));
                    let full = reader.order(direction, a, b);
                    assert!(ranks.is_eq() || ranks == full, "{compare:?} {a:?} {b:?}");
                    if matches!(reader, Reader::IgnoreCase) {
                        let (a, b) = match direction {
                            SortDirection::Asc => (a, b),
                            SortDirection::Desc => (b, a),
                        };
                        assert_eq!(full, folded(a).cmp(&folded(b)), "{a:?} {b:?}");
                    }
                }
            }
        }
    }

    /// The editor offers exactly the patterns that Parse Date reads.
    #[test]
    fn date_patterns_are_the_ones_of_parse_date() {
        use crate::portable_date::runtime_v1::parse_format::V1_DATE_PATTERNS;
        assert_eq!(DATE_PATTERNS, V1_DATE_PATTERNS);
    }
}
