//! Group version 2: one row for each group, with exact totals and averages.
use super::typed::{position, Day, Reader};
use super::typed_join::text_part;
use super::{fits, text, Failure};
use crate::csv::{DataTable, Row};
use crate::portable_date::runtime_v1::parse_format::Pattern;
use crate::runtime_v1::KeyCells;
use lensweft_editor::workflow::typed_table::{
    Calculation, CellCompare, EmptyKeys, ExactNumber, NumberFormat, Separator, TypedGroup,
    UnfitCells, Work,
};
use lensweft_editor::Scalar;
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

/// A sum of numbers without a sign, one place for each digit. The places are
/// carried only at the end, so that adding costs no more than reading. There
/// are far fewer cells than would fill a place.
#[derive(Default)]
struct Places {
    /// From the decimal sign to the left.
    whole: Vec<u32>,
    /// From the decimal sign to the right.
    part: Vec<u32>,
}

impl Places {
    fn add(&mut self, whole: impl Iterator<Item = u8>, part: &[u8]) {
        fn put(places: &mut Vec<u32>, digits: impl Iterator<Item = u8>) {
            for (at, digit) in digits.enumerate() {
                if at == places.len() {
                    places.push(0);
                }
                places[at] += u32::from(digit - b'0');
            }
        }
        put(&mut self.whole, whole);
        put(&mut self.part, part.iter().copied());
    }

    /// The digits, the last ones first, with `part` places after the sign.
    fn digits(&self, part: usize) -> Vec<u8> {
        let after = (0..part).rev().map(|at| self.part.get(at).copied());
        let places = after.map(Option::unwrap_or_default);
        let mut carry = 0;
        let mut digits: Vec<u8> = places
            .chain(self.whole.iter().copied())
            .map(|place| {
                let sum = place + carry;
                carry = sum / 10;
                (sum % 10) as u8
            })
            .collect();
        while carry > 0 {
            digits.push((carry % 10) as u8);
            carry /= 10;
        }
        digits
    }
}

/// A sum of numbers with any sign.
#[derive(Default)]
struct Sum {
    plus: Places,
    minus: Places,
    cells: u64,
}

/// An exact number: digits and how many of them stand after the decimal sign.
struct Decimal {
    negative: bool,
    /// The first digit first, without needless zeros at the start.
    digits: Vec<u8>,
    part: usize,
}

impl Sum {
    fn add(&mut self, number: &ExactNumber<'_>) {
        let side = if number.is_negative() {
            &mut self.minus
        } else {
            &mut self.plus
        };
        side.add(number.whole_digits_from_the_right(), number.fraction());
        self.cells += 1;
    }

    fn total(&self) -> Decimal {
        let part = self.plus.part.len().max(self.minus.part.len());
        let (plus, minus) = (self.plus.digits(part), self.minus.digits(part));
        let places = plus.len().max(minus.len());
        let digit = |digits: &[u8], at: usize| digits.get(at).copied().unwrap_or(0);
        let order = (0..places)
            .rev()
            .map(|at| digit(&plus, at).cmp(&digit(&minus, at)))
            .find(|order| order.is_ne());
        let (more, less) = match order {
            Some(Ordering::Less) => (&minus, &plus),
            _ => (&plus, &minus),
        };
        let mut borrow = 0;
        let digits = (0..places).map(|at| {
            let take = digit(less, at) + borrow;
            let from = digit(more, at);
            borrow = u8::from(from < take);
            from + 10 * borrow - take
        });
        let mut digits: Vec<u8> = digits.collect();
        digits.reverse();
        Decimal::new(order == Some(Ordering::Less), digits, part)
    }

    /// Rounded half away from zero; none without a cell.
    fn average(&self, decimals: usize) -> Option<Decimal> {
        if self.cells == 0 {
            return None;
        }
        let total = self.total();
        let whole = total.digits.len() - total.part;
        let count = u128::from(self.cells);
        let mut rest = 0;
        // One more place decides how the last one is rounded.
        let places = (0..whole + decimals + 1).map(|at| {
            rest = rest * 10 + u128::from(total.digits.get(at).copied().unwrap_or(0));
            let digit = rest / count;
            rest %= count;
            digit as u8
        });
        let mut digits: Vec<u8> = places.collect();
        if digits.pop() >= Some(5) {
            let mut at = digits.len();
            loop {
                if at == 0 {
                    digits.insert(0, 1);
                    break;
                }
                at -= 1;
                if digits[at] < 9 {
                    digits[at] += 1;
                    break;
                }
                digits[at] = 0;
            }
        }
        Some(Decimal::new(total.negative, digits, decimals))
    }
}

impl Decimal {
    fn new(negative: bool, mut digits: Vec<u8>, part: usize) -> Self {
        // At least one digit stands before the decimal sign.
        if digits.len() <= part {
            digits.splice(0..0, std::iter::repeat_n(0, part + 1 - digits.len()));
        }
        let most = digits.len() - part - 1;
        let zeros = digits.iter().take(most).take_while(|digit| **digit == 0);
        let zeros = zeros.count();
        digits.drain(..zeros);
        Self {
            negative: negative && digits.iter().any(|digit| *digit != 0),
            digits,
            part,
        }
    }

    /// The length of the text with `part` places after the decimal sign, which
    /// are not fewer than there are.
    fn length(&self, part: usize) -> usize {
        let whole = self.digits.len() - self.part;
        usize::from(self.negative) + whole + if part > 0 { 1 + part } else { 0 }
    }

    fn text(&self, part: usize, sign: char) -> String {
        let mut text = String::with_capacity(self.length(part));
        if self.negative {
            text.push('-');
        }
        let (whole, rest) = self.digits.split_at(self.digits.len() - self.part);
        let digits = |digits: &[u8], text: &mut String| {
            text.extend(digits.iter().map(|digit| char::from(b'0' + digit)));
        };
        digits(whole, &mut text);
        if part > 0 {
            text.push(sign);
            digits(rest, &mut text);
            text.extend(std::iter::repeat_n('0', part - self.part));
        }
        text
    }
}

fn sign(format: NumberFormat) -> char {
    match format.decimal() {
        Separator::Dot => '.',
        Separator::Comma => ',',
    }
}

/// How a column of calculations is read.
#[derive(Clone, Copy)]
enum Read {
    Filled,
    Number(NumberFormat),
    Day(Pattern),
}

enum Seen<'t> {
    Filled,
    Number(ExactNumber<'t>),
    Day(Day),
}

impl Read {
    fn new(compare: CellCompare) -> Result<Self, Failure> {
        Ok(match compare {
            CellCompare::Text { .. } => Self::Filled,
            CellCompare::Number(format) => Self::Number(format),
            CellCompare::Date(pattern) => Self::Day(Pattern::token(pattern.as_str())?),
        })
    }

    fn cell(self, cell: &str) -> Option<Seen<'_>> {
        match self {
            Self::Filled => (!cell.is_empty()).then_some(Seen::Filled),
            Self::Number(format) => ExactNumber::parse(format, cell).map(Seen::Number),
            Self::Day(pattern) => Reader::day(pattern, cell).map(Seen::Day),
        }
    }
}

impl Seen<'_> {
    fn order(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => a.cmp(b),
            (Self::Day(a), Self::Day(b)) => a.cmp(b),
            _ => Ordering::Equal,
        }
    }
}

/// What a step works out in a column.
#[derive(Clone, Copy)]
struct Plan {
    column: usize,
    read: Read,
    work: Work,
    /// The sum of the group that a total or an average uses, and whether this
    /// is the first calculation that uses it.
    sum: Option<(usize, bool)>,
}

/// What is known of one calculation for one group.
enum State<'t> {
    Count(u64),
    Sum(usize),
    Best(Option<(Seen<'t>, &'t str)>),
}

struct Group<'t> {
    first: Option<&'t Row>,
    states: Vec<State<'t>>,
    /// One for each column that is added up.
    sums: Vec<Sum>,
}

/// One result cell, before its text is made: the places after the decimal sign
/// and that sign are the last two of a number.
enum Cell<'t> {
    Text(Cow<'t, str>),
    Number(Decimal, usize, char),
}

impl Cell<'_> {
    fn length(&self) -> usize {
        match self {
            Self::Text(text) => text.len(),
            Self::Number(number, part, _) => number.length(*part),
        }
    }

    fn text(self) -> String {
        match self {
            Self::Text(text) => text.into_owned(),
            Self::Number(number, part, sign) => number.text(part, sign),
        }
    }
}

/// `names` has the keys and then the calculations with a column, and `cells`
/// their counts.
pub(super) fn group(
    table: &DataTable,
    step: &TypedGroup,
    names: &[String],
    cells: &mut [KeyCells],
    check: &dyn Fn() -> Result<(), Failure>,
) -> Result<DataTable, Failure> {
    let (key_names, value_names) = names.split_at(step.keys.len());
    let (key_cells, value_cells) = cells.split_at_mut(step.keys.len());
    let keys = key_names.iter().zip(&step.keys).map(|(name, key)| {
        let ignore_case = key.ignore_case;
        let at = position(table, name, CellCompare::Text { ignore_case })?;
        Ok((at, key))
    });
    let keys = keys.collect::<Result<Vec<_>, Failure>>()?;
    let mut value_names = value_names.iter();
    let mut summed: Vec<(usize, char)> = Vec::new();
    let mut plans = Vec::with_capacity(step.calculations.len());
    for one in &step.calculations {
        let Calculation::Of { work, compare, .. } = one.calculation else {
            plans.push(None);
            continue;
        };
        let name = value_names.next().ok_or(Failure::InvalidBinding)?;
        let column = position(table, name, compare)?;
        let sum = match (work, compare) {
            (Work::Total | Work::Average { .. }, CellCompare::Number(format)) => {
                let known = summed.iter().position(|(other, _)| *other == column);
                if known.is_none() {
                    summed.push((column, sign(format)));
                }
                Some((known.unwrap_or(summed.len() - 1), known.is_none()))
            }
            _ => None,
        };
        plans.push(Some(Plan {
            column,
            read: Read::new(compare)?,
            work,
            sum,
        }));
    }
    let titles = step.calculations.iter().map(|one| &one.name);
    let columns: Vec<String> = key_names.iter().chain(titles).cloned().collect();
    if columns.iter().collect::<HashSet<_>>().len() != columns.len() {
        return Err(Failure::ColumnCollision);
    }

    let new_group = |first| Group {
        first,
        states: plans
            .iter()
            .map(|plan: &Option<Plan>| match plan {
                Some(Plan {
                    sum: Some((sum, _)),
                    ..
                }) => State::Sum(*sum),
                Some(Plan {
                    work: Work::Smallest | Work::Largest,
                    ..
                }) => State::Best(None),
                _ => State::Count(0),
            })
            .collect(),
        sums: summed.iter().map(|_| Sum::default()).collect(),
    };
    let mut groups: Vec<Group<'_>> = Vec::new();
    // The most places after the decimal sign that a cell of each sum has.
    let mut places = vec![0; summed.len()];
    let mut index: HashMap<Vec<Cow<'_, str>>, usize> = HashMap::new();
    for row in &table.rows {
        check()?;
        let mut left_out = false;
        let mut key = Vec::with_capacity(keys.len());
        for (&(at, one), count) in keys.iter().zip(key_cells.iter_mut()) {
            let part = text_part(&row.cells[at], one.ignore_case, one.ignore_spaces);
            if part.is_empty() {
                count.empty += 1;
                left_out |= step.empty == EmptyKeys::LeaveOut;
            }
            key.push(part);
        }
        let group = if left_out {
            None
        } else if let Some(&at) = index.get(&key) {
            Some(at)
        } else {
            // The size of the result is known to be too large before all
            // groups are there.
            fits(columns.len(), groups.len() + 1, 0)?;
            index.insert(key, groups.len());
            groups.push(new_group(Some(row)));
            Some(groups.len() - 1)
        };
        let mut group = group.map(|at| &mut groups[at]);
        let mut counts = value_cells.iter_mut();
        for (at, plan) in plans.iter().enumerate() {
            let Some(plan) = plan else {
                if let Some(State::Count(rows)) = group.as_mut().map(|group| &mut group.states[at])
                {
                    *rows += 1;
                }
                continue;
            };
            // Also of a row that is left out, so that the counts are of whole
            // columns.
            let cell = row.cells[plan.column].as_str();
            let seen = plan.read.cell(cell);
            if let Some(count) = counts.next() {
                count.add(cell, seen.is_some());
            }
            let (Some(seen), Some(group)) = (seen, group.as_mut()) else {
                continue;
            };
            match (&mut group.states[at], seen) {
                (State::Count(filled), _) => *filled += 1,
                (State::Sum(sum), Seen::Number(number)) => {
                    // A total and an average of one column share their sum.
                    if plan.sum == Some((*sum, true)) {
                        group.sums[*sum].add(&number);
                        let part = cell.split_once(summed[*sum].1);
                        let part = part.map_or(0, |(_, part)| part.len());
                        places[*sum] = part.max(places[*sum]);
                    }
                }
                (State::Best(best), seen) => {
                    let better = match plan.work {
                        Work::Smallest => Ordering::Less,
                        _ => Ordering::Greater,
                    };
                    let known = best.as_ref().map(|(known, _)| seen.order(known));
                    if known.is_none_or(|order| order == better) {
                        *best = Some((seen, cell));
                    }
                }
                (State::Sum(_), _) => return Err(Failure::InvalidBinding),
            }
        }
    }
    drop(index);
    if step.unfit == UnfitCells::Refuse && value_cells.iter().any(|count| count.unfit > 0) {
        return Err(Failure::UnfitCell);
    }
    if groups.is_empty() && keys.is_empty() {
        // All rows are one group, also when there are none.
        groups.push(new_group(None));
    }

    let mut size = text(&columns);
    let mut results = Vec::with_capacity(groups.len());
    for group in groups {
        check()?;
        let Group {
            first,
            states,
            sums,
        } = group;
        let shown = keys.iter().filter_map(|(at, _)| Some(&first?.cells[*at]));
        let shown = shown.map(|cell| Cell::Text(cell.as_str().into()));
        let nothing = || Cell::Text("".into());
        let worked_out = states.into_iter().zip(&plans).map(|(state, plan)| {
            let work = plan.map(|plan| plan.work);
            match state {
                State::Count(count) => Cell::Text(count.to_string().into()),
                State::Best(best) => best.map_or_else(nothing, |(_, cell)| Cell::Text(cell.into())),
                State::Sum(sum) => match work {
                    Some(Work::Average { decimals }) => {
                        let decimals = usize::from(decimals);
                        let average = sums[sum].average(decimals);
                        average.map_or_else(nothing, |average| {
                            Cell::Number(average, decimals, summed[sum].1)
                        })
                    }
                    _ => Cell::Number(sums[sum].total(), places[sum], summed[sum].1),
                },
            }
        });
        let mut cells = Vec::with_capacity(columns.len());
        for cell in shown.chain(worked_out) {
            // One number can have millions of digits.
            check()?;
            size += cell.length();
            fits(columns.len(), results.len() + 1, size)?;
            cells.push(cell);
        }
        results.push((first.map_or(0, |row| row.line), cells));
    }
    let mut rows = Vec::with_capacity(results.len());
    for (line, cells) in results {
        check()?;
        rows.push(Row {
            line,
            cells: cells.into_iter().map(Cell::text).collect(),
        });
    }
    let kinds = plans.iter().map(|plan| match plan {
        None
        | Some(Plan {
            work: Work::CountFilled,
            ..
        }) => Scalar::Integer,
        Some(_) => Scalar::Text,
    });
    let key_kinds = keys.iter().map(|(at, _)| table.kinds[*at]);
    Ok(DataTable {
        columns,
        kinds: key_kinds.chain(kinds).collect(),
        rows,
    })
}
