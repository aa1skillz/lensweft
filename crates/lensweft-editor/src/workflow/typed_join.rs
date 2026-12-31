//! Join version 2: the step itself says which rows belong together, what happens
//! to a row without a partner and to a key that the second table has twice, and
//! which columns it adds.
//!
//! The first table ("left") gives the rows, the second one ("right") only adds
//! columns. This module holds the saved form and its checks; it reads no table
//! and grants no authority. The rules for cells are in the runtime.
use std::collections::HashSet;

use serde_json::{json, Value};

use super::{
    column_identity::{
        authoring_provider::MAX_SESSION_SCHEMA_COLUMNS, encode_with_names, readable_table,
        verify_listed_columns, verify_typed_columns, writes_table, AuthenticatedSchema,
        ColumnIdentityError, ColumnRef,
    },
    group_join::join::ID,
    typed_table::{
        closed, column_from_json, column_json, CellCompare, DatePattern, NumberFormat,
        MAX_CONFIG_BYTES,
    },
    JsonLiteral,
};
use crate::{Action, Bindings, CatalogAction, Id, Input, Variable, WorkflowDocument};

pub use lensweft_catalog::TYPED_JOIN_VERSION;
/// Pairs of columns that must all agree.
pub const MAX_JOIN_PAIRS: usize = 8;
/// Columns to add, as many as a table can have in the editor.
pub const MAX_JOIN_COLUMNS: usize = MAX_SESSION_SCHEMA_COLUMNS;
const OPTIONS: &str = "options";

/// How the two cells of a pair are compared. Each side of a number or a date is
/// read in its own way, because the tables can come from different programs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JoinCompare {
    Text {
        ignore_case: bool,
        /// White space at both ends does not count, and between two words it
        /// counts as one space.
        ignore_spaces: bool,
        normalize_nfc: bool,
        ignore_leading_zeros: bool,
    },
    Number {
        left: NumberFormat,
        right: NumberFormat,
    },
    Date {
        left: DatePattern,
        right: DatePattern,
    },
}

impl JoinCompare {
    /// How the cells of the left and of the right column are read.
    pub fn sides(self) -> [CellCompare; 2] {
        match self {
            Self::Text { ignore_case, .. } => [CellCompare::Text { ignore_case }; 2],
            Self::Number { left, right } => [left, right].map(CellCompare::Number),
            Self::Date { left, right } => [left, right].map(CellCompare::Date),
        }
    }

    fn has_compare_key_rules(self) -> bool {
        matches!(
            self,
            Self::Text {
                normalize_nfc: true,
                ..
            } | Self::Text {
                ignore_leading_zeros: true,
                ..
            }
        )
    }

    fn to_json(self) -> Value {
        let [left, right] = self.sides().map(CellCompare::to_json);
        let ignore_spaces = matches!(
            self,
            Self::Text {
                ignore_spaces: true,
                ..
            }
        );
        let mut value = json!({"left": left, "right": right, "ignore_spaces": ignore_spaces});
        if let Self::Text {
            normalize_nfc,
            ignore_leading_zeros,
            ..
        } = self
        {
            if normalize_nfc {
                value["normalize_nfc"] = json!(true);
            }
            if ignore_leading_zeros {
                value["ignore_leading_zeros"] = json!(true);
            }
        }
        value
    }

    fn from_json(value: &Value, compare_key: bool) -> Option<Self> {
        let fields = value.as_object()?;
        let side = |key: &str| CellCompare::from_json(&fields[key]);
        let ignore_spaces = fields.get("ignore_spaces")?.as_bool()?;
        let rule = |key: &str| match fields.get(key) {
            None => Some(false),
            Some(value) if compare_key => value.as_bool(),
            _ => None,
        };
        let normalize_nfc = rule("normalize_nfc")?;
        let ignore_leading_zeros = rule("ignore_leading_zeros")?;
        if fields.len()
            != 3 + usize::from(fields.contains_key("normalize_nfc"))
                + usize::from(fields.contains_key("ignore_leading_zeros"))
            || !fields.contains_key("left")
            || !fields.contains_key("right")
        {
            return None;
        }
        let text_rules = ignore_spaces
            || fields.contains_key("normalize_nfc")
            || fields.contains_key("ignore_leading_zeros");
        match (side("left")?, side("right")?) {
            (
                CellCompare::Text { ignore_case },
                CellCompare::Text {
                    ignore_case: on_the_right,
                },
            ) if ignore_case == on_the_right => Some(Self::Text {
                ignore_case,
                ignore_spaces,
                normalize_nfc,
                ignore_leading_zeros,
            }),
            (CellCompare::Number(left), CellCompare::Number(right)) if !text_rules => {
                Some(Self::Number { left, right })
            }
            (CellCompare::Date(left), CellCompare::Date(right)) if !text_rules => {
                Some(Self::Date { left, right })
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JoinPair {
    pub left: ColumnRef,
    pub right: ColumnRef,
    pub compare: JoinCompare,
}

/// What happens to a row of the left table without a partner. The second result
/// of the step has these rows in both cases.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RowsAlone {
    /// It stays, with empty cells in the added columns.
    Keep,
    LeaveOut,
}

/// What happens when a row has several partners in the right table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SeveralPartners {
    /// The step fails.
    Refuse,
    /// The first one in the order of the right table.
    First,
    /// The row is repeated for each of them.
    Every,
}

impl RowsAlone {
    const ALL: [(Self, &str); 2] = [(Self::Keep, "keep"), (Self::LeaveOut, "leave_out")];
}

impl SeveralPartners {
    const ALL: [(Self, &str); 3] = [
        (Self::Refuse, "refuse"),
        (Self::First, "first"),
        (Self::Every, "every"),
    ];
}

fn tag<T: Copy + PartialEq>(all: &[(T, &'static str)], value: T) -> &'static str {
    let mut found = all.iter().filter(|(one, _)| *one == value);
    found.next().expect("every value has a tag").1
}

fn from_tag<T: Copy>(all: &[(T, &str)], tag: &Value) -> Option<T> {
    let tag = tag.as_str()?;
    all.iter().find(|(_, one)| *one == tag).map(|(one, _)| *one)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypedJoin {
    pub pairs: Vec<JoinPair>,
    pub alone: RowsAlone,
    pub several: SeveralPartners,
    /// The columns of the right table to add, in this order. None adds all but
    /// those of the pairs, as the table has them when the step runs.
    pub columns: Option<Vec<ColumnRef>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TypedJoinIssue {
    Shape,
    TooLarge,
    /// No pair, or too many pairs or columns to add.
    Count,
    /// The left or the right column of a pair.
    Left(ColumnIdentityError),
    Right(ColumnIdentityError),
    /// A column to add.
    Added(ColumnIdentityError),
    /// The columns of one side name different states of their table.
    MixedSnapshot,
    /// The right column of this pair, or this column to add, is there twice.
    Repeated,
    /// This column to add has the name of another column of the result.
    SameName,
    SameTable,
    Table,
    Destination,
}

/// What is wrong, and with which pair or column to add, counted from 0.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TypedJoinError {
    pub issue: TypedJoinIssue,
    pub at: Option<usize>,
}

impl From<TypedJoinIssue> for TypedJoinError {
    fn from(issue: TypedJoinIssue) -> Self {
        Self { issue, at: None }
    }
}

type Checked<T> = Result<T, TypedJoinError>;

fn at(issue: TypedJoinIssue, index: usize) -> TypedJoinError {
    TypedJoinError {
        issue,
        at: Some(index),
    }
}

/// The columns of one table: all from one state of it, and one column has one
/// name. `wrong` makes the issue of this side.
fn check_side<'c>(
    columns: impl Iterator<Item = (usize, &'c ColumnRef)>,
    wrong: impl Fn(ColumnIdentityError) -> TypedJoinIssue,
) -> Checked<()> {
    let mut earlier: Vec<&ColumnRef> = Vec::new();
    for (index, column) in columns {
        if earlier.first().is_some_and(|c| !c.same_snapshot(column)) {
            return Err(at(TypedJoinIssue::MixedSnapshot, index));
        }
        let renamed = |c: &&ColumnRef| c.same_identity(column) && !c.same_column(column);
        if earlier.iter().any(renamed) {
            return Err(at(wrong(ColumnIdentityError::InvalidIdentity), index));
        }
        earlier.push(column);
    }
    Ok(())
}

impl TypedJoin {
    fn left(&self) -> impl ExactSizeIterator<Item = &ColumnRef> + Clone {
        self.pairs.iter().map(|pair| &pair.left)
    }

    fn right(&self) -> impl ExactSizeIterator<Item = &ColumnRef> + Clone {
        self.pairs.iter().map(|pair| &pair.right)
    }

    fn added(&self) -> &[ColumnRef] {
        self.columns.as_deref().unwrap_or_default()
    }

    /// Every column the step names: the left ones, then the right ones.
    pub fn references(&self) -> [Vec<&ColumnRef>; 2] {
        [
            self.left().collect(),
            self.right().chain(self.added()).collect(),
        ]
    }

    /// Everything that can be told without a workflow or a table.
    fn check(&self) -> Checked<()> {
        use TypedJoinIssue as E;

        if !(1..=MAX_JOIN_PAIRS).contains(&self.pairs.len()) {
            return Err(E::Count.into());
        }
        if let Some(i) = self
            .pairs
            .iter()
            .position(|pair| pair.compare.has_compare_key_rules())
        {
            return Err(at(E::Shape, i));
        }
        check_side(self.left().enumerate(), E::Left)?;
        check_side(self.right().enumerate(), E::Right)?;
        let added = self.added();
        if added.len() > MAX_JOIN_COLUMNS {
            return Err(E::Count.into());
        }
        // Together with the pairs: they are columns of the same table.
        let first = self.right().map(|column| (0, column)).take(1);
        check_side(first.chain(added.iter().enumerate()), E::Added)?;
        for (index, pair) in self.pairs.iter().enumerate() {
            let same = |other: &JoinPair| other.right.same_identity(&pair.right);
            if self.pairs[..index].iter().any(same) {
                return Err(at(E::Repeated, index));
            }
        }
        for (index, column) in added.iter().enumerate() {
            if added[..index].iter().any(|c| c.same_identity(column)) {
                return Err(at(E::Repeated, index));
            }
            let renamed = |c: &ColumnRef| c.same_identity(column) && !c.same_column(column);
            if self.right().any(renamed) {
                return Err(at(E::Added(ColumnIdentityError::InvalidIdentity), index));
            }
        }
        Ok(())
    }

    /// `columns` are those of `references`, one after the other.
    fn encode(&self, columns: &[ColumnRef]) -> Checked<JsonLiteral> {
        let count = self.pairs.len();
        let (left, right) = columns.split_at(count);
        let (right, added) = right.split_at(count);
        let pairs = self.pairs.iter().zip(left).zip(right);
        let pairs = pairs.map(|((pair, left), right)| {
            json!({
                "left": column_json(left),
                "right": column_json(right),
                "compare": pair.compare.to_json(),
            })
        });
        let added = match self.columns {
            Some(_) => added.iter().map(column_json).collect(),
            None => json!("all"),
        };
        let value = json!({
            "pairs": pairs.collect::<Vec<_>>(),
            "alone": tag(&RowsAlone::ALL, self.alone),
            "several": tag(&SeveralPartners::ALL, self.several),
            "columns": added,
        });
        let literal = JsonLiteral::from_projected(value).map_err(|_| TypedJoinIssue::Shape)?;
        if literal.compact_wire_bytes() > MAX_CONFIG_BYTES {
            return Err(TypedJoinIssue::TooLarge.into());
        }
        Ok(literal)
    }

    /// Configuration only. It is no proof that a column exists.
    fn decode(literal: &JsonLiteral) -> Checked<Self> {
        if literal.compact_wire_bytes() > MAX_CONFIG_BYTES {
            return Err(TypedJoinIssue::TooLarge.into());
        }
        let read = || {
            let keys = ["pairs", "alone", "several", "columns"];
            let root = closed(literal.as_value(), &keys)?;
            let pairs = root["pairs"].as_array()?.iter().map(|pair| {
                let pair = closed(pair, &["left", "right", "compare"])?;
                Some(JoinPair {
                    left: column_from_json(&pair["left"])?,
                    right: column_from_json(&pair["right"])?,
                    compare: JoinCompare::from_json(&pair["compare"], false)?,
                })
            });
            let columns = match &root["columns"] {
                Value::String(all) if all == "all" => None,
                Value::Array(columns) => Some(
                    columns
                        .iter()
                        .map(column_from_json)
                        .collect::<Option<_>>()?,
                ),
                _ => return None,
            };
            Some(Self {
                pairs: pairs.collect::<Option<_>>()?,
                alone: from_tag(&RowsAlone::ALL, &root["alone"])?,
                several: from_tag(&SeveralPartners::ALL, &root["several"])?,
                columns,
            })
        };
        let join = read().ok_or(TypedJoinIssue::Shape)?;
        join.check()?;
        Ok(join)
    }

    /// A column to add must not have the name of another column. Names that are
    /// not known yet are left to the run, which refuses the same.
    fn check_names(&self, current: [&AuthenticatedSchema<'_>; 2]) -> Checked<()> {
        let [Some(left), Some(right)] = current.map(|schema| schema.available_column_captions())
        else {
            return Ok(());
        };
        let mut taken: HashSet<_> = left.map(|(_, name)| name).collect();
        let right: Vec<_> = right.collect();
        let Some(added) = &self.columns else {
            let mut rest = right
                .iter()
                .filter(|(id, _)| !self.right().any(|key| key.matches_column_id(id)));
            return match rest.all(|(_, name)| taken.insert(name)) {
                true => Ok(()),
                false => Err(TypedJoinIssue::SameName.into()),
            };
        };
        for (index, column) in added.iter().enumerate() {
            let found = right.iter().find(|(id, _)| column.matches_column_id(id));
            if found.is_some_and(|(_, name)| !taken.insert(name)) {
                return Err(at(TypedJoinIssue::SameName, index));
            }
        }
        Ok(())
    }

    /// Check this configuration against the live columns of both tables, then
    /// make the step. The caller still has to put it into the workflow as one
    /// edit. `destinations` are the result and the rows without a partner.
    pub(super) fn action(
        &self,
        document: &WorkflowDocument,
        sources: [&Id; 2],
        destinations: [&Id; 2],
        declare: &[Variable],
        current: [&AuthenticatedSchema<'_>; 2],
    ) -> Checked<Action> {
        use TypedJoinIssue as E;

        self.check()?;
        let [left, right] = sources;
        if left == right {
            return Err(E::SameTable.into());
        }
        if !readable_table(document, left) || !readable_table(document, right) {
            return Err(E::Table.into());
        }
        let reads = |side: usize| {
            move |index: usize, kind, nullable: bool| {
                self.pairs[index].compare.sides()[side].reads(kind) && !nullable
            }
        };
        verify_typed_columns(document, left, current[0], self.left(), reads(0)).map_err(E::Left)?;
        verify_typed_columns(document, right, current[1], self.right(), reads(1))
            .map_err(E::Right)?;
        verify_listed_columns(document, right, current[1], self.added()).map_err(E::Added)?;
        self.check_names(current)?;
        let [table, unmatched] = destinations;
        let written = |id| writes_table(document, declare, id);
        if table == unmatched || !written(table) || !written(unmatched) {
            return Err(E::Destination.into());
        }
        if sources.iter().any(|source| destinations.contains(source)) {
            return Err(E::Destination.into());
        }
        let [from_left, from_right] = self.references();
        let mut named = current[0].with_names(from_left);
        named.extend(current[1].with_names(from_right));
        let literal = encode_with_names(&named, |columns| self.encode(columns))?;
        Ok(Action::Catalog(Box::new(CatalogAction {
            id: ID,
            version: TYPED_JOIN_VERSION,
            bindings: Bindings {
                inputs: [
                    ("left".into(), Input::Variable(left.clone())),
                    ("right".into(), Input::Variable(right.clone())),
                    (OPTIONS.into(), Input::Json(literal)),
                ]
                .into(),
                outputs: [
                    ("table".into(), table.clone()),
                    ("unmatched".into(), unmatched.clone()),
                ]
                .into(),
            },
            text_parts: None,
            sort_columns: None,
        })))
    }
}

pub fn is_typed_join(id: &str, version: u32) -> bool {
    (id, version) == (ID, TYPED_JOIN_VERSION)
}

/// Read back what a saved Join of version 2 is configured with. A fresh proof is
/// still needed to change it.
pub fn saved_typed_join(node: &CatalogAction) -> Option<TypedJoin> {
    if !is_typed_join(node.id, node.version) {
        return None;
    }
    match node.bindings.inputs.get(OPTIONS)? {
        Input::Json(literal) => TypedJoin::decode(literal).ok(),
        _ => None,
    }
}

mod compare;
pub use compare::*;
