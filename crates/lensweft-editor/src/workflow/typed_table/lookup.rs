//! Lookup version 2: the rules of a Filter find a row, and the step gives the
//! text of one of its cells to a variable.
use serde_json::{json, Value};

use super::{closed, column_from_json, column_json, ColumnRef, RuleMatch, TypedRule};
use crate::{recipe::MAX_BYTES, workflow::typed_table::TypedTableIssue};

/// What the step does when no row fits.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NoRow {
    /// The step fails.
    Refuse,
    /// The result is this text, which can be empty.
    Give(String),
}

/// What the step does when more than one row fits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SeveralRows {
    /// The step fails, also when all of them have the same cell.
    Refuse,
    /// The first one, in the order of the table.
    First,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypedLookup {
    pub rule_match: RuleMatch,
    pub rules: Vec<TypedRule>,
    /// The column of the cell that the step gives.
    pub result: ColumnRef,
    pub no_row: NoRow,
    pub several: SeveralRows,
}

impl TypedLookup {
    pub(super) fn check(&self) -> Result<(), TypedTableIssue> {
        match &self.no_row {
            NoRow::Give(text) if text.len() > MAX_BYTES => Err(TypedTableIssue::Value),
            _ => Ok(()),
        }
    }

    /// `columns` are those of the rules and then the one of the result.
    pub(super) fn to_json(&self, columns: &[ColumnRef]) -> Value {
        let rules = self.rules.iter().zip(columns);
        json!({
            "match": self.rule_match.tag(),
            "rules": rules.map(|(rule, column)| rule.to_json(column)).collect::<Vec<_>>(),
            "result": columns.last().map(column_json),
            "no_row": match &self.no_row {
                NoRow::Refuse => json!({"kind": "refuse"}),
                NoRow::Give(text) => json!({"kind": "give", "text": text}),
            },
            "several": match self.several {
                SeveralRows::Refuse => "refuse",
                SeveralRows::First => "first",
            },
        })
    }

    pub(super) fn from_json(value: &Value) -> Option<Self> {
        let root = closed(value, &["match", "rules", "result", "no_row", "several"])?;
        let rules = root["rules"].as_array()?.iter().map(TypedRule::from_json);
        let no_row = &root["no_row"];
        Some(Self {
            rule_match: RuleMatch::from_tag(root["match"].as_str()?)?,
            rules: rules.collect::<Option<_>>()?,
            result: column_from_json(&root["result"])?,
            no_row: match no_row.get("kind")?.as_str()? {
                "refuse" => closed(no_row, &["kind"]).map(|_| NoRow::Refuse)?,
                "give" => NoRow::Give(closed(no_row, &["kind", "text"])?["text"].as_str()?.into()),
                _ => return None,
            },
            several: match root["several"].as_str()? {
                "refuse" => SeveralRows::Refuse,
                "first" => SeveralRows::First,
                _ => return None,
            },
        })
    }
}
