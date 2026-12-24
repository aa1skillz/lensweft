//! Map columns version 2: which columns a table has afterwards. A column can
//! be one that is there, a text put together, or a calculation in its row.
use serde_json::{json, Value};
use std::collections::HashSet;

use super::{
    closed, column_from_json, column_json, CellCompare, Checked, ColumnRef, ExactNumber,
    NumberFormat, RuleValue, TypedTableError, TypedTableIssue,
};
use crate::{
    workflow::{column_identity::AuthenticatedSchema, group_join::exact_label_token},
    Id, Scalar,
};

/// Columns that one step can name.
pub const MAX_LISTED_COLUMNS: usize = 128;
/// Parts of one text.
pub const MAX_TEXT_PARTS: usize = 16;
/// Decimal places of a calculated number.
pub const MAX_CALCULATED_DECIMALS: u8 = 10;
/// The digits of one number in a calculation. A longer one counts as a cell
/// that is no number.
pub const MAX_CALCULATED_DIGITS: usize = 200;

/// What happens to the columns that the step does not name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OtherColumns {
    /// The result has the listed columns only, in the order of the list.
    LeaveOut,
    /// Every column stays in its place, a listed one with its new name. The
    /// texts and calculations follow at the end.
    Keep,
}

/// What a calculation gives when a cell is no such number, or when it would
/// divide by zero. An empty cell is not one of these: its result is empty.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnfitResult {
    /// The step fails.
    Refuse,
    /// An empty cell, counted for the report of the run.
    Empty,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operator {
    Add,
    Subtract,
    Multiply,
    Divide,
}

impl Operator {
    pub const ALL: [Self; 4] = [Self::Add, Self::Subtract, Self::Multiply, Self::Divide];

    fn tag(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Subtract => "subtract",
            Self::Multiply => "multiply",
            Self::Divide => "divide",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TextPart {
    Cell(ColumnRef),
    /// A variable is Text.
    Given(RuleValue),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Operand {
    Cell {
        column: ColumnRef,
        format: NumberFormat,
    },
    /// A typed number has the plain form. A variable is a whole number.
    Given(RuleValue),
}

/// Exact: only `decimals` rounds, half away from zero. The result is written
/// with the decimal sign of the first column.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RowCalculation {
    pub left: Operand,
    pub operator: Operator,
    pub right: Operand,
    /// None for as many places as the exact result has. A division needs them.
    pub decimals: Option<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ColumnValue {
    Cell(ColumnRef),
    Text(Vec<TextPart>),
    Calculation(RowCalculation),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListedColumn {
    /// None keeps the name of a column that is there.
    pub name: Option<String>,
    pub value: ColumnValue,
}

/// The rows stay as they are, in their order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ColumnList {
    pub others: OtherColumns,
    pub unfit: UnfitResult,
    pub columns: Vec<ListedColumn>,
}

const AS_IT_IS: CellCompare = CellCompare::Text { ignore_case: false };

fn given_json(value: &RuleValue) -> Value {
    match value {
        RuleValue::Literal(text) => json!({"kind": "literal", "value": text}),
        RuleValue::Variable(id) => json!({"kind": "variable", "id": id.as_str()}),
    }
}

fn given_from_json(value: &Value) -> Option<RuleValue> {
    match value.get("kind")?.as_str()? {
        "literal" => {
            let text = closed(value, &["kind", "value"])?["value"].as_str()?;
            Some(RuleValue::Literal(text.to_owned()))
        }
        "variable" => {
            let id = closed(value, &["kind", "id"])?["id"].as_str()?;
            Some(RuleValue::Variable(Id::new(id).ok()?))
        }
        _ => None,
    }
}

impl TextPart {
    fn from_json(value: &Value) -> Option<Self> {
        if value.get("kind")? != "cell" {
            return given_from_json(value).map(Self::Given);
        }
        let cell = closed(value, &["kind", "column"])?;
        column_from_json(&cell["column"]).map(Self::Cell)
    }
}

impl Operand {
    fn to_json(&self, columns: &mut std::slice::Iter<'_, ColumnRef>) -> Value {
        match self {
            Self::Cell { format, .. } => json!({
                "kind": "cell",
                "column": columns.next().map(column_json),
                "compare": CellCompare::Number(*format).to_json(),
            }),
            Self::Given(value) => given_json(value),
        }
    }

    fn from_json(value: &Value) -> Option<Self> {
        if value.get("kind")? != "cell" {
            return given_from_json(value).map(Self::Given);
        }
        let cell = closed(value, &["kind", "column", "compare"])?;
        let CellCompare::Number(format) = CellCompare::from_json(&cell["compare"])? else {
            return None;
        };
        let column = column_from_json(&cell["column"])?;
        Some(Self::Cell { column, format })
    }

    fn column(&self) -> Option<(&ColumnRef, CellCompare)> {
        match self {
            Self::Cell { column, format } => Some((column, CellCompare::Number(*format))),
            Self::Given(_) => None,
        }
    }
}

impl RowCalculation {
    fn operands(&self) -> [&Operand; 2] {
        [&self.left, &self.right]
    }

    /// How the result is written.
    pub fn format(&self) -> Option<NumberFormat> {
        self.operands()
            .into_iter()
            .find_map(|operand| match operand {
                Operand::Cell { format, .. } => Some(*format),
                Operand::Given(_) => None,
            })
    }

    fn check(&self) -> Result<(), TypedTableIssue> {
        use TypedTableIssue as E;

        let places = match self.decimals {
            Some(decimals) => decimals <= MAX_CALCULATED_DECIMALS,
            None => self.operator != Operator::Divide,
        };
        if !places || self.format().is_none() {
            return Err(E::Operator);
        }
        for operand in self.operands() {
            if let Operand::Given(RuleValue::Literal(text)) = operand {
                let number = ExactNumber::parse(NumberFormat::PLAIN, text).ok_or(E::Value)?;
                if number.length() > MAX_CALCULATED_DIGITS {
                    return Err(E::Value);
                }
            }
        }
        let zero = |operand: &Operand| {
            matches!(operand, Operand::Given(RuleValue::Literal(text))
                if ExactNumber::parse(NumberFormat::PLAIN, text).is_some_and(|n| n.length() == 0))
        };
        if self.operator == Operator::Divide && zero(&self.right) {
            return Err(E::Value);
        }
        Ok(())
    }
}

impl ColumnValue {
    /// Each column it uses, in the order in which it is saved.
    fn columns(&self) -> Vec<(&ColumnRef, CellCompare)> {
        match self {
            Self::Cell(column) => vec![(column, AS_IT_IS)],
            Self::Text(parts) => {
                let cells = parts.iter().filter_map(|part| match part {
                    TextPart::Cell(column) => Some((column, AS_IT_IS)),
                    TextPart::Given(_) => None,
                });
                cells.collect()
            }
            Self::Calculation(calculation) => {
                let operands = calculation.operands().into_iter();
                operands.filter_map(Operand::column).collect()
            }
        }
    }

    fn variables(&self) -> Vec<(&Id, Scalar)> {
        match self {
            Self::Cell(_) => Vec::new(),
            Self::Text(parts) => {
                let parts = parts.iter().filter_map(|part| match part {
                    TextPart::Given(RuleValue::Variable(id)) => Some((id, Scalar::Text)),
                    _ => None,
                });
                parts.collect()
            }
            Self::Calculation(calculation) => {
                let operands = calculation.operands().into_iter();
                let operands = operands.filter_map(|operand| match operand {
                    Operand::Given(RuleValue::Variable(id)) => Some((id, Scalar::Integer)),
                    _ => None,
                });
                operands.collect()
            }
        }
    }

    fn to_json(&self, columns: &mut std::slice::Iter<'_, ColumnRef>) -> Value {
        match self {
            Self::Cell(_) => json!({
                "kind": "cell",
                "column": columns.next().map(column_json),
            }),
            Self::Text(parts) => {
                let parts = parts.iter().map(|part| match part {
                    TextPart::Cell(_) => json!({
                        "kind": "cell",
                        "column": columns.next().map(column_json),
                    }),
                    TextPart::Given(value) => given_json(value),
                });
                json!({"kind": "text", "parts": parts.collect::<Vec<_>>()})
            }
            Self::Calculation(calculation) => json!({
                "kind": "calculation",
                "left": calculation.left.to_json(columns),
                "operator": calculation.operator.tag(),
                "right": calculation.right.to_json(columns),
                "decimals": calculation.decimals.map_or(String::new(), |n| n.to_string()),
            }),
        }
    }

    fn from_json(value: &Value) -> Option<Self> {
        match value.get("kind")?.as_str()? {
            "cell" => {
                let cell = closed(value, &["kind", "column"])?;
                column_from_json(&cell["column"]).map(Self::Cell)
            }
            "text" => {
                let parts = closed(value, &["kind", "parts"])?["parts"].as_array()?;
                let parts = parts.iter().map(TextPart::from_json);
                parts.collect::<Option<_>>().map(Self::Text)
            }
            "calculation" => {
                let keys = ["kind", "left", "operator", "right", "decimals"];
                let value = closed(value, &keys)?;
                let operator = value["operator"].as_str()?;
                let decimals = match value["decimals"].as_str()? {
                    "" => None,
                    text => {
                        let mut all = 0..=MAX_CALCULATED_DECIMALS;
                        Some(all.find(|n| n.to_string() == text)?)
                    }
                };
                Some(Self::Calculation(RowCalculation {
                    left: Operand::from_json(&value["left"])?,
                    operator: Operator::ALL.into_iter().find(|o| o.tag() == operator)?,
                    right: Operand::from_json(&value["right"])?,
                    decimals,
                }))
            }
            _ => None,
        }
    }

    fn check(&self) -> Result<(), TypedTableIssue> {
        match self {
            Self::Cell(_) => Ok(()),
            Self::Text(parts) if (1..=MAX_TEXT_PARTS).contains(&parts.len()) => Ok(()),
            Self::Text(_) => Err(TypedTableIssue::ValueCount),
            Self::Calculation(calculation) => calculation.check(),
        }
    }
}

impl ColumnList {
    /// Every column the step uses, in the order in which it is saved. One that
    /// is not calculated with is taken as it is, whatever its kind.
    pub(super) fn columns(&self) -> Vec<(&ColumnRef, CellCompare)> {
        let columns = self.columns.iter();
        columns.flat_map(|column| column.value.columns()).collect()
    }

    pub(super) fn variables(&self) -> Vec<(&Id, Scalar)> {
        let columns = self.columns.iter();
        let variables = columns.flat_map(|column| column.value.variables());
        variables.collect()
    }

    /// The listed column that uses this place of `columns`.
    pub(super) fn place(&self, column: usize) -> usize {
        let mut used = 0;
        let ends = self.columns.iter().map(|column| {
            used += column.value.columns().len();
            used
        });
        ends.into_iter().take_while(|end| *end <= column).count()
    }

    pub(super) fn check(&self) -> Checked<()> {
        use TypedTableIssue as E;

        if !(1..=MAX_LISTED_COLUMNS).contains(&self.columns.len()) {
            return Err(E::Count.into());
        }
        for (index, column) in self.columns.iter().enumerate() {
            let at = |issue| TypedTableError {
                issue,
                at: Some(index),
            };
            let named = match &column.name {
                Some(name) => exact_label_token(name),
                None => matches!(column.value, ColumnValue::Cell(_)),
            };
            if !named {
                return Err(at(E::Name));
            }
            column.value.check().map_err(at)?;
            let earlier = &self.columns[..index];
            let same_name =
                |other: &ListedColumn| other.name.is_some() && other.name == column.name;
            if earlier.iter().any(same_name) {
                return Err(at(E::SameName));
            }
            let ColumnValue::Cell(cell) = &column.value else {
                continue;
            };
            // A column that stays in its place has one name.
            let twice = |other: &ListedColumn| {
                matches!(&other.value, ColumnValue::Cell(other_cell)
                    if other_cell.same_identity(cell)
                        && (self.others == OtherColumns::Keep || other.name == column.name))
            };
            if earlier.iter().any(twice) {
                return Err(at(E::DuplicateKey));
            }
        }
        Ok(())
    }

    /// No two columns of the result have one name. Names that are not known yet
    /// are left to the run, which refuses the same.
    pub(super) fn check_names(&self, schema: &AuthenticatedSchema<'_>) -> Checked<()> {
        let mut taken = HashSet::new();
        if self.others == OtherColumns::Keep {
            let listed = |id: &str| {
                let mut columns = self.columns.iter();
                columns.any(|column| {
                    matches!(&column.value, ColumnValue::Cell(cell) if cell.matches_column_id(id))
                })
            };
            let there = schema.available_column_captions().into_iter().flatten();
            taken.extend(there.filter(|(id, _)| !listed(id)).map(|(_, name)| name));
        }
        for (index, column) in self.columns.iter().enumerate() {
            let name = match (&column.name, &column.value) {
                (Some(name), _) => Some(name.as_str()),
                (None, ColumnValue::Cell(cell)) => schema.column_caption(cell),
                (None, _) => None,
            };
            if name.is_some_and(|name| !taken.insert(name)) {
                return Err(TypedTableError {
                    issue: TypedTableIssue::SameName,
                    at: Some(index),
                });
            }
        }
        Ok(())
    }

    /// `columns` are those of `columns()`, in the same order.
    pub(super) fn to_json(&self, columns: &[ColumnRef]) -> Value {
        let mut columns = columns.iter();
        let listed = self.columns.iter().map(|column| {
            json!({
                "name": column.name.as_deref().unwrap_or_default(),
                "value": column.value.to_json(&mut columns),
            })
        });
        let listed: Vec<_> = listed.collect();
        json!({
            "others": match self.others {
                OtherColumns::LeaveOut => "leave_out",
                OtherColumns::Keep => "keep",
            },
            "unfit": match self.unfit {
                UnfitResult::Refuse => "refuse",
                UnfitResult::Empty => "empty",
            },
            "columns": listed,
        })
    }

    pub(super) fn from_json(value: &Value) -> Option<Self> {
        let root = closed(value, &["others", "unfit", "columns"])?;
        let columns = root["columns"].as_array()?.iter().map(|column| {
            let column = closed(column, &["name", "value"])?;
            let name = column["name"].as_str()?;
            Some(ListedColumn {
                name: (!name.is_empty()).then(|| name.to_owned()),
                value: ColumnValue::from_json(&column["value"])?,
            })
        });
        Some(Self {
            others: match root["others"].as_str()? {
                "leave_out" => OtherColumns::LeaveOut,
                "keep" => OtherColumns::Keep,
                _ => return None,
            },
            unfit: match root["unfit"].as_str()? {
                "refuse" => UnfitResult::Refuse,
                "empty" => UnfitResult::Empty,
                _ => return None,
            },
            columns: columns.collect::<Option<_>>()?,
        })
    }

    /// Point the saved form of a copied step at the copied variables.
    pub(super) fn rebind(saved: &mut Value, copied: &impl Fn(&str) -> Option<String>) {
        fn given(value: &mut Value, copied: &impl Fn(&str) -> Option<String>) {
            if value["kind"] != "variable" {
                return;
            }
            if let Some(copy) = value["id"].as_str().and_then(copied) {
                value["id"] = copy.into();
            }
        }
        for column in saved["columns"].as_array_mut().into_iter().flatten() {
            let value = &mut column["value"];
            if value["kind"] == "text" {
                let parts = value["parts"].as_array_mut().into_iter().flatten();
                parts.for_each(|part| given(part, copied));
            } else if value["kind"] == "calculation" {
                given(&mut value["left"], copied);
                given(&mut value["right"], copied);
            }
        }
    }
}
