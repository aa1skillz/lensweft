//! Shared syntax-only building blocks for Group and Join authoring drafts.
//! A typed literal is still an untrusted claim. No codec or provider is added.
use lensweft_catalog::{self as catalog, Choices, Effect, Field, FieldType, Kind, Role};
use serde_json::{json, Map, Value};

use super::super::column_identity::{ColumnIdentityError, ColumnRef};
use super::super::{JsonError, JsonLiteral};
use crate::Id;

const MAX_BYTES: usize = 4096;
const MAX_KEYS: usize = 32;
const MAX_TOKEN_BYTES: usize = 128;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DraftIssue {
    Syntax,
    TooLarge,
    Shape,
    KeyCount,
    InvalidToken,
    MixedSnapshot,
    DuplicateKey,
    DirectedFields,
    Operation,
    Mode,
    Cardinality,
    SameSource,
    Destination,
    MissingOutputMetadata,
    OutputColumnCollision,
    Provider(ColumnIdentityError),
}

/// Proof of the input/configuration checks only. The action cannot be exposed
/// or persisted until the authenticated output-column metadata is available.
/// A Join carrier additionally needs a provider-issued row snapshot for its
/// diagnostics. This state does not authorize a row read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[must_use]
pub enum RemainingProof {
    OutputColumns,
    OutputColumnsAndRowSnapshot,
}

pub(super) type ShapeField = (&'static str, Role, FieldType);

pub(super) fn directed_v1<const N: usize>(
    id: &str,
    expected: [ShapeField; N],
) -> Option<[&'static Field; N]> {
    let entry = catalog::resolve(id, Some(1)).ok()?;
    let Kind::Action(action) = &entry.kind else {
        return None;
    };
    if action.version != 1 || action.effect != Effect::Pure || !action.capabilities.is_empty() {
        return None;
    }
    let fields: &[Field; N] = action.fields.try_into().ok()?;
    fields
        .iter()
        .zip(expected)
        .all(|(field, (key, role, kind))| {
            field.key == key
                && field.role == role
                && field.ty == kind
                && field.required
                && field.choices == Choices::Unspecified
        })
        .then_some(fields.each_ref())
}

pub(super) fn require_exact_rows<const N: usize>(
    supplied: [&Field; N],
    expected: [&Field; N],
) -> Result<(), DraftIssue> {
    if supplied
        .into_iter()
        .zip(expected)
        .all(|(actual, canonical)| std::ptr::eq(canonical, actual))
    {
        Ok(())
    } else {
        Err(DraftIssue::DirectedFields)
    }
}

pub(super) fn closed<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Map<String, Value>> {
    let fields = value.as_object()?;
    (fields.len() == keys.len() && keys.iter().all(|key| fields.contains_key(*key)))
        .then_some(fields)
}

pub(super) fn typed<'a>(value: &'a Value, kind: &str) -> Option<&'a Value> {
    let fields = closed(value, &["type", "value"])?;
    (fields["type"].as_str()? == kind).then_some(&fields["value"])
}

pub(super) fn literal_binding(raw: &str) -> Result<JsonLiteral, DraftIssue> {
    bounded_literal(JsonLiteral::parse(raw))
}

pub(super) fn encode_literal(kind: &str, value: Value) -> Result<String, DraftIssue> {
    let literal = bounded_literal(JsonLiteral::from_projected(json!({
        "kind": "literal",
        "value": {"type":kind,"value":value},
    })))?;
    serde_json::to_string(literal.as_value()).map_err(|_| DraftIssue::Syntax)
}

fn bounded_literal(parsed: Result<JsonLiteral, JsonError>) -> Result<JsonLiteral, DraftIssue> {
    let literal = parsed.map_err(|issue| match issue {
        JsonError::TooLarge => DraftIssue::TooLarge,
        JsonError::Invalid | JsonError::TooDeep => DraftIssue::Syntax,
    })?;
    if literal.compact_wire_bytes() > MAX_BYTES {
        return Err(DraftIssue::TooLarge);
    }
    Ok(literal)
}

pub(super) fn body<'a>(literal: &'a JsonLiteral, kind: &str) -> Result<&'a Value, DraftIssue> {
    let binding = closed(literal.as_value(), &["kind", "value"]).ok_or(DraftIssue::Shape)?;
    if binding["kind"].as_str() != Some("literal") {
        return Err(DraftIssue::Shape);
    }
    typed(&binding["value"], kind).ok_or(DraftIssue::Shape)
}

pub(super) fn list(literal: &JsonLiteral) -> Result<&[Value], DraftIssue> {
    let items = body(literal, "List")?.as_array().ok_or(DraftIssue::Shape)?;
    require_key_count(items.len())?;
    Ok(items)
}

pub(super) fn require_key_count(count: usize) -> Result<(), DraftIssue> {
    if !(1..=MAX_KEYS).contains(&count) {
        return Err(DraftIssue::KeyCount);
    }
    Ok(())
}

pub(in crate::workflow) fn exact_label_token(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= MAX_TOKEN_BYTES && !text.chars().any(char::is_control)
}

pub(super) fn column(value: &Value) -> Result<ColumnRef, DraftIssue> {
    let record = typed(value, "Record")
        .and_then(|value| {
            closed(
                value,
                &[
                    "table_id",
                    "provider_id",
                    "schema_id",
                    "schema_revision",
                    "column_id",
                ],
            )
        })
        .ok_or(DraftIssue::Shape)?;
    let field = |name: &str| {
        let token = typed(&record[name], "Text")
            .and_then(Value::as_str)
            .ok_or(DraftIssue::Shape)?;
        exact_label_token(token)
            .then_some(token)
            .ok_or(DraftIssue::InvalidToken)
    };
    ColumnRef::new(
        Id::new(field("table_id")?).map_err(|_| DraftIssue::InvalidToken)?,
        field("provider_id")?.into(),
        field("schema_id")?.into(),
        field("schema_revision")?.into(),
        field("column_id")?.into(),
    )
    .map_err(|_| DraftIssue::InvalidToken)
}

pub(super) fn push_unique_column(
    ordered: &mut Vec<ColumnRef>,
    next: ColumnRef,
) -> Result<(), DraftIssue> {
    if ordered
        .first()
        .is_some_and(|first| !first.same_snapshot(&next))
    {
        return Err(DraftIssue::MixedSnapshot);
    }
    if ordered.iter().any(|key| key.same_identity(&next)) {
        return Err(DraftIssue::DuplicateKey);
    }
    ordered.push(next);
    Ok(())
}

#[cfg(test)]
pub(super) mod fixture {
    use crate::{Id, Scalar, Scope, Variable, WorkflowDocument};
    use serde_json::{json, Value};

    pub fn id(raw: &str) -> Id {
        Id::new(raw).unwrap()
    }

    pub fn text(value: &str) -> Value {
        json!({"type":"Text","value":value})
    }

    pub fn literal(kind: &str, value: Value) -> String {
        json!({"kind":"literal","value":{"type":kind,"value":value}}).to_string()
    }

    pub fn col(table: &str, id: &str) -> Value {
        json!({"type":"Record","value":{
            "table_id":text(table),"provider_id":text("p"),"schema_id":text("schema"),
            "schema_revision":text("r9"),"column_id":text(id)
        }})
    }

    pub fn document() -> WorkflowDocument {
        let vars = [
            ("left_in", Scope::Input, Scalar::DataTable),
            ("right_in", Scope::Input, Scalar::DataTable),
            ("matched", Scope::Output, Scalar::DataTable),
            ("diagnostic", Scope::Local, Scalar::DataTable),
            ("wrong", Scope::Local, Scalar::Text),
        ]
        .into_iter()
        .map(|(name, scope, ty)| Variable {
            id: id(name),
            name: "Same display name".into(),
            scope,
            ty,
        })
        .collect();
        WorkflowDocument::with_variables(id("inert_group_join"), 9, vec![], vars).unwrap()
    }
}
