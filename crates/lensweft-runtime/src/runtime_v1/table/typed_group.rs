//! Group version 2: one row for each group, with exact totals and averages.
use super::decimal::{sign, Decimal, Sum};
use super::typed::{position, Day, Reader};
use super::typed_join::text_part;
use super::{fits, text, Failure};
use crate::csv::{DataTable, Row};
use crate::portable_date::runtime_v1::parse_format::Pattern;
use crate::runtime_v1::KeyCells;
use lensweft_editor::workflow::typed_table::{
    Calculation, CellCompare, EmptyKeys, ExactNumber, NumberFormat, TypedGroup, UnfitCells, Work,
};
use lensweft_editor::Scalar;
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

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
                        group.sums[*sum].add(&number, false);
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
