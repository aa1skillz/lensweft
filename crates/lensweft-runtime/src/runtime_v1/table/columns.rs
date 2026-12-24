//! Map columns version 2: the same rows with other columns.
use super::decimal::{sign, Decimal, Sum};
use super::typed::{plain, position};
use super::{fits, position_of, text, Failure};
use crate::csv::{DataTable, Row};
use crate::runtime_v1::{KeyCells, StepNotes, Value};
use lensweft_editor::workflow::typed_table::{
    CellCompare, ColumnList, ColumnValue, ExactNumber, NumberFormat, Operand, Operator,
    OtherColumns, RowCalculation, RuleValue, TextPart, UnfitResult, MAX_CALCULATED_DIGITS,
};
use lensweft_editor::{Id, Scalar};
use std::borrow::Cow;
use std::collections::HashSet;

type Checked<T> = Result<T, Failure>;

enum Part<'v> {
    Cell(usize),
    Given(Cow<'v, str>),
}

/// One side of a calculation. A cell has a place in the counts.
enum Side<'v> {
    Cell(usize, NumberFormat, usize),
    /// The variable that gave it, for the error.
    Given(Cow<'v, str>, Option<&'v Id>),
}

/// One column of the result.
enum Plan<'v> {
    Cell(usize),
    Text(Vec<Part<'v>>),
    Calculation {
        sides: [Side<'v>; 2],
        operator: Operator,
        decimals: Option<usize>,
        sign: char,
    },
}

/// Why a calculation has no result.
enum Without {
    EmptyCell,
    /// A side that is no such number, or a divisor of zero.
    Unfit(usize),
}

/// A number that a calculation accepts.
fn number(format: NumberFormat, text: &str) -> Option<ExactNumber<'_>> {
    ExactNumber::parse(format, text).filter(|number| number.length() <= MAX_CALCULATED_DIGITS)
}

fn calculate(
    operator: Operator,
    a: &ExactNumber<'_>,
    b: &ExactNumber<'_>,
    decimals: Option<usize>,
) -> Option<Decimal> {
    let exact = match operator {
        Operator::Add | Operator::Subtract => {
            let mut sum = Sum::default();
            sum.add(a, false);
            sum.add(b, operator == Operator::Subtract);
            sum.total()
        }
        Operator::Multiply => Decimal::read(a).times(&Decimal::read(b)),
        // A division always says its places.
        Operator::Divide => {
            return Decimal::read(a).divided_by(&Decimal::read(b), decimals.unwrap_or_default())
        }
    };
    Some(match decimals {
        Some(decimals) => exact.rounded(decimals),
        None => exact.trimmed(),
    })
}

impl Side<'_> {
    fn read<'r>(&'r self, row: &'r Row, at: usize) -> Result<ExactNumber<'r>, Without> {
        let (format, text) = match self {
            Side::Cell(column, format, _) => (*format, row.cells[*column].as_str()),
            Side::Given(text, _) => (NumberFormat::PLAIN, text.as_ref()),
        };
        if text.is_empty() {
            return Err(Without::EmptyCell);
        }
        number(format, text).ok_or(Without::Unfit(at))
    }
}

fn result(
    sides: &[Side<'_>; 2],
    operator: Operator,
    decimals: Option<usize>,
    row: &Row,
) -> Result<Decimal, Without> {
    // A cell that is no number is told also beside an empty one.
    let (a, b) = match (sides[0].read(row, 0), sides[1].read(row, 1)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(unfit @ Without::Unfit(_)), _) | (_, Err(unfit)) | (Err(unfit), _) => {
            return Err(unfit)
        }
    };
    calculate(operator, &a, &b, decimals).ok_or(Without::Unfit(1))
}

/// `names` are those of all columns the step uses, in its order.
pub(super) fn columns<'v>(
    table: &DataTable,
    step: &'v ColumnList,
    names: &[String],
    value: impl Fn(&Id) -> Option<&'v Value>,
    notes: &mut StepNotes,
    check: &dyn Fn() -> Checked<()>,
) -> Checked<DataTable> {
    let mut names = names.iter();
    let any = |name: &String| position_of(table, name, |_| true);
    let given = |given: &'v RuleValue| match given {
        RuleValue::Literal(text) => Ok((Cow::Borrowed(text.as_str()), None)),
        RuleValue::Variable(id) => Ok::<_, Failure>((plain(value(id))?, Some(id))),
    };

    let mut taken = HashSet::new();
    // The new names of the columns that stay in their place.
    let mut renamed = vec![None; table.columns.len()];
    let mut listed: Vec<(String, Scalar, Plan<'v>)> = Vec::with_capacity(step.columns.len());
    for column in &step.columns {
        let mut next = || names.next().ok_or(Failure::InvalidBinding);
        let plan = match &column.value {
            ColumnValue::Cell(_) => {
                let at = any(next()?)?;
                let name = column.name.as_ref().unwrap_or(&table.columns[at]).clone();
                if step.others == OtherColumns::Keep {
                    renamed[at] = Some(name);
                } else {
                    listed.push((name, table.kinds[at], Plan::Cell(at)));
                }
                continue;
            }
            ColumnValue::Text(parts) => {
                let parts = parts.iter().map(|part| match part {
                    TextPart::Cell(_) => any(next()?).map(Part::Cell),
                    TextPart::Given(value) => given(value).map(|(text, _)| Part::Given(text)),
                });
                Plan::Text(parts.collect::<Checked<_>>()?)
            }
            ColumnValue::Calculation(calculation) => {
                let RowCalculation {
                    left,
                    operator,
                    right,
                    decimals,
                } = calculation;
                let mut side = |operand: &'v Operand| match operand {
                    Operand::Cell { format, .. } => {
                        let (name, compare) = (next()?, CellCompare::Number(*format));
                        let at = position(table, name, compare)?;
                        notes.cells.push(KeyCells {
                            column: name.clone(),
                            compare,
                            empty: 0,
                            unfit: 0,
                        });
                        Ok::<_, Failure>(Side::Cell(at, *format, notes.cells.len() - 1))
                    }
                    Operand::Given(value) => given(value).map(|(text, id)| Side::Given(text, id)),
                };
                Plan::Calculation {
                    sides: [side(left)?, side(right)?],
                    operator: *operator,
                    decimals: decimals.map(usize::from),
                    sign: sign(calculation.format().ok_or(Failure::InvalidBinding)?),
                }
            }
        };
        let name = column.name.clone().ok_or(Failure::InvalidBinding)?;
        listed.push((name, Scalar::Text, plan));
    }
    let mut result_columns: Vec<(String, Scalar, Plan<'v>)> = Vec::new();
    if step.others == OtherColumns::Keep {
        let there = table
            .columns
            .iter()
            .zip(renamed)
            .zip(&table.kinds)
            .enumerate();
        result_columns.extend(there.map(|(at, ((name, new), kind))| {
            (new.unwrap_or_else(|| name.clone()), *kind, Plan::Cell(at))
        }));
    }
    result_columns.extend(listed);
    if !result_columns
        .iter()
        .all(|(name, ..)| taken.insert(name.as_str()))
    {
        return Err(Failure::ColumnCollision);
    }
    drop(taken);
    // Known before a cell is copied.
    fits(result_columns.len(), table.rows.len(), 0)?;

    let titles: Vec<String> = result_columns
        .iter()
        .map(|(name, ..)| name.clone())
        .collect();
    let mut size = text(&titles);
    let mut unfit = false;
    let mut rows = Vec::with_capacity(table.rows.len());
    for row in &table.rows {
        check()?;
        let mut cells = Vec::with_capacity(result_columns.len());
        for (_, _, plan) in &result_columns {
            let cell = match plan {
                Plan::Cell(at) => {
                    size += row.cells[*at].len();
                    fits(titles.len(), rows.len() + 1, size)?;
                    row.cells[*at].clone()
                }
                Plan::Text(parts) => {
                    let parts = parts.iter().map(|part| match part {
                        Part::Cell(at) => row.cells[*at].as_str(),
                        Part::Given(text) => text.as_ref(),
                    });
                    size += parts.clone().map(str::len).sum::<usize>();
                    // Before the text is put together.
                    fits(titles.len(), rows.len() + 1, size)?;
                    parts.collect()
                }
                Plan::Calculation {
                    sides,
                    operator,
                    decimals,
                    sign,
                } => {
                    // One cell can be very long.
                    check()?;
                    let result = result(sides, *operator, *decimals, row);
                    for (at, side) in sides.iter().enumerate() {
                        if let Side::Cell(column, _, count) = side {
                            let cell = row.cells[*column].as_str();
                            let bad = matches!(result, Err(Without::Unfit(side)) if side == at)
                                || side.read(row, at).is_err();
                            notes.cells[*count].add(cell, !bad);
                        }
                    }
                    match result {
                        Ok(number) => {
                            let places = decimals.unwrap_or(number.places());
                            size += number.length(places);
                            fits(titles.len(), rows.len() + 1, size)?;
                            number.text(places, *sign)
                        }
                        Err(Without::Unfit(at)) if step.unfit == UnfitResult::Refuse => {
                            if let Side::Given(_, id) = &sides[at] {
                                notes.refused_variable = id.cloned();
                                return Err(Failure::ZeroDivisor);
                            }
                            unfit = true;
                            String::new()
                        }
                        Err(_) => String::new(),
                    }
                }
            };
            cells.push(cell);
        }
        rows.push(Row {
            line: row.line,
            cells: cells.into(),
        });
    }
    // At the end, so that the counts are of whole columns.
    if unfit {
        return Err(Failure::UnfitCell);
    }
    Ok(DataTable {
        kinds: result_columns.iter().map(|(_, kind, _)| *kind).collect(),
        columns: titles,
        rows,
    })
}
