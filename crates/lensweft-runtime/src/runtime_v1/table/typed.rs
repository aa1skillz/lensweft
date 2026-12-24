//! Sort, Filter and Group version 2: cells compared as Text, Number or Date, as the
//! step itself says. A cell that is no such value is never dropped and never
//! compared in another way. It is counted for the run report.
use super::columns::columns;
use super::typed_group::group;
use super::{caption, like, split, Columns, Failure};
use crate::csv::{DataTable, Row};
use crate::portable_date::runtime_v1::parse_format::Pattern;
use crate::runtime_v1::{KeyCells, StepNotes, Value};
use lensweft_editor::workflow::{
    column_identity::{ColumnRef, SortDirection},
    if_rules::IfRules,
    typed_table::{
        CellCompare, DatePattern, ExactNumber, MatchingRows, NoRow, NumberFormat, RuleMatch,
        RuleOperator, RuleValue, SeveralRows, TypedLookup, TypedRule, TypedTableConfig,
    },
};
use lensweft_editor::{recipe::MAX_BYTES, Date, Id, Scalar};
use lensweft_wait::WaitError;
use std::borrow::Cow;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use unicase::UniCase;

/// A step of version 2 with the name of each column it uses.
pub(super) struct Typed {
    config: TypedTableConfig,
    names: Vec<String>,
}

/// Year, month and day, in the order of the calendar.
pub(super) type Day = (u16, u8, u8);

/// A comparison that is ready to read cells.
#[derive(Clone, Copy)]
pub(super) enum Reader {
    Exact,
    IgnoreCase,
    Number(NumberFormat),
    Date(Pattern),
}

impl Reader {
    /// Whether a cell is such a number or date. Every text fits.
    pub(super) fn fits(self, cell: &str) -> bool {
        match self {
            Self::Exact | Self::IgnoreCase => true,
            Self::Number(format) => ExactNumber::parse(format, cell).is_some(),
            Self::Date(pattern) => Self::day(pattern, cell).is_some(),
        }
    }

    pub(super) fn new(compare: CellCompare) -> Result<Self, Failure> {
        Ok(match compare {
            CellCompare::Text { ignore_case: false } => Self::Exact,
            CellCompare::Text { ignore_case: true } => Self::IgnoreCase,
            CellCompare::Number(format) => Self::Number(format),
            CellCompare::Date(pattern) => Self::Date(Pattern::token(pattern.as_str())?),
        })
    }

    pub(super) fn day(pattern: Pattern, cell: &str) -> Option<Day> {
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
    pub(super) fn order(self, direction: SortDirection, a: &str, b: &str) -> Ordering {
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

pub(super) fn folded(text: &str) -> String {
    UniCase::new(text).to_folded_case()
}

/// A value in the form that rules have for typed ones.
pub(super) fn plain(value: Option<&Value>) -> Result<Cow<'_, str>, Failure> {
    match value {
        Some(Value::Text(text)) => Ok(text.into()),
        Some(Value::Integer(number)) => Ok(number.to_string().into()),
        Some(Value::Date(date)) => Ok(date.to_string().into()),
        _ => Err(Failure::MissingValue),
    }
}

/// Whether the rules of an If hold. They are looked at in their order and only
/// until the answer is clear, so that an earlier one can guard a later one. A
/// value that is no such number or date is no answer, and neither is an empty
/// text to look for: they end the run, and the error names the variable.
pub(in crate::runtime_v1) fn rules_hold<'v>(
    rules: &IfRules,
    value: impl Fn(&Id) -> Option<&'v Value>,
    check: impl Fn() -> Result<(), Failure>,
) -> Result<bool, (Failure, Option<Id>)> {
    // The answer that one rule alone can give.
    let decides = rules.rule_match == RuleMatch::Any;
    for rule in &rules.rules {
        let plainly = |failure| (failure, None);
        check().map_err(plainly)?;
        let given = rule.values.iter().map(|given| match given {
            RuleValue::Literal(text) => Ok(text.clone()),
            RuleValue::Variable(id) => plain(value(id)).map(Cow::into_owned),
        });
        let given = given.collect::<Result<Vec<_>, _>>().map_err(plainly)?;
        let source = value(&rule.source);
        let compare = match (source, rule.compare) {
            // These are no text that somebody wrote in the way of the rule.
            (Some(Value::Integer(_)), CellCompare::Number(_)) => {
                CellCompare::Number(NumberFormat::PLAIN)
            }
            (Some(Value::Date(_)), CellCompare::Date(_)) => DatePattern::new("yyyy-MM-dd")
                .map(CellCompare::Date)
                .ok_or((Failure::InvalidBinding, None))?,
            (_, compare) => compare,
        };
        let source = plain(source).map_err(plainly)?;
        let test = Rule::new(0, compare, rule.operator, &given).map_err(|failure| {
            // Only a variable can give an empty text to look for.
            let from = rule.values.iter().find_map(|value| match value {
                RuleValue::Variable(id) => Some(id.clone()),
                RuleValue::Literal(_) => None,
            });
            (failure, from.filter(|_| failure == Failure::EmptyPattern))
        })?;
        match test.holds(&source) {
            Some(holds) if holds == decides => return Ok(decides),
            Some(_) => {}
            None => return Err((Failure::UnfitValue, Some(rule.source.clone()))),
        }
    }
    Ok(!decides)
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

/// Whether a comparison can read a column of this type.
pub(super) fn reads(compare: CellCompare, kind: Scalar) -> bool {
    kind == Scalar::Text || matches!(compare, CellCompare::Number(_)) && kind == Scalar::Integer
}

/// The one column with this exact name, if this comparison can read it.
pub(super) fn position(
    table: &DataTable,
    name: &str,
    compare: CellCompare,
) -> Result<usize, Failure> {
    super::position_of(table, name, |kind| reads(compare, kind))
}

/// A column to sort by, how to read its cells and in which direction.
type Key = (usize, Reader, SortDirection);

/// The positions of the rows in their new order. Equal rows keep their order.
pub(super) fn ordered(
    table: &DataTable,
    keys: &[Key],
    cells: &mut [KeyCells],
    check: &dyn Fn() -> Result<(), Failure>,
) -> Result<Vec<usize>, Failure> {
    // One rank for each key of each row: at most one for each cell of the
    // table.
    let mut ranks = Vec::with_capacity(table.rows.len() * keys.len());
    for row in &table.rows {
        check()?;
        for (&(at, reader, direction), count) in keys.iter().zip(cells.iter_mut()) {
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
    super::sort::merge_sort((0..table.rows.len()).collect(), check, order)
}

/// The rows of a finished table in the order of one column.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ViewOrder {
    /// Each position in `DataTable::rows` once. Equal rows keep their order.
    pub rows: Vec<usize>,
    /// Cells without any text.
    pub empty: u64,
    /// Other cells that are not such a number or date. For Number and Date
    /// these and the empty ones come last in both directions.
    pub unfit: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ViewOrderError {
    /// There is no such column, or this comparison cannot read its type.
    Column,
    Stopped,
}

/// Order a finished table for the eye only: the table and the workflow stay as
/// they are. The rules are those of Sort version 2 and nothing is guessed from
/// the cells. `stopped` is asked at every row, regularly while the rows are
/// sorted and once more at the end.
/// This can take a while for a large table: call it in the background.
pub fn view_order(
    table: &DataTable,
    column: usize,
    compare: CellCompare,
    direction: SortDirection,
    stopped: &dyn Fn() -> bool,
) -> Result<ViewOrder, ViewOrderError> {
    let kind = table.kinds.get(column).ok_or(ViewOrderError::Column)?;
    if !reads(compare, *kind) {
        return Err(ViewOrderError::Column);
    }
    let reader = Reader::new(compare).map_err(|_| ViewOrderError::Column)?;
    let mut cells = [KeyCells {
        column: String::new(),
        compare,
        empty: 0,
        unfit: 0,
    }];
    let check = || {
        if stopped() {
            Err(Failure::Wait(WaitError::Stopped))
        } else {
            Ok(())
        }
    };
    // Only `check` can end the sort.
    let rows = ordered(table, &[(column, reader, direction)], &mut cells, &check)
        .map_err(|_| ViewOrderError::Stopped)?;
    let [KeyCells { empty, unfit, .. }] = cells;
    Ok(ViewOrder { rows, empty, unfit })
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
        // Two columns with one name would be read as one, in the way of the
        // first.
        if matches!(
            config,
            TypedTableConfig::Group(_) | TypedTableConfig::Columns(_) | TypedTableConfig::Lookup(_)
        ) {
            let mut known: HashMap<&str, &ColumnRef> = HashMap::new();
            for (name, (column, _)) in names.iter().zip(config.columns()) {
                if !known.entry(name).or_insert(column).same_identity(column) {
                    return Err(Failure::InvalidBinding);
                }
            }
        }
        Ok(Self { names, config })
    }

    pub(super) fn variables(&self) -> Vec<(&Id, Scalar)> {
        self.config.variables()
    }

    /// Whether the rows of the result do not share the cells of the source.
    pub(super) fn makes_rows(&self) -> bool {
        matches!(
            self.config,
            TypedTableConfig::Group(_) | TypedTableConfig::Columns(_)
        )
    }

    pub(super) fn missing_column(&self, table: &DataTable) -> Option<&str> {
        let columns = self.names.iter().zip(self.config.columns());
        let missing = columns.enumerate().find(|(at, (name, (_, by)))| {
            super::position_of(table, name, |kind| {
                self.config.takes_any(*at) || reads(*by, kind)
            })
            .is_err()
        });
        missing.map(|(_, (name, _))| name.as_str())
    }

    pub(super) fn evaluate<'v>(
        &'v self,
        table: &DataTable,
        value: impl Fn(&Id) -> Option<&'v Value>,
        notes: &mut StepNotes,
        check: &dyn Fn() -> Result<(), Failure>,
    ) -> Result<DataTable, Failure> {
        if let TypedTableConfig::Columns(list) = &self.config {
            return columns(table, list, &self.names, value, notes, check);
        }
        let cells = &mut notes.cells;
        let columns = self.config.columns();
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
            // The first is done above, the other gives no table.
            TypedTableConfig::Columns(_) | TypedTableConfig::Lookup(_) => {
                return Err(Failure::InvalidBinding)
            }
            TypedTableConfig::Group(step) => group(table, step, &self.names, cells, check)?,
            TypedTableConfig::Sort(keys) => {
                let keys = keys
                    .iter()
                    .zip(places)
                    .map(|(key, at)| Ok((at, Reader::new(key.compare)?, key.direction)))
                    .collect::<Result<Vec<_>, Failure>>()?;
                let rows = ordered(table, &keys, cells, check)?;
                like(
                    table,
                    rows.into_iter()
                        .map(|row| table.rows[row].clone())
                        .collect(),
                )
            }
            TypedTableConfig::Filter(condition) => {
                let values = values_of(&condition.rules, value)?;
                let rules = rules_of(&condition.rules, &places, &values)?;
                let keep = condition.rows == MatchingRows::Keep;
                let counts = RefCell::new(cells);
                let kept = |row: &Row| {
                    let mut counts = counts.borrow_mut();
                    meets(&rules, condition.rule_match, row, &mut counts) == keep
                };
                split(table, &kept, check)?.0
            }
        };
        Ok(table)
    }

    /// The step when it gives the text of one cell and no table.
    pub(super) fn lookup(&self) -> Option<&TypedLookup> {
        match &self.config {
            TypedTableConfig::Lookup(lookup) => Some(lookup),
            _ => None,
        }
    }

    pub(super) fn look_up<'v>(
        &'v self,
        lookup: &TypedLookup,
        table: &DataTable,
        value: impl Fn(&Id) -> Option<&'v Value>,
        notes: &mut StepNotes,
        check: &dyn Fn() -> Result<(), Failure>,
    ) -> Result<String, Failure> {
        let (result, names) = self.names.split_last().ok_or(Failure::InvalidBinding)?;
        let mut places = Vec::with_capacity(names.len());
        for (name, rule) in names.iter().zip(&lookup.rules) {
            places.push(position(table, name, rule.compare)?);
            notes.cells.push(KeyCells {
                column: name.clone(),
                compare: rule.compare,
                empty: 0,
                unfit: 0,
            });
        }
        let result = super::position_of(table, result, |_| true)?;
        let values = values_of(&lookup.rules, value)?;
        let rules = rules_of(&lookup.rules, &places, &values)?;
        let mut found = None;
        let mut several = false;
        // Every row is read, so that the counts are of whole columns.
        for row in &table.rows {
            check()?;
            if meets(&rules, lookup.rule_match, row, &mut notes.cells) {
                several |= found.is_some();
                found.get_or_insert(&row.cells[result]);
            }
        }
        let text = match (found, &lookup.no_row) {
            (Some(_), _) if several && lookup.several == SeveralRows::Refuse => {
                return Err(Failure::SeveralRows)
            }
            (Some(cell), _) => cell,
            (None, NoRow::Give(text)) => text,
            (None, NoRow::Refuse) => return Err(Failure::NoRow),
        };
        // As every other text between steps.
        if text.len() > MAX_BYTES {
            return Err(Failure::Limit);
        }
        Ok(text.clone())
    }
}

/// The values of each rule in the plain form.
fn values_of<'v>(
    rules: &[TypedRule],
    value: impl Fn(&Id) -> Option<&'v Value>,
) -> Result<Vec<Vec<String>>, Failure> {
    let of_rule = |rule: &TypedRule| {
        let values = rule.values.iter().map(|given| match given {
            RuleValue::Literal(text) => Ok(text.clone()),
            RuleValue::Variable(id) => plain(value(id)).map(Cow::into_owned),
        });
        values.collect()
    };
    rules.iter().map(of_rule).collect()
}

fn rules_of<'v>(
    rules: &[TypedRule],
    places: &[usize],
    values: &'v [Vec<String>],
) -> Result<Vec<Rule<'v>>, Failure> {
    let rules = rules.iter().zip(places).zip(values);
    rules
        .map(|((rule, &at), values)| Rule::new(at, rule.compare, rule.operator, values))
        .collect()
}

/// Whether a row meets the rules. Every rule sees every row, so that the counts
/// are of whole columns.
fn meets(rules: &[Rule<'_>], by: RuleMatch, row: &Row, counts: &mut [KeyCells]) -> bool {
    let (mut all, mut any) = (true, false);
    for (rule, count) in rules.iter().zip(counts) {
        let cell = &row.cells[rule.column];
        let holds = rule.holds(cell);
        count.add(cell, holds.is_some());
        all &= holds == Some(true);
        any |= holds == Some(true);
    }
    match by {
        RuleMatch::All => all,
        RuleMatch::Any => any,
    }
}

impl KeyCells {
    pub(super) fn add(&mut self, cell: &str, fits: bool) {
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

    fn table(kinds: &[Scalar], rows: &[&[&str]]) -> DataTable {
        DataTable {
            columns: vec!["Amount".to_owned(); kinds.len()],
            kinds: kinds.to_vec(),
            rows: rows
                .iter()
                .map(|cells| Row {
                    line: 0,
                    cells: cells.iter().map(|&cell| cell.to_owned()).collect(),
                })
                .collect(),
        }
    }

    #[test]
    fn a_view_follows_the_chosen_reading_and_leaves_the_table_alone() {
        // Two columns of one name: a view asks by position.
        let rows: &[&[&str]] = &[
            &["x", "100"],
            &["x", "n/a"],
            &["x", "9"],
            &["x", ""],
            &["x", "9.0"],
            &["x", "-1"],
        ];
        let table = table(&[Scalar::Text, Scalar::Text], rows);
        let number = CellCompare::Number(NumberFormat::PLAIN);
        let text = CellCompare::Text { ignore_case: false };
        for (compare, direction, order, empty, unfit) in [
            (number, SortDirection::Asc, [5, 2, 4, 0, 1, 3], 1, 1),
            (number, SortDirection::Desc, [0, 2, 4, 5, 1, 3], 1, 1),
            (text, SortDirection::Asc, [3, 5, 0, 2, 4, 1], 1, 0),
        ] {
            let view = view_order(&table, 1, compare, direction, &|| false).unwrap();
            assert_eq!(view.rows, order, "{compare:?} {direction:?}");
            assert_eq!((view.empty, view.unfit), (empty, unfit));
        }
        assert!(table
            .rows
            .iter()
            .zip(rows)
            .all(|(a, b)| a.cells.iter().eq(b.iter())));
        // Equal cells keep their order in both directions.
        let view = view_order(&table, 0, text, SortDirection::Desc, &|| false).unwrap();
        assert_eq!(view.rows, [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn a_view_refuses_what_it_cannot_read_and_stops_at_every_check() {
        let cells: Vec<String> = (0..3000).rev().map(|n| n.to_string()).collect();
        let rows: Vec<[&str; 1]> = cells.iter().map(|cell| [cell.as_str()]).collect();
        let rows: Vec<&[&str]> = rows.iter().map(|row| &row[..]).collect();
        let table = table(&[Scalar::Integer], &rows);
        let number = CellCompare::Number(NumberFormat::PLAIN);
        let date = CellCompare::Date(DatePattern::new("yyyy-MM-dd").unwrap());
        for (column, compare) in [
            (1, number),
            (0, date),
            (0, CellCompare::Text { ignore_case: true }),
        ] {
            let view = view_order(&table, column, compare, SortDirection::Asc, &|| false);
            assert_eq!(view, Err(ViewOrderError::Column));
        }
        let asked = std::cell::Cell::new(0);
        let run = |stop_at: usize| {
            asked.set(0);
            view_order(&table, 0, number, SortDirection::Asc, &|| {
                asked.set(asked.get() + 1);
                asked.get() == stop_at
            })
        };
        let view = run(0).unwrap();
        assert!(view.rows.iter().copied().eq((0..3000).rev()));
        let checks = asked.get();
        // Each row, three short runs, two rounds of merging and the end.
        assert_eq!(checks, 3000 + 3 + 2 + 1);
        for stop_at in [1, 2999].into_iter().chain(3000..=checks) {
            assert_eq!(run(stop_at), Err(ViewOrderError::Stopped));
            assert_eq!(asked.get(), stop_at, "it ends at once");
        }
    }
}
