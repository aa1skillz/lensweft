//! Sort, Filter, Group, Map columns and Lookup version 2: the step itself says how it compares.
//!
//! A sort key, a filter rule or a calculation stores its comparison: Text, Number with its
//! separators, or Date with its pattern. Nothing is taken from the region of a
//! computer and nothing is guessed when the step runs. This module holds the
//! saved form and its checks; it reads no table and grants no authority.
use std::{
    cmp::Ordering,
    collections::HashMap,
    hash::{Hash, Hasher},
};

use serde_json::{json, Map, Value};

use super::{
    column_identity::{
        encode_with_names, readable_table, verify_typed_columns, writes_table, AuthenticatedSchema,
        ColumnIdentityError, ColumnRef, SortDirection,
    },
    group_join::group::ID as GROUP_ID,
    predicate::FILTER_ID,
    sort_binding::SORT_ID,
    JsonLiteral,
};
use crate::formula::{formula_step, FORMULA_STEP};
use crate::script::{is_script_step, script_step_for};
use crate::{
    Action, Bindings, CatalogAction, Date, EditError, Id, Input, Scalar, Scope, Variable,
    WorkflowDocument,
};

mod columns;
mod group;
mod lookup;
pub use columns::{
    ColumnList, ColumnValue, ListedColumn, Operand, Operator, OtherColumns, RowCalculation,
    TextPart, UnfitResult, MAX_CALCULATED_DECIMALS, MAX_CALCULATED_DIGITS, MAX_LISTED_COLUMNS,
    MAX_TEXT_PARTS,
};
pub use group::{
    Calculation, EmptyKeys, GroupKey, NamedCalculation, TypedGroup, UnfitCells, Work,
    MAX_AVERAGE_DECIMALS,
};
pub use lensweft_catalog::{DATA_LOOKUP_ID, DATA_MAP_COLUMNS_ID, TYPED_TABLE_VERSION};
pub use lookup::{NoRow, SeveralRows, TypedLookup};
/// Sort keys, filter rules, group keys or calculations of one step.
pub const MAX_TYPED_RULES: usize = 32;
/// Values of one "is one of" rule.
pub const MAX_RULE_VALUES: usize = 1000;
pub(super) const MAX_CONFIG_BYTES: usize = 64 * 1024;

/// The date patterns a comparison can name: the ones Parse Date reads.
pub const DATE_PATTERNS: [&str; 3] = ["yyyy-MM-dd", "dd/MM/yyyy", "MM/dd/yyyy"];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Separator {
    Dot,
    Comma,
}

impl Separator {
    fn tag(self) -> &'static str {
        match self {
            Self::Dot => ".",
            Self::Comma => ",",
        }
    }

    fn byte(self) -> u8 {
        self.tag().as_bytes()[0]
    }

    fn from_tag(tag: &str) -> Option<Self> {
        [Self::Dot, Self::Comma]
            .into_iter()
            .find(|s| s.tag() == tag)
    }
}

/// How the numbers of a column are written. One sign serves one purpose.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NumberFormat {
    decimal: Separator,
    group: Option<Separator>,
}

impl NumberFormat {
    /// How a step itself writes a number: `-1234.5`.
    pub const PLAIN: Self = Self {
        decimal: Separator::Dot,
        group: None,
    };

    pub fn new(decimal: Separator, group: Option<Separator>) -> Option<Self> {
        (group != Some(decimal)).then_some(Self { decimal, group })
    }

    pub fn decimal(self) -> Separator {
        self.decimal
    }

    pub fn group(self) -> Option<Separator> {
        self.group
    }
}

/// A decimal number of any length, read in place and never rounded.
///
/// One leading `-` and ASCII digits. A decimal sign needs a digit on each
/// side. Group signs are optional, but then each one stands exactly where
/// thousands end and the number does not start with 0. Everything else,
/// also a space, a plus sign, an exponent or a currency, is no number.
#[derive(Clone, Copy, Debug)]
pub struct ExactNumber<'a> {
    negative: bool,
    /// Without leading zeros; it can still hold group signs.
    integer: &'a [u8],
    /// The digits in `integer`.
    digits: usize,
    /// Without trailing zeros.
    fraction: &'a [u8],
}

impl<'a> ExactNumber<'a> {
    pub fn parse(format: NumberFormat, text: &'a str) -> Option<Self> {
        let text = text.as_bytes();
        let (negative, text) = match text {
            [b'-', rest @ ..] => (true, rest),
            _ => (false, text),
        };
        let numeric = |text: &[u8]| !text.is_empty() && text.iter().all(u8::is_ascii_digit);
        let decimal = format.decimal.byte();
        let (mut integer, mut fraction) = match text.iter().position(|&byte| byte == decimal) {
            Some(at) => (&text[..at], &text[at + 1..]),
            None => (text, &[][..]),
        };
        if integer.len() < text.len() && !numeric(fraction) {
            return None;
        }
        let digits = match format.group.map(Separator::byte) {
            Some(group) if integer.contains(&group) => {
                let mut parts = integer.split(|&byte| byte == group);
                let first = parts.next()?;
                if !numeric(first) || first.len() > 3 || first[0] == b'0' {
                    return None;
                }
                let mut digits = first.len();
                for part in parts {
                    if part.len() != 3 || !numeric(part) {
                        return None;
                    }
                    digits += 3;
                }
                digits
            }
            _ => {
                if !numeric(integer) {
                    return None;
                }
                while let [b'0', rest @ ..] = integer {
                    integer = rest;
                }
                integer.len()
            }
        };
        while let [rest @ .., b'0'] = fraction {
            fraction = rest;
        }
        Some(Self {
            negative: negative && digits + fraction.len() > 0,
            integer,
            digits,
            fraction,
        })
    }

    fn size(&self, other: &Self) -> Ordering {
        let plain = |number: &Self| number.digits == number.integer.len();
        self.digits
            .cmp(&other.digits)
            .then_with(|| {
                if plain(self) && plain(other) {
                    return self.integer.cmp(other.integer);
                }
                let digits = |number: &Self| {
                    let bytes = number.integer.iter().copied();
                    bytes.filter(u8::is_ascii_digit)
                };
                digits(self).cmp(digits(other))
            })
            .then_with(|| self.fraction.cmp(other.fraction))
    }

    /// How many digits it has, without needless zeros. 0 for zero.
    pub fn length(&self) -> usize {
        self.digits + self.fraction.len()
    }

    pub fn is_negative(&self) -> bool {
        self.negative
    }

    /// The digits before the decimal sign, the last one first. None for zero.
    pub fn whole_digits_from_the_right(&self) -> impl Iterator<Item = u8> + '_ {
        let bytes = self.integer.iter().rev().copied();
        bytes.filter(u8::is_ascii_digit)
    }

    /// The digits after the decimal sign, without zeros at the end.
    pub fn fraction(&self) -> &'a [u8] {
        self.fraction
    }

    /// A rough rank below 2^63 for quick sorting: a smaller number never has
    /// the greater rank. Numbers of one rank still have to be compared.
    pub fn rank(&self) -> u64 {
        const DIGITS: usize = 16;
        const HALF: u64 = 1 << 62;
        let digits = self.integer.iter().filter(|byte| byte.is_ascii_digit());
        let digits = digits.chain(self.fraction).copied();
        let digits = digits.chain(std::iter::repeat(b'0')).take(DIGITS);
        let size = match u8::try_from(self.digits) {
            // 10^16 is less than 2^54, so the length stays above the digits.
            Ok(length) => {
                digits.fold(0, |sum, digit| sum * 10 + u64::from(digit - b'0'))
                    | u64::from(length) << 54
            }
            Err(_) => HALF - 1,
        };
        if self.negative {
            HALF - 1 - size
        } else {
            HALF + size
        }
    }
}

impl Ord for ExactNumber<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.negative, other.negative) {
            (false, false) => self.size(other),
            (true, true) => other.size(self),
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
        }
    }
}

impl PartialOrd for ExactNumber<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for ExactNumber<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for ExactNumber<'_> {}

impl Hash for ExactNumber<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.negative.hash(state);
        self.digits.hash(state);
        for digit in self.integer.iter().filter(|byte| byte.is_ascii_digit()) {
            state.write_u8(*digit);
        }
        self.fraction.hash(state);
    }
}

/// How the cells of one column are compared.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CellCompare {
    /// Exact text. `ignore_case` uses the Unicode default case folding, the
    /// same on every computer. A sort then follows the Vietnamese alphabet;
    /// the rules of Filter, Lookup and If compare the folded character codes.
    Text {
        ignore_case: bool,
    },
    Number(NumberFormat),
    /// One of [`DATE_PATTERNS`].
    Date(DatePattern),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DatePattern(&'static str);

impl DatePattern {
    pub fn new(pattern: &str) -> Option<Self> {
        DATE_PATTERNS.into_iter().find(|p| *p == pattern).map(Self)
    }

    pub fn as_str(self) -> &'static str {
        self.0
    }
}

impl CellCompare {
    /// The type of a variable that can give a value to compare with.
    pub fn variable_type(self) -> Scalar {
        match self {
            Self::Text { .. } => Scalar::Text,
            Self::Number(_) => Scalar::Integer,
            Self::Date(_) => Scalar::Date,
        }
    }

    /// A whole number column, such as the count of Group, is only a number.
    pub(super) fn reads(self, column: Scalar) -> bool {
        column == Scalar::Text || column == Scalar::Integer && matches!(self, Self::Number(_))
    }

    pub(super) fn to_json(self) -> Value {
        match self {
            Self::Text { ignore_case } => json!({"kind": "text", "ignore_case": ignore_case}),
            Self::Number(NumberFormat { decimal, group }) => json!({
                "kind": "number",
                "decimal": decimal.tag(),
                "group": group.map_or("", Separator::tag),
            }),
            Self::Date(pattern) => json!({"kind": "date", "pattern": pattern.0}),
        }
    }

    pub(super) fn from_json(value: &Value) -> Option<Self> {
        match value.get("kind")?.as_str()? {
            "text" => {
                let value = closed(value, &["kind", "ignore_case"])?;
                let ignore_case = value["ignore_case"].as_bool()?;
                Some(Self::Text { ignore_case })
            }
            "number" => {
                let value = closed(value, &["kind", "decimal", "group"])?;
                let group = match value["group"].as_str()? {
                    "" => None,
                    tag => Some(Separator::from_tag(tag)?),
                };
                NumberFormat::new(Separator::from_tag(value["decimal"].as_str()?)?, group)
                    .map(Self::Number)
            }
            "date" => {
                let value = closed(value, &["kind", "pattern"])?;
                DatePattern::new(value["pattern"].as_str()?).map(Self::Date)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypedSortKey {
    pub column: ColumnRef,
    pub direction: SortDirection,
    pub compare: CellCompare,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleOperator {
    Is,
    IsNot,
    Less,
    AtMost,
    Greater,
    AtLeast,
    Between,
    Contains,
    StartsWith,
    EndsWith,
    OneOf,
    IsEmpty,
    IsNotEmpty,
}

impl RuleOperator {
    pub const ALL: [Self; 13] = [
        Self::Is,
        Self::IsNot,
        Self::Less,
        Self::AtMost,
        Self::Greater,
        Self::AtLeast,
        Self::Between,
        Self::Contains,
        Self::StartsWith,
        Self::EndsWith,
        Self::OneOf,
        Self::IsEmpty,
        Self::IsNotEmpty,
    ];

    pub(super) fn tag(self) -> &'static str {
        match self {
            Self::Is => "eq",
            Self::IsNot => "ne",
            Self::Less => "lt",
            Self::AtMost => "le",
            Self::Greater => "gt",
            Self::AtLeast => "ge",
            Self::Between => "between",
            Self::Contains => "contains",
            Self::StartsWith => "starts_with",
            Self::EndsWith => "ends_with",
            Self::OneOf => "one_of",
            Self::IsEmpty => "is_empty",
            Self::IsNotEmpty => "is_not_empty",
        }
    }

    pub(super) fn from_tag(tag: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|operator| operator.tag() == tag)
    }

    /// Whether this operator looks for a part of a text.
    pub fn searches(self) -> bool {
        matches!(self, Self::Contains | Self::StartsWith | Self::EndsWith)
    }

    /// How many values a rule with this operator has.
    pub fn values(self) -> std::ops::RangeInclusive<usize> {
        match self {
            Self::IsEmpty | Self::IsNotEmpty => 0..=0,
            Self::Between => 2..=2,
            Self::OneOf => 1..=MAX_RULE_VALUES,
            _ => 1..=1,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RuleValue {
    /// Text as it is, a number as `-1234.5`, or a date as `yyyy-MM-dd`,
    /// whatever the column looks like.
    Literal(String),
    Variable(Id),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypedRule {
    pub column: ColumnRef,
    pub compare: CellCompare,
    pub operator: RuleOperator,
    /// For Between the first and the last value; both belong to the range.
    pub values: Vec<RuleValue>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleMatch {
    All,
    Any,
}

impl RuleMatch {
    pub(super) fn tag(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Any => "any",
        }
    }

    pub(super) fn from_tag(tag: &str) -> Option<Self> {
        [Self::All, Self::Any].into_iter().find(|m| m.tag() == tag)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MatchingRows {
    Keep,
    Remove,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypedCondition {
    pub rule_match: RuleMatch,
    pub rows: MatchingRows,
    pub rules: Vec<TypedRule>,
}

/// What a table step of version 2 is configured with.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TypedTableConfig {
    Sort(Vec<TypedSortKey>),
    Filter(TypedCondition),
    Group(TypedGroup),
    Columns(ColumnList),
    Lookup(TypedLookup),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TypedTableIssue {
    Shape,
    TooLarge,
    /// No key, rule, column or calculation, or too many.
    Count,
    Column(ColumnIdentityError),
    /// The keys of one step name different states of the table.
    MixedSnapshot,
    DuplicateKey,
    /// The operator or the calculation does not go with this comparison.
    Operator,
    ValueCount,
    /// A typed value that is not a number or a date in the plain form, or an
    /// empty text to look for.
    Value,
    /// The first value of a range is after the last one.
    Range,
    /// A variable that does not exist or has another type.
    Variable,
    /// The name of a new column is empty or too long, or has a line break.
    Name,
    /// The result would have two columns with this name.
    SameName,
    /// An earlier calculation reads this column in another way.
    OtherReading,
    Table,
    Destination,
}

/// What is wrong, and with which key or rule, counted from 0. In a group the
/// calculations follow the keys.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TypedTableError {
    pub issue: TypedTableIssue,
    pub at: Option<usize>,
}

impl From<TypedTableIssue> for TypedTableError {
    fn from(issue: TypedTableIssue) -> Self {
        Self { issue, at: None }
    }
}

type Checked<T> = Result<T, TypedTableError>;

pub(crate) fn closed<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Map<String, Value>> {
    let object = value.as_object()?;
    let exact = object.len() == keys.len() && keys.iter().all(|key| object.contains_key(*key));
    exact.then_some(object)
}

/// The tagged form that a List literal stores, from plain JSON.
fn tagged(value: &Value) -> Value {
    let (kind, value) = match value {
        Value::Object(fields) => {
            let fields = fields.iter().map(|(k, v)| (k.clone(), tagged(v)));
            ("Record", Value::Object(fields.collect()))
        }
        Value::Array(items) => ("List", items.iter().map(tagged).collect()),
        Value::Bool(_) => ("Boolean", value.clone()),
        _ => ("Text", value.clone()),
    };
    json!({"type": kind, "value": value})
}

fn untagged(value: &Value) -> Option<Value> {
    let tagged = closed(value, &["type", "value"])?;
    let value = &tagged["value"];
    match tagged["type"].as_str()? {
        "Record" => {
            let fields = value.as_object()?.iter();
            let fields = fields.map(|(k, v)| Some((k.clone(), untagged(v)?)));
            fields.collect::<Option<Map<_, _>>>().map(Value::Object)
        }
        "List" => value.as_array()?.iter().map(untagged).collect(),
        "Boolean" => value.is_boolean().then(|| value.clone()),
        "Text" => value.is_string().then(|| value.clone()),
        _ => None,
    }
}

pub(super) fn column_json(column: &ColumnRef) -> Value {
    let fields = column.identity_fields().into_iter();
    Value::Object(fields.map(|(k, v)| (k.to_owned(), v.into())).collect())
}

pub(super) fn column_from_json(value: &Value) -> Option<ColumnRef> {
    let keys = [
        "table_id",
        "provider_id",
        "schema_id",
        "schema_revision",
        "column_id",
    ];
    let value = closed(value, &keys)?;
    let field = |key: &str| value[key].as_str();
    ColumnRef::new(
        Id::new(field("table_id")?).ok()?,
        field("provider_id")?.into(),
        field("schema_id")?.into(),
        field("schema_revision")?.into(),
        field("column_id")?.into(),
    )
    .ok()
}

impl TypedRule {
    fn to_json(&self, column: &ColumnRef) -> Value {
        json!({
            "column": column_json(column),
            "compare": self.compare.to_json(),
            "op": self.operator.tag(),
            "values": values_json(&self.values),
        })
    }

    fn from_json(value: &Value) -> Option<Self> {
        let rule = closed(value, &["column", "compare", "op", "values"])?;
        Some(Self {
            column: column_from_json(&rule["column"])?,
            compare: CellCompare::from_json(&rule["compare"])?,
            operator: RuleOperator::from_tag(rule["op"].as_str()?)?,
            values: values_from_json(&rule["values"])?,
        })
    }

    fn check(&self) -> Result<(), TypedTableIssue> {
        check_comparison(self.compare, self.operator, &self.values)
    }
}

pub(super) fn values_json(values: &[RuleValue]) -> Value {
    let values = values.iter().map(|value| match value {
        RuleValue::Literal(text) => json!({"kind": "literal", "value": text}),
        RuleValue::Variable(id) => json!({"kind": "variable", "id": id.as_str()}),
    });
    values.collect()
}

pub(super) fn values_from_json(values: &Value) -> Option<Vec<RuleValue>> {
    let values = values.as_array()?.iter();
    let values = values.map(|value| match value.get("kind")?.as_str()? {
        "literal" => {
            let text = closed(value, &["kind", "value"])?["value"].as_str()?;
            Some(RuleValue::Literal(text.to_owned()))
        }
        "variable" => {
            let id = closed(value, &["kind", "id"])?["id"].as_str()?;
            Some(RuleValue::Variable(Id::new(id).ok()?))
        }
        _ => None,
    });
    values.collect()
}

/// Whether the operator and its values go with this way to read.
pub(super) fn check_comparison(
    compare: CellCompare,
    operator: RuleOperator,
    values: &[RuleValue],
) -> Result<(), TypedTableIssue> {
    use TypedTableIssue as E;

    let is_text = matches!(compare, CellCompare::Text { .. });
    if operator.searches() && !is_text {
        return Err(E::Operator);
    }
    if !operator.values().contains(&values.len()) {
        return Err(E::ValueCount);
    }
    let literals = values.iter().filter_map(|value| match value {
        RuleValue::Literal(text) => Some(text.as_str()),
        RuleValue::Variable(_) => None,
    });
    // Both ends of a range are typed when this finds two values.
    let ends_in_order = |order: Option<Ordering>| {
        if operator == RuleOperator::Between && order.is_some_and(Ordering::is_gt) {
            return Err(E::Range);
        }
        Ok(())
    };
    match compare {
        CellCompare::Text { .. } => {
            if operator.searches() && literals.into_iter().any(str::is_empty) {
                return Err(E::Value);
            }
            Ok(())
        }
        CellCompare::Number(_) => {
            let numbers: Vec<_> = literals
                .map(|text| ExactNumber::parse(NumberFormat::PLAIN, text).ok_or(E::Value))
                .collect::<Result<_, _>>()?;
            ends_in_order(numbers.first().zip(numbers.get(1)).map(|(a, b)| a.cmp(b)))
        }
        CellCompare::Date(_) => {
            let dates: Vec<_> = literals
                .map(|text| Date::from_wire(text).map(Date::components).ok_or(E::Value))
                .collect::<Result<_, _>>()?;
            ends_in_order(dates.first().zip(dates.get(1)).map(|(a, b)| a.cmp(b)))
        }
    }
}
impl TypedTableConfig {
    pub fn action_id(&self) -> &'static str {
        match self {
            Self::Sort(_) => SORT_ID,
            Self::Filter(_) => FILTER_ID,
            Self::Group(_) => GROUP_ID,
            Self::Columns(_) => DATA_MAP_COLUMNS_ID,
            Self::Lookup(_) => DATA_LOOKUP_ID,
        }
    }

    /// The column and the comparison of each key or rule, then of each
    /// calculation that has a column. See `takes_any` for the columns that are
    /// not compared.
    pub fn columns(&self) -> Vec<(&ColumnRef, CellCompare)> {
        match self {
            Self::Sort(keys) => keys.iter().map(|key| (&key.column, key.compare)).collect(),
            Self::Filter(condition) => {
                let rules = condition.rules.iter();
                rules.map(|rule| (&rule.column, rule.compare)).collect()
            }
            Self::Group(group) => group.columns(),
            Self::Columns(list) => list.columns(),
            Self::Lookup(lookup) => {
                let rules = lookup.rules.iter();
                let rules = rules.map(|rule| (&rule.column, rule.compare));
                let exact = CellCompare::Text { ignore_case: false };
                rules.chain([(&lookup.result, exact)]).collect()
            }
        }
    }

    /// Whether the step only passes on the cells of this place in `columns`, so
    /// that the column can be of any kind.
    pub fn takes_any(&self, column: usize) -> bool {
        match self {
            Self::Columns(list) => {
                let columns = list.columns();
                !matches!(columns.get(column), Some((_, CellCompare::Number(_))))
            }
            Self::Lookup(lookup) => column == lookup.rules.len(),
            _ => false,
        }
    }

    /// The rules that a row of the table has to meet.
    fn rules(&self) -> &[TypedRule] {
        match self {
            Self::Filter(condition) => &condition.rules,
            Self::Lookup(lookup) => &lookup.rules,
            Self::Sort(_) | Self::Group(_) | Self::Columns(_) => &[],
        }
    }

    /// The variables that give values to rules, with the type each must have.
    pub fn variables(&self) -> Vec<(&Id, Scalar)> {
        if let Self::Columns(list) = self {
            return list.variables();
        }
        self.rules()
            .iter()
            .flat_map(|rule| {
                rule.values.iter().filter_map(|value| match value {
                    RuleValue::Variable(id) => Some((id, rule.compare.variable_type())),
                    RuleValue::Literal(_) => None,
                })
            })
            .collect()
    }

    /// The key, rule or calculation of this place in `columns`.
    fn place(&self, column: usize) -> usize {
        let group = match self {
            Self::Group(group) => group,
            Self::Columns(list) => return list.place(column),
            Self::Sort(_) | Self::Filter(_) | Self::Lookup(_) => return column,
        };
        let calculations = group.calculations.iter().enumerate();
        let with_column = calculations.filter(|(_, one)| one.column().is_some());
        let mut places = with_column.map(|(at, _)| group.keys.len() + at);
        match column.checked_sub(group.keys.len()) {
            Some(calculation) => places.nth(calculation).unwrap_or(column),
            None => column,
        }
    }

    /// Everything that can be told without a workflow or a table.
    fn check(&self) -> Checked<()> {
        use TypedTableIssue as E;

        let columns = self.columns();
        match self {
            // Counting all rows needs no column.
            Self::Group(group) => group.check()?,
            Self::Columns(list) => list.check()?,
            Self::Lookup(lookup) => {
                if !(1..=MAX_TYPED_RULES).contains(&lookup.rules.len()) {
                    return Err(E::Count.into());
                }
                lookup.check()?;
            }
            _ if !(1..=MAX_TYPED_RULES).contains(&columns.len()) => return Err(E::Count.into()),
            _ => {}
        }
        for (index, (column, _)) in columns.iter().enumerate() {
            let at = |issue| TypedTableError {
                issue,
                at: Some(self.place(index)),
            };
            if !column.same_snapshot(columns[0].0) {
                return Err(at(E::MixedSnapshot));
            }
            let same = |(earlier, _): &&(&ColumnRef, _)| earlier.same_identity(column);
            if let Some((earlier, _)) = columns[..index].iter().find(same) {
                if matches!(self, Self::Sort(_)) {
                    return Err(at(E::DuplicateKey));
                }
                // One column has one name.
                if !earlier.same_column(column) {
                    return Err(at(E::Column(ColumnIdentityError::InvalidIdentity)));
                }
            }
            if let Some(rule) = self.rules().get(index) {
                rule.check().map_err(at)?;
            }
        }
        Ok(())
    }

    /// The one literal this step stores, with these column references.
    fn encode(&self, columns: &[ColumnRef]) -> Checked<JsonLiteral> {
        let value = match self {
            Self::Sort(keys) => {
                let keys = keys.iter().zip(columns).map(|(key, column)| {
                    let direction = match key.direction {
                        SortDirection::Asc => "asc",
                        SortDirection::Desc => "desc",
                    };
                    json!({
                        "column": column_json(column),
                        "direction": direction,
                        "compare": key.compare.to_json(),
                    })
                });
                json!({"kind": "literal", "value": tagged(&keys.collect())})
            }
            Self::Filter(condition) => {
                let rules = condition.rules.iter().zip(columns);
                json!({
                    "match": condition.rule_match.tag(),
                    "rows": match condition.rows {
                        MatchingRows::Keep => "keep",
                        MatchingRows::Remove => "remove",
                    },
                    "rules": rules.map(|(rule, column)| rule.to_json(column)).collect::<Vec<_>>(),
                })
            }
            Self::Group(group) => group.to_json(columns),
            Self::Columns(list) => list.to_json(columns),
            Self::Lookup(lookup) => lookup.to_json(columns),
        };
        let literal = JsonLiteral::from_projected(value).map_err(|_| TypedTableIssue::Shape)?;
        if literal.compact_wire_bytes() > MAX_CONFIG_BYTES {
            return Err(TypedTableIssue::TooLarge.into());
        }
        Ok(literal)
    }

    /// Configuration only. It is no proof that a column exists.
    fn decode(id: &str, literal: &JsonLiteral) -> Checked<Self> {
        use TypedTableIssue as E;

        if literal.compact_wire_bytes() > MAX_CONFIG_BYTES {
            return Err(E::TooLarge.into());
        }
        let sort = |value: &Value| {
            let binding = closed(value, &["kind", "value"])?;
            let keys = untagged(&binding["value"])?;
            let keys = keys.as_array()?.iter().map(|key| {
                let key = closed(key, &["column", "direction", "compare"])?;
                Some(TypedSortKey {
                    column: column_from_json(&key["column"])?,
                    direction: SortDirection::parse(key["direction"].as_str()?).ok()?,
                    compare: CellCompare::from_json(&key["compare"])?,
                })
            });
            let keys = keys.collect::<Option<_>>()?;
            (binding["kind"] == "literal").then_some(Self::Sort(keys))
        };
        let filter = |value: &Value| {
            let root = closed(value, &["match", "rows", "rules"])?;
            let rules = root["rules"].as_array()?.iter().map(TypedRule::from_json);
            Some(Self::Filter(TypedCondition {
                rule_match: RuleMatch::from_tag(root["match"].as_str()?)?,
                rows: match root["rows"].as_str()? {
                    "keep" => MatchingRows::Keep,
                    "remove" => MatchingRows::Remove,
                    _ => return None,
                },
                rules: rules.collect::<Option<_>>()?,
            }))
        };
        let config = match id {
            SORT_ID => sort(literal.as_value()),
            FILTER_ID => filter(literal.as_value()),
            GROUP_ID => TypedGroup::from_json(literal.as_value()).map(Self::Group),
            DATA_MAP_COLUMNS_ID => ColumnList::from_json(literal.as_value()).map(Self::Columns),
            DATA_LOOKUP_ID => TypedLookup::from_json(literal.as_value()).map(Self::Lookup),
            _ => None,
        }
        .ok_or(E::Shape)?;
        config.check()?;
        Ok(config)
    }

    /// Check this configuration against the live columns of `source` and the
    /// variables of the workflow, then make the step. The caller still has to
    /// put it into the workflow as one edit.
    pub(super) fn action(
        &self,
        document: &WorkflowDocument,
        source: &Id,
        destination: &Id,
        declare: &[Variable],
        proof: &AuthenticatedSchema<'_>,
    ) -> Checked<Action> {
        use TypedTableIssue as E;

        self.check()?;
        if !readable_table(document, source) {
            return Err(E::Table.into());
        }
        let columns = self.columns();
        verify_typed_columns(
            document,
            source,
            proof,
            columns.iter().map(|(column, _)| *column),
            |index, kind, nullable| {
                let compare = columns[index].1;
                self.takes_any(index) || compare.reads(kind) && !nullable
            },
        )
        .map_err(E::Column)?;
        if let Self::Group(group) = self {
            let keys = group.keys.iter();
            group.check_names(keys.filter_map(|key| proof.column_caption(&key.column)))?;
        }
        if let Self::Columns(list) = self {
            list.check_names(proof)?;
        }
        let (output, writable) = match self {
            Self::Lookup(_) => ("value", writable_text(document, destination)),
            _ => ("table", writes_table(document, declare, destination)),
        };
        if !writable || destination == source {
            return Err(E::Destination.into());
        }
        for (id, ty) in self.variables() {
            let mut declared = document.variables().iter().filter(|v| &v.id == id);
            let own = matches!(self, Self::Lookup(_)) && id == destination;
            if own || declared.next().is_none_or(|variable| variable.ty != ty) {
                return Err(E::Variable.into());
            }
        }
        let named = proof.with_names(columns.into_iter().map(|(column, _)| column));
        let literal = encode_with_names(&named, |columns| self.encode(columns))?;
        let mut bindings = Bindings {
            inputs: [("table".into(), Input::Variable(source.clone()))].into(),
            outputs: [(output.into(), destination.clone())].into(),
        };
        let mut sort_columns = None;
        match self {
            Self::Sort(_) => sort_columns = Some(literal),
            Self::Filter(_) => {
                let condition = Input::Json(literal);
                bindings.inputs.insert("condition".into(), condition);
            }
            Self::Group(_) | Self::Columns(_) | Self::Lookup(_) => {
                let options = Input::Json(literal);
                bindings.inputs.insert("options".into(), options);
            }
        }
        Ok(Action::Catalog(Box::new(CatalogAction {
            id: self.action_id(),
            version: TYPED_TABLE_VERSION,
            bindings,
            text_parts: None,
            sort_columns,
        })))
    }
}

fn writable_text(document: &WorkflowDocument, id: &Id) -> bool {
    let mut declared = document.variables().iter().filter(|one| &one.id == id);
    declared.next().is_some_and(|variable| {
        variable.ty == Scalar::Text && matches!(variable.scope, Scope::Local | Scope::Output)
    })
}

/// Whether this exact profile stores its comparison.
pub fn is_typed_table(id: &str, version: u32) -> bool {
    version == TYPED_TABLE_VERSION
        && matches!(
            id,
            SORT_ID | FILTER_ID | GROUP_ID | DATA_MAP_COLUMNS_ID | DATA_LOOKUP_ID
        )
}

/// Read back what a saved step of version 2 is configured with. A fresh proof
/// is still needed to change it.
pub fn saved_typed_table(node: &CatalogAction) -> Option<TypedTableConfig> {
    if !is_typed_table(node.id, node.version) {
        return None;
    }
    let input = |key: &str| match node.bindings.inputs.get(key)? {
        Input::Json(literal) => Some(literal),
        _ => None,
    };
    let literal = match node.id {
        FILTER_ID => input("condition")?,
        GROUP_ID | DATA_MAP_COLUMNS_ID | DATA_LOOKUP_ID => input("options")?,
        _ => node.sort_columns.as_ref()?,
    };
    TypedTableConfig::decode(node.id, literal).ok()
}

impl CatalogAction {
    /// Variables that a step reads inside its settings, with the type it
    /// needs. [`Bindings::inputs`] names all the others.
    pub fn rule_variables(&self) -> Vec<(Id, Scalar)> {
        if let Some(parts) = self.message_parts() {
            return parts
                .iter()
                .filter_map(crate::MessagePart::reference)
                .map(|(id, ty)| (id.clone(), ty))
                .collect();
        }
        if let Some(recipe) = crate::recipe::find(self.id, self.version) {
            return recipe.piece_variables(&self.bindings);
        }
        if (self.id, self.version) == FORMULA_STEP {
            let step = formula_step(&self.bindings);
            let variables = step.iter().flat_map(|(formula, _)| formula.variables());
            return variables.map(|(id, ty)| (id.clone(), ty)).collect();
        }
        if is_script_step((self.id, self.version)) {
            let inputs = script_step_for((self.id, self.version), &self.bindings)
                .map_or_else(Vec::new, |script| script.inputs);
            let variables = inputs.into_iter();
            return variables.map(|given| (given.variable, given.ty)).collect();
        }
        let Some(config) = saved_typed_table(self) else {
            return Vec::new();
        };
        let variables = config.variables().into_iter();
        variables.map(|(id, ty)| (id.clone(), ty)).collect()
    }

    /// Point the rules of a copied step at the copied variables. Typed values
    /// stay as saved, also when their text is the name of a variable.
    pub(crate) fn rebind_rule_variables(
        &mut self,
        copies: &HashMap<&Id, &Id>,
    ) -> Result<(), EditError> {
        if let Some(parts) = &mut self.text_parts {
            for part in parts {
                part.rebind(copies);
            }
            return Ok(());
        }
        let copied = |(id, _): &(Id, Scalar)| copies.contains_key(id);
        if !self.rule_variables().iter().any(copied) {
            return Ok(());
        }
        if let Some(recipe) = crate::recipe::find(self.id, self.version) {
            return recipe.rebind(&mut self.bindings, |id| {
                if let Some(copy) = copies.get(&*id) {
                    *id = (*copy).clone();
                }
            });
        }
        if (self.id, self.version) == FORMULA_STEP {
            let step = formula_step(&self.bindings);
            let (mut formula, _) = step.ok_or(EditError::InvalidBinding)?;
            formula.rebind(|id| {
                if let Some(copy) = copies.get(&*id) {
                    *id = (*copy).clone();
                }
            });
            let setting = formula.setting().map_err(|_| EditError::InvalidBinding)?;
            let inputs = &mut self.bindings.inputs;
            inputs.insert("formula".to_owned(), Input::Json(setting));
            return Ok(());
        }
        if is_script_step((self.id, self.version)) {
            let script = script_step_for((self.id, self.version), &self.bindings);
            let mut script = script.ok_or(EditError::InvalidBinding)?;
            for given in &mut script.inputs {
                if let Some(copy) = copies.get(&given.variable) {
                    given.variable = (*copy).clone();
                }
            }
            let setting = script.setting().map_err(|_| EditError::InvalidBinding)?;
            let inputs = &mut self.bindings.inputs;
            inputs.insert("script".to_owned(), Input::Json(setting));
            return Ok(());
        }
        let maps = self.id == DATA_MAP_COLUMNS_ID;
        let key = if maps || self.id == DATA_LOOKUP_ID {
            "options"
        } else {
            "condition"
        };
        let Some(Input::Json(condition)) = self.bindings.inputs.get_mut(key) else {
            return Err(EditError::InvalidBinding);
        };
        let mut value = condition.as_value().clone();
        if maps {
            ColumnList::rebind(&mut value, &|id| {
                let copy = copies.iter().find(|(old, _)| old.as_str() == id);
                copy.map(|(_, copy)| copy.as_str().to_owned())
            });
        }
        let rules = value.get_mut("rules").and_then(Value::as_array_mut);
        let rules = rules.into_iter().flatten();
        let values = rules.filter_map(|rule| rule["values"].as_array_mut());
        for given in values.flatten().filter(|given| given["kind"] == "variable") {
            let copy = copies.iter().find(|(old, _)| given["id"] == old.as_str());
            if let Some((_, copy)) = copy {
                given["id"] = copy.as_str().into();
            }
        }
        *condition = JsonLiteral::from_projected(value).map_err(|_| EditError::InvalidBinding)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
