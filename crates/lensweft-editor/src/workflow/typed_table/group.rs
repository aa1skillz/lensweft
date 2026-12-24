//! Group version 2: which rows share one row of the result, and what is worked
//! out for them.
use serde_json::{json, Value};

use super::{
    closed, column_from_json, column_json, CellCompare, Checked, ColumnRef, TypedTableError,
    TypedTableIssue, MAX_TYPED_RULES,
};
use crate::workflow::group_join::exact_label_token;

/// Decimal places of an average.
pub const MAX_AVERAGE_DECIMALS: u8 = 10;

/// Rows share one row of the result when the texts of all keys agree. The
/// result shows them as the first of these rows has them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GroupKey {
    pub column: ColumnRef,
    pub ignore_case: bool,
    /// White space at both ends does not count, and between two words it
    /// counts as one space.
    pub ignore_spaces: bool,
}

/// What happens to a row with an empty key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EmptyKeys {
    /// Empty is a value like any other.
    Share,
    LeaveOut,
}

/// What happens to a cell that is no such number or date. An empty cell is not
/// one of these: it is always passed over.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnfitCells {
    /// The step fails, so that no total is silently too small.
    Refuse,
    /// Passed over, and counted for the report of the run.
    PassOver,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Work {
    /// The cells that are not empty.
    CountFilled,
    /// Of numbers. Without any it is 0.
    Total,
    /// Of numbers, rounded half away from zero. Without any it is empty.
    Average {
        decimals: u8,
    },
    /// Of numbers or dates: the cell as it is. Without any it is empty.
    Smallest,
    Largest,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Calculation {
    CountRows,
    Of {
        column: ColumnRef,
        work: Work,
        /// How the cells are read. One column is read in one way in a step.
        /// `CountFilled` takes exact text.
        compare: CellCompare,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NamedCalculation {
    /// The new column.
    pub name: String,
    pub calculation: Calculation,
}

/// One row for each group, in the order in which their first rows come: the
/// keys, then the calculations. Without any key all rows are one group, also
/// when there are none.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypedGroup {
    pub keys: Vec<GroupKey>,
    pub empty: EmptyKeys,
    pub unfit: UnfitCells,
    pub calculations: Vec<NamedCalculation>,
}

const EXACT: CellCompare = CellCompare::Text { ignore_case: false };

fn work_tag(work: Work) -> &'static str {
    match work {
        Work::CountFilled => "count_filled",
        Work::Total => "total",
        Work::Average { .. } => "average",
        Work::Smallest => "smallest",
        Work::Largest => "largest",
    }
}

impl NamedCalculation {
    fn to_json(&self, column: Option<&ColumnRef>) -> Value {
        let Calculation::Of { work, compare, .. } = &self.calculation else {
            return json!({"name": self.name, "work": "count_rows"});
        };
        let mut value = json!({
            "name": self.name,
            "work": work_tag(*work),
            "column": column.map(column_json),
            "compare": compare.to_json(),
        });
        if let Work::Average { decimals } = work {
            value["decimals"] = json!(decimals.to_string());
        }
        value
    }

    fn from_json(value: &Value) -> Option<Self> {
        let work = value.get("work")?.as_str()?;
        let calculation = if work == "count_rows" {
            closed(value, &["name", "work"])?;
            Calculation::CountRows
        } else {
            let mut keys = vec!["name", "work", "column", "compare"];
            if work == "average" {
                keys.push("decimals");
            }
            closed(value, &keys)?;
            Calculation::Of {
                column: column_from_json(&value["column"])?,
                work: match work {
                    "count_filled" => Work::CountFilled,
                    "total" => Work::Total,
                    "average" => {
                        let decimals = value["decimals"].as_str()?;
                        let mut all = 0..=MAX_AVERAGE_DECIMALS;
                        let decimals = all.find(|n| n.to_string() == decimals)?;
                        Work::Average { decimals }
                    }
                    "smallest" => Work::Smallest,
                    "largest" => Work::Largest,
                    _ => return None,
                },
                compare: CellCompare::from_json(&value["compare"])?,
            }
        };
        Some(Self {
            name: value["name"].as_str()?.to_owned(),
            calculation,
        })
    }

    pub fn column(&self) -> Option<(&ColumnRef, CellCompare)> {
        match &self.calculation {
            Calculation::CountRows => None,
            Calculation::Of {
                column, compare, ..
            } => Some((column, *compare)),
        }
    }

    fn check(&self) -> Result<(), TypedTableIssue> {
        if !exact_label_token(&self.name) {
            return Err(TypedTableIssue::Name);
        }
        let Calculation::Of { work, compare, .. } = self.calculation else {
            return Ok(());
        };
        let number = matches!(compare, CellCompare::Number(_));
        let goes = match work {
            Work::CountFilled => compare == EXACT,
            Work::Total => number,
            Work::Average { decimals } => number && decimals <= MAX_AVERAGE_DECIMALS,
            Work::Smallest | Work::Largest => number || matches!(compare, CellCompare::Date(_)),
        };
        if goes {
            Ok(())
        } else {
            Err(TypedTableIssue::Operator)
        }
    }
}

impl TypedGroup {
    /// The keys, then the calculations that have a column.
    pub(super) fn columns(&self) -> Vec<(&ColumnRef, CellCompare)> {
        let keys = self.keys.iter().map(|key| {
            let ignore_case = key.ignore_case;
            (&key.column, CellCompare::Text { ignore_case })
        });
        let calculations = self.calculations.iter();
        let calculations = calculations.filter_map(NamedCalculation::column);
        keys.chain(calculations).collect()
    }

    /// The checks that only a group needs. An error counts the keys and then
    /// all calculations.
    pub(super) fn check(&self) -> Checked<()> {
        use TypedTableIssue as E;

        if self.keys.len() > MAX_TYPED_RULES
            || !(1..=MAX_TYPED_RULES).contains(&self.calculations.len())
        {
            return Err(E::Count.into());
        }
        for (index, key) in self.keys.iter().enumerate() {
            let at = Some(index);
            let mut earlier = self.keys[..index].iter();
            if earlier.any(|other| other.column.same_identity(&key.column)) {
                let issue = E::DuplicateKey;
                return Err(TypedTableError { issue, at });
            }
        }
        for (index, calculation) in self.calculations.iter().enumerate() {
            let at = |issue| TypedTableError {
                issue,
                at: Some(self.keys.len() + index),
            };
            calculation.check().map_err(at)?;
            let earlier = &self.calculations[..index];
            if earlier.iter().any(|other| other.name == calculation.name) {
                return Err(at(E::SameName));
            }
            let Some((column, compare)) = calculation.column() else {
                continue;
            };
            let other_reading = |(other, reading): (&ColumnRef, CellCompare)| {
                let counted = compare == EXACT || reading == EXACT;
                !counted && other.same_identity(column) && reading != compare
            };
            let mut earlier = earlier.iter().filter_map(NamedCalculation::column);
            if earlier.any(other_reading) {
                return Err(at(E::OtherReading));
            }
        }
        Ok(())
    }

    /// `names` are those of the keys, as far as they are known.
    pub(super) fn check_names<'n>(&self, names: impl Iterator<Item = &'n str>) -> Checked<()> {
        for name in names {
            let same = |calculation: &NamedCalculation| calculation.name == name;
            if let Some(index) = self.calculations.iter().position(same) {
                return Err(TypedTableError {
                    issue: TypedTableIssue::SameName,
                    at: Some(self.keys.len() + index),
                });
            }
        }
        Ok(())
    }

    /// `columns` are those of `columns()`, in the same order.
    pub(super) fn to_json(&self, columns: &[ColumnRef]) -> Value {
        let (keys, columns) = columns.split_at(self.keys.len());
        let keys = self.keys.iter().zip(keys).map(|(key, column)| {
            json!({
                "column": column_json(column),
                "ignore_case": key.ignore_case,
                "ignore_spaces": key.ignore_spaces,
            })
        });
        let mut columns = columns.iter();
        let calculations = self.calculations.iter().map(|calculation| {
            let column = calculation.column().and_then(|_| columns.next());
            calculation.to_json(column)
        });
        json!({
            "keys": keys.collect::<Vec<_>>(),
            "empty": match self.empty {
                EmptyKeys::Share => "share",
                EmptyKeys::LeaveOut => "leave_out",
            },
            "unfit": match self.unfit {
                UnfitCells::Refuse => "refuse",
                UnfitCells::PassOver => "pass_over",
            },
            "calculations": calculations.collect::<Vec<_>>(),
        })
    }

    pub(super) fn from_json(value: &Value) -> Option<Self> {
        let root = closed(value, &["keys", "empty", "unfit", "calculations"])?;
        let keys = root["keys"].as_array()?.iter().map(|key| {
            let key = closed(key, &["column", "ignore_case", "ignore_spaces"])?;
            Some(GroupKey {
                column: column_from_json(&key["column"])?,
                ignore_case: key["ignore_case"].as_bool()?,
                ignore_spaces: key["ignore_spaces"].as_bool()?,
            })
        });
        let calculations = root["calculations"].as_array()?.iter();
        Some(Self {
            keys: keys.collect::<Option<_>>()?,
            empty: match root["empty"].as_str()? {
                "share" => EmptyKeys::Share,
                "leave_out" => EmptyKeys::LeaveOut,
                _ => return None,
            },
            unfit: match root["unfit"].as_str()? {
                "refuse" => UnfitCells::Refuse,
                "pass_over" => UnfitCells::PassOver,
                _ => return None,
            },
            calculations: calculations
                .map(NamedCalculation::from_json)
                .collect::<Option<_>>()?,
        })
    }
}
