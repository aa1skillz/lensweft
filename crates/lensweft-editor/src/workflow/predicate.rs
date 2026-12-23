//! Approved v1 Filter/Validate authoring DSL. This module never evaluates a
//! predicate, reads a row or confers authority to consult a metadata provider.

use lensweft_catalog::{self as catalog, Field, FieldType, Kind, Role};
use serde_json::{Map, Value};

use super::{
    column_identity::{
        encode_with_names, metadata_reference::MetadataReference, readable_table,
        verify_distinct_writable_tables, verify_text_columns, AuthenticatedSchema, ColumnRef,
    },
    JsonError, JsonLiteral,
};
use crate::{action::exact_pure_fields, Bindings, Id, Input, Variable, WorkflowDocument};

pub mod filter_form;
pub mod validate_form;

pub(super) const FILTER_ID: &str = "data.filter";
pub(crate) const VALIDATE_ID: &str = "data.validate";

const MAX_PREDICATE_BYTES: usize = 4096;
const MAX_PREDICATE_CLAUSES: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PredicateAction {
    Filter,
    Validate,
}

const FILTER: &[(&str, Role, FieldType, bool)] = &[
    ("table", Role::Input, FieldType::DataTable, true),
    ("condition", Role::Input, FieldType::JSON, true),
    ("table", Role::Output, FieldType::DataTable, true),
];

const VALIDATE: &[(&str, Role, FieldType, bool)] = &[
    ("table", Role::Input, FieldType::DataTable, true),
    ("schema", Role::Input, FieldType::JSON, true),
    ("valid", Role::Output, FieldType::DataTable, true),
    ("errors", Role::Output, FieldType::DataTable, true),
];

impl PredicateAction {
    fn from_identity(id: &str, version: u32) -> Option<Self> {
        match (id, version) {
            (FILTER_ID, 1) => Some(Self::Filter),
            (VALIDATE_ID, 1) => Some(Self::Validate),
            _ => None,
        }
    }

    fn contract(
        self,
    ) -> (
        &'static str,
        &'static [(&'static str, Role, FieldType, bool)],
    ) {
        match self {
            Self::Filter => (FILTER_ID, FILTER),
            Self::Validate => (VALIDATE_ID, VALIDATE),
        }
    }
}

/// Closed AND-clause operators for Filter and Validate authoring only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PredicateOperator {
    Eq,
    Ne,
    StartsWith,
    Contains,
}

impl PredicateOperator {
    fn tag(self) -> &'static str {
        match self {
            Self::Eq => "eq",
            Self::Ne => "ne",
            Self::StartsWith => "starts_with",
            Self::Contains => "contains",
        }
    }

    fn from_tag(tag: &str) -> Option<Self> {
        [Self::Eq, Self::Ne, Self::StartsWith, Self::Contains]
            .into_iter()
            .find(|op| op.tag() == tag)
    }
}

/// A staged selection from the borrowed Studio provider proof, not a grant.
/// Do not rebuild this reference from a caption or an ordinal.
pub struct PredicateColumnClause<'a> {
    pub column: &'a ColumnRef,
    pub operator: PredicateOperator,
    pub text: &'a str,
}

/// Authoring diagnostics are intentionally content-free. A clause index is
/// zero-based in the authored AND list; it is never a row identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PredicateIssue {
    code: Issue,
    clause: Option<usize>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Issue {
    Syntax,
    TooLarge,
    Shape,
    ClauseCount,
    Operator,
    EmptyContains,
    ColumnIdentity,
    MixedSnapshot,
    Descriptor,
    Bindings,
    Table,
    Destination,
    AliasedOutputs,
    UnprovedColumns,
}

fn issue(code: Issue, clause: Option<usize>) -> PredicateIssue {
    PredicateIssue { code, clause }
}

fn closed<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Map<String, Value>> {
    let object = value.as_object()?;
    (object.len() == keys.len() && keys.iter().all(|key| object.contains_key(*key)))
        .then_some(object)
}

fn columns(
    literal: &JsonLiteral,
    bound_table: Option<&Id>,
) -> Result<Vec<ColumnRef>, PredicateIssue> {
    // The incumbent literal codec already stores the compact UTF-8 byte
    // count. Leading/pretty whitespace does not change the approved limit.
    if literal.compact_wire_bytes() > MAX_PREDICATE_BYTES {
        return Err(issue(Issue::TooLarge, None));
    }
    let all = closed(literal.as_value(), &["all"])
        .and_then(|root| root["all"].as_array())
        .ok_or_else(|| issue(Issue::Shape, None))?;
    if !(1..=MAX_PREDICATE_CLAUSES).contains(&all.len()) {
        return Err(issue(Issue::ClauseCount, None));
    }
    let mut result = Vec::with_capacity(all.len());
    for (index, clause) in all.iter().enumerate() {
        let at = |code| issue(code, Some(index));
        let clause = closed(clause, &["column", "op", "text"]).ok_or_else(|| at(Issue::Shape))?;
        let op = clause["op"].as_str().ok_or_else(|| at(Issue::Operator))?;
        let text = clause["text"].as_str().ok_or_else(|| at(Issue::Shape))?;
        let op = PredicateOperator::from_tag(op).ok_or_else(|| at(Issue::Operator))?;
        if op == PredicateOperator::Contains && text.is_empty() {
            return Err(at(Issue::EmptyContains));
        }
        // Raw JSON has one specific ColumnRef representation. Interpret no
        // alternatives and leave opaque-token validity and provenance to D.
        let column = closed(
            &clause["column"],
            &[
                "table_id",
                "provider_id",
                "schema_id",
                "schema_revision",
                "column_id",
            ],
        )
        .ok_or_else(|| at(Issue::ColumnIdentity))?;
        let get = |key: &str| {
            column[key]
                .as_str()
                .ok_or_else(|| at(Issue::ColumnIdentity))
        };
        let table = get("table_id")?;
        let provider = get("provider_id")?;
        let schema = get("schema_id")?;
        let revision = get("schema_revision")?;
        let id = Id::new(table).map_err(|_| at(Issue::ColumnIdentity))?;
        if bound_table.is_some_and(|bound| bound != &id) {
            return Err(at(Issue::Table));
        }
        let reference = ColumnRef::new(
            id,
            provider.into(),
            schema.into(),
            revision.into(),
            get("column_id")?.into(),
        )
        .map_err(|_| at(Issue::ColumnIdentity))?;
        // This checks internal consistency only, never authenticity.
        if result
            .first()
            .is_some_and(|first: &ColumnRef| !first.same_snapshot(&reference))
        {
            return Err(at(Issue::MixedSnapshot));
        }
        // Two rules may use one column, but it has only one name.
        if result
            .iter()
            .any(|other| other.same_identity(&reference) && !other.same_column(&reference))
        {
            return Err(at(Issue::ColumnIdentity));
        }
        result.push(reference);
    }
    Ok(result)
}

/// Inert selections for Properties. A new visit must verify each exact reference.
pub fn saved_predicate_rules(
    literal: &JsonLiteral,
    table: &Id,
) -> Option<Vec<(ColumnRef, PredicateOperator, String)>> {
    let refs = columns(literal, Some(table)).ok()?;
    refs.into_iter()
        .zip(literal.as_value()["all"].as_array()?)
        .map(|(column, clause)| {
            Some((
                column,
                PredicateOperator::from_tag(clause["op"].as_str()?)?,
                clause["text"].as_str()?.to_owned(),
            ))
        })
        .collect()
}

/// Parse only approved bounded v1 syntax. The returned staging data is inert
/// and carries no authority, even if it decodes to valid column references.
pub fn parse_predicate_literal(text: &str) -> Result<JsonLiteral, PredicateFeedback> {
    let literal = decode_predicate_json(text)?;
    columns(&literal, None)?;
    Ok(literal)
}

fn decode_predicate_json(text: &str) -> Result<JsonLiteral, PredicateIssue> {
    JsonLiteral::parse(text).map_err(|error| {
        issue(
            match error {
                JsonError::TooLarge => Issue::TooLarge,
                JsonError::TooDeep | JsonError::Invalid => Issue::Syntax,
            },
            None,
        )
    })
}

/// A structurally checked draft has no capability and no provider proof.
struct PendingPredicate {
    table: Id,
    columns: Vec<ColumnRef>,
}

fn declaration(id: &Id, field: &Field, variables: &[Variable]) -> bool {
    let mut matches = variables.iter().filter(|variable| &variable.id == id);
    matches
        .next()
        .is_some_and(|variable| variable.validate_reference(field).is_ok())
        && matches.next().is_none()
}

fn predicate_descriptor(
    action: PredicateAction,
) -> Result<&'static catalog::Action, PredicateIssue> {
    let (id, expected) = action.contract();
    let entry = catalog::resolve(id, Some(1)).map_err(|_| issue(Issue::Descriptor, None))?;
    let Kind::Action(descriptor) = &entry.kind else {
        return Err(issue(Issue::Descriptor, None));
    };
    if entry.id != id || descriptor.version != 1 || !exact_pure_fields(descriptor, expected) {
        return Err(issue(Issue::Descriptor, None));
    }
    Ok(descriptor)
}

fn check_draft(
    action: PredicateAction,
    bindings: &Bindings,
    document: &WorkflowDocument,
) -> Result<PendingPredicate, PredicateIssue> {
    let variables = document.variables();
    let (_, expected) = action.contract();
    let descriptor = predicate_descriptor(action)?;
    if bindings.inputs.len() != 2 || bindings.outputs.len() != expected.len() - 2 {
        return Err(issue(Issue::Bindings, None));
    }
    let field = |role: Role, key: &str| {
        descriptor
            .fields
            .iter()
            .find(|field| field.role == role && field.key == key)
            .ok_or_else(|| issue(Issue::Descriptor, None))
    };
    let Some(Input::Variable(table)) = bindings.inputs.get("table") else {
        return Err(issue(Issue::Table, None));
    };
    field(Role::Input, "table")?;
    if !readable_table(document, table) {
        return Err(issue(Issue::Table, None));
    }
    let Some(Input::Json(literal)) = bindings.inputs.get(expected[1].0) else {
        return Err(issue(Issue::Bindings, None));
    };
    let destination = |key: &str| {
        bindings
            .outputs
            .get(key)
            .ok_or_else(|| issue(Issue::Destination, None))
    };
    match action {
        PredicateAction::Filter => {
            if !declaration(
                destination("table")?,
                field(Role::Output, "table")?,
                variables,
            ) {
                return Err(issue(Issue::Destination, None));
            }
        }
        PredicateAction::Validate => {
            let valid = destination("valid")?;
            let errors = destination("errors")?;
            if valid == errors {
                return Err(issue(Issue::AliasedOutputs, None));
            }
            verify_distinct_writable_tables(document, valid, errors)
                .map_err(|_| issue(Issue::Destination, None))?;
        }
    }
    Ok(PendingPredicate {
        table: table.clone(),
        columns: columns(literal, Some(table))?,
    })
}

fn verify_pending(
    document: &WorkflowDocument,
    pending: &PendingPredicate,
    current: Option<&AuthenticatedSchema<'_>>,
) -> Result<(), PredicateIssue> {
    verify_text_columns(document, &pending.table, current, &pending.columns)
        .map_err(|_| issue(Issue::UnprovedColumns, None))
}

/// What the authoring surface may explain without displaying an operand,
/// identity, raw parser message or provider-side refusal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PredicateAdvice {
    UseClosedAndJson,
    PredicateTooLarge,
    ChooseClauseCount,
    ChooseSupportedOperator,
    EnterContainsText,
    CheckColumnPin,
    ChooseWorkflowInputTable,
    ChooseWritableTable,
    ChooseDistinctOutputs,
    SourceUnavailable,
    UnsupportedAction,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PredicateFeedback {
    pub advice: PredicateAdvice,
    /// Presentation is one-based and scoped to the current staged rule list.
    /// It is not an index in any table or part of a result/error wire format.
    pub rule_number: Option<u8>,
}

impl From<PredicateIssue> for PredicateFeedback {
    fn from(issue: PredicateIssue) -> Self {
        let advice = match issue.code {
            Issue::Syntax | Issue::Shape | Issue::Bindings => PredicateAdvice::UseClosedAndJson,
            Issue::TooLarge => PredicateAdvice::PredicateTooLarge,
            Issue::ClauseCount => PredicateAdvice::ChooseClauseCount,
            Issue::Operator => PredicateAdvice::ChooseSupportedOperator,
            Issue::EmptyContains => PredicateAdvice::EnterContainsText,
            Issue::ColumnIdentity | Issue::MixedSnapshot => PredicateAdvice::CheckColumnPin,
            Issue::Table => PredicateAdvice::ChooseWorkflowInputTable,
            Issue::Destination => PredicateAdvice::ChooseWritableTable,
            Issue::AliasedOutputs => PredicateAdvice::ChooseDistinctOutputs,
            Issue::UnprovedColumns => PredicateAdvice::SourceUnavailable,
            Issue::Descriptor => PredicateAdvice::UnsupportedAction,
        };
        let rule_number = issue
            .clause
            .filter(|index| *index < MAX_PREDICATE_CLAUSES)
            .map(|index| (index + 1) as u8);
        Self {
            advice,
            rule_number,
        }
    }
}

/// Review an existing staged candidate against the current authoritative
/// provider. Reopening reference bytes can never itself supply proof, and this
/// acknowledgement does not save, insert, publish metadata or execute.
pub fn verify_predicate_authoring(
    id: &str,
    version: u32,
    requested: &[&Field],
    bindings: &Bindings,
    document: &WorkflowDocument,
    reference: &MetadataReference,
    proof: Option<&AuthenticatedSchema<'_>>,
) -> Result<(), PredicateFeedback> {
    let action = PredicateAction::from_identity(id, version)
        .ok_or_else(|| issue(Issue::Descriptor, None))?;
    let descriptor = predicate_descriptor(action)?;
    if requested.len() != descriptor.fields.len()
        || requested
            .iter()
            .zip(descriptor.fields)
            .any(|(supplied, expected)| !std::ptr::eq(*supplied, expected))
    {
        return Err(issue(Issue::Descriptor, None).into());
    }
    let pending = check_draft(action, bindings, document)?;
    verify_registered_pending(document, &pending, reference, proof).map_err(Into::into)
}

// A form pin keeps identifiers only. The active native owner is responsible
// for its current visit, acquisition of a proof, and the real Apply gate.
struct FormProofPin {
    reference: MetadataReference,
    document_revision: u64,
}

impl FormProofPin {
    fn new(document: &WorkflowDocument, reference: &MetadataReference) -> Self {
        Self {
            reference: reference.clone(),
            document_revision: document.revision(),
        }
    }

    fn review<'view, 'live>(
        &self,
        action: PredicateAction,
        fields: &[&Field],
        bindings: &Bindings,
        document: &WorkflowDocument,
        proof: Option<&'view AuthenticatedSchema<'live>>,
    ) -> Result<&'view AuthenticatedSchema<'live>, PredicateFeedback> {
        if document.revision() != self.document_revision {
            return Err(issue(Issue::UnprovedColumns, None).into());
        }
        let current = proof.ok_or_else(|| issue(Issue::UnprovedColumns, None))?;
        let (id, _) = action.contract();
        verify_predicate_authoring(
            id,
            1,
            fields,
            bindings,
            document,
            &self.reference,
            Some(current),
        )?;
        Ok(current)
    }
}

fn verify_registered_pending(
    document: &WorkflowDocument,
    pending: &PendingPredicate,
    reference: &MetadataReference,
    proof: Option<&AuthenticatedSchema<'_>>,
) -> Result<(), PredicateIssue> {
    let current = reference
        .reconnect(document, proof)
        .map_err(|_| issue(Issue::UnprovedColumns, None))?;
    verify_pending(document, pending, Some(current))
}

fn check_staging_budget<'a>(
    mut operands: impl ExactSizeIterator<Item = &'a str>,
) -> Result<(), PredicateIssue> {
    if !(1..=MAX_PREDICATE_CLAUSES).contains(&operands.len()) {
        return Err(issue(Issue::ClauseCount, None));
    }
    // Bound raw authored text before allocating. The exact existing grammar
    // subsequently accounts for escapes and the complete compact wire.
    if operands
        .try_fold(MAX_PREDICATE_BYTES, |remaining, text| {
            remaining.checked_sub(text.len())
        })
        .is_none()
    {
        return Err(issue(Issue::TooLarge, None));
    }
    Ok(())
}

fn encode_staged_predicate(
    document: &WorkflowDocument,
    table: &Id,
    current: &AuthenticatedSchema<'_>,
    clauses: &[PredicateColumnClause<'_>],
) -> Result<(String, JsonLiteral), PredicateFeedback> {
    let named = current.with_names(clauses.iter().map(|clause| clause.column));
    encode_with_names(&named, |columns| {
        encode_predicate_columns(document, table, current, clauses, columns)
    })
}

fn encode_predicate_columns(
    document: &WorkflowDocument,
    table: &Id,
    current: &AuthenticatedSchema<'_>,
    clauses: &[PredicateColumnClause<'_>],
    chosen: &[ColumnRef],
) -> Result<(String, JsonLiteral), PredicateFeedback> {
    // Public ColumnRefs are just untrusted identifiers. Neither oversized
    // tokens nor large operands may allocate a JSON tree before preflight.
    if chosen
        .iter()
        .flat_map(ColumnRef::identity_fields)
        .try_fold(MAX_PREDICATE_BYTES, |remaining, (_, token)| {
            remaining.checked_sub(token.len())
        })
        .is_none()
    {
        return Err(issue(Issue::TooLarge, None).into());
    }
    let all = clauses
        .iter()
        .zip(chosen)
        .map(|(clause, column)| {
            let column: Map<String, Value> = column
                .identity_fields()
                .into_iter()
                .map(|(key, value)| (key.into(), Value::String(value.into())))
                .collect();
            serde_json::json!({"column": column, "op": clause.operator.tag(), "text": clause.text})
        })
        .collect::<Vec<_>>();
    let text = serde_json::json!({ "all": all }).to_string();
    let literal = decode_predicate_json(&text)?;
    let references = columns(&literal, Some(table))?;
    verify_text_columns(document, table, Some(current), &references)
        .map_err(|_| issue(Issue::UnprovedColumns, None))?;
    Ok((text, literal))
}

/// Build exactly the same bounded inert JSON from chosen live ColumnRefs.
/// Exposes neither the issuer nor its session to Studio. Saved pins and raw
/// choice bytes remain non-authoritative; Apply must revalidate independently.
pub fn stage_predicate_from_proof(
    document: &WorkflowDocument,
    table: &Id,
    reference: &MetadataReference,
    proof: Option<&AuthenticatedSchema<'_>>,
    clauses: &[PredicateColumnClause<'_>],
) -> Result<String, PredicateFeedback> {
    stage_predicate_parts(document, table, reference, proof, clauses).map(|(text, _)| text)
}

fn stage_predicate_parts(
    document: &WorkflowDocument,
    table: &Id,
    reference: &MetadataReference,
    proof: Option<&AuthenticatedSchema<'_>>,
    clauses: &[PredicateColumnClause<'_>],
) -> Result<(String, JsonLiteral), PredicateFeedback> {
    check_staging_budget(clauses.iter().map(|clause| clause.text))?;
    let current = reference
        .reconnect(document, proof)
        .map_err(|_| issue(Issue::UnprovedColumns, None))?;
    encode_staged_predicate(document, table, current, clauses)
}

/// Exact directed Catalog rows for the proof-gated Filter authoring route.
pub fn filter_authoring_fields() -> Option<[&'static Field; 3]> {
    let descriptor = predicate_descriptor(PredicateAction::Filter).ok()?;
    let [source, condition, destination] = descriptor.fields else {
        return None;
    };
    ([
        (source.key, &source.role),
        (condition.key, &condition.role),
        (destination.key, &destination.role),
    ] == [
        ("table", &Role::Input),
        ("condition", &Role::Input),
        ("table", &Role::Output),
    ])
    .then_some([source, condition, destination])
}

/// Exact directed Catalog rows for the proof-gated Validate authoring route.
pub fn validate_authoring_fields() -> Option<[&'static Field; 4]> {
    let descriptor = predicate_descriptor(PredicateAction::Validate).ok()?;
    let [source, schema, valid, errors] = descriptor.fields else {
        return None;
    };
    ([
        (source.key, &source.role),
        (schema.key, &schema.role),
        (valid.key, &valid.role),
        (errors.key, &errors.role),
    ] == [
        ("table", &Role::Input),
        ("schema", &Role::Input),
        ("valid", &Role::Output),
        ("errors", &Role::Output),
    ])
    .then_some([source, schema, valid, errors])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::{
        column_identity::authoring_provider::{ColumnChange, ColumnSpec, SchemaChange},
        WorkflowDraft,
    };
    use crate::{Action, EditorSession, Scalar, Scope};
    use serde_json::json;
    use std::{collections::BTreeMap, rc::Rc};

    fn id(value: &str) -> Id {
        Id::new(value).unwrap()
    }

    fn document() -> WorkflowDocument {
        WorkflowDocument::with_variables(
            id("native_predicate_fixture"),
            7,
            vec![],
            [
                ("source", Scalar::DataTable, Scope::Input),
                ("other", Scalar::DataTable, Scope::Input),
                ("valid", Scalar::DataTable, Scope::Output),
                ("errors", Scalar::DataTable, Scope::Local),
                ("wrong", Scalar::Record, Scope::Output),
            ]
            .into_iter()
            .map(|(key, ty, scope)| Variable {
                id: id(key),
                name: key.into(),
                ty,
                scope,
            })
            .collect(),
        )
        .unwrap()
    }

    fn raw_clause(column: &str, op: &str, text: &str) -> Value {
        json!({
            "column": {
                "table_id": "source",
                "provider_id": "opaque_provider",
                "schema_id": "opaque_schema",
                "schema_revision": "opaque_revision",
                "column_id": column,
            },
            "op": op,
            "text": text,
        })
    }

    fn advice(advice: PredicateAdvice, rule_number: Option<u8>) -> PredicateFeedback {
        PredicateFeedback {
            advice,
            rule_number,
        }
    }

    #[test]
    fn predicate_closed_v1_syntax_has_exact_shape_tokens_and_order() {
        let all = vec![
            raw_clause("first", "eq", ""),
            raw_clause("second", "ne", " "),
            raw_clause("first", "starts_with", ""),
            raw_clause("first", "contains", "é\t"),
        ];
        let valid = json!({"all": all});
        let staged =
            parse_predicate_literal(&serde_json::to_string_pretty(&valid).unwrap()).unwrap();
        assert_eq!(staged.as_value(), &valid);
        assert_eq!(
            parse_predicate_literal(&json!({"all":[raw_clause("x","contains","")]}).to_string())
                .unwrap_err(),
            advice(PredicateAdvice::EnterContainsText, Some(1))
        );
        assert_eq!(
            parse_predicate_literal(
                &json!({"all":[raw_clause("x","regex","payload")]}).to_string()
            )
            .unwrap_err(),
            advice(PredicateAdvice::ChooseSupportedOperator, Some(1))
        );
        assert_eq!(
            parse_predicate_literal(r#"{"all":[],"all":[]}"#).unwrap_err(),
            advice(PredicateAdvice::UseClosedAndJson, None)
        );
        let mut second = raw_clause("same", "eq", "same");
        second["column"]["schema_revision"] = json!("different");
        assert_eq!(
            parse_predicate_literal(
                &json!({"all":[raw_clause("same", "eq", "same"),second]}).to_string()
            )
            .unwrap_err(),
            advice(PredicateAdvice::CheckColumnPin, Some(2))
        );
    }

    #[test]
    fn predicate_codec_checks_exact_compact_utf8_and_inclusive_clause_count() {
        let small = json!({"all":[raw_clause("first", "eq", "")]}).to_string();
        let make = |literal: &str| json!({"all":[raw_clause("first","eq",literal)]}).to_string();
        let remaining = MAX_PREDICATE_BYTES - small.len();
        let mut edge = "é".repeat(remaining / 2);
        if !remaining.is_multiple_of(2) {
            edge.push('x');
        }
        assert_eq!(make(&edge).len(), MAX_PREDICATE_BYTES);
        assert!(parse_predicate_literal(&format!(" \n{}\n", make(&edge))).is_ok());
        edge.push('x');
        assert_eq!(
            parse_predicate_literal(&make(&edge)).unwrap_err(),
            advice(PredicateAdvice::PredicateTooLarge, None)
        );

        // A clause with one small repeated opaque pin can hit only the byte
        // limit first; exercise count directly with malformed but small clauses.
        let max = json!({"all":vec![Value::Null;MAX_PREDICATE_CLAUSES]});
        assert_eq!(
            parse_predicate_literal(&max.to_string()).unwrap_err(),
            advice(PredicateAdvice::UseClosedAndJson, Some(1))
        );
        let too_many = json!({"all":vec![Value::Null;MAX_PREDICATE_CLAUSES+1]});
        assert_eq!(
            parse_predicate_literal(&too_many.to_string()).unwrap_err(),
            advice(PredicateAdvice::ChooseClauseCount, None)
        );
    }

    fn bindings(
        action: &str,
        source: &str,
        literal: JsonLiteral,
        targets: &[(&str, &str)],
    ) -> Bindings {
        Bindings {
            inputs: BTreeMap::from([
                ("table".into(), Input::Variable(id(source))),
                (
                    if action == FILTER_ID {
                        "condition"
                    } else {
                        "schema"
                    }
                    .into(),
                    Input::Json(literal),
                ),
            ]),
            outputs: targets
                .iter()
                .map(|(key, val)| ((*key).into(), id(val)))
                .collect(),
        }
    }

    #[test]
    fn predicate_checks_current_provider_directed_bindings_and_writable_destinations() {
        let mut draft = WorkflowDraft::new("Predicate fixture", EditorSession::new(document()));
        let session = Rc::new(());
        let table = id("source");
        let request = draft
            .stage_native_sort_define(
                &session,
                &table,
                vec![ColumnSpec {
                    caption: "Exact declared heading".into(),
                    kind: Scalar::Text,
                    nullable: false,
                    available: true,
                }],
            )
            .unwrap();
        let (mut authority, _) = draft.apply_native_sort_define(&session, request).unwrap();
        let doc = draft.editor().document();
        let wire = draft.to_bytes().unwrap();
        let history = draft.editor().history_state();
        let visit = authority.begin_sort_visit(doc, &session).unwrap();
        let lease = authority.sort_lease(doc, &session, &visit, &table).unwrap();
        let (reference, valid) = {
            let proof = authority
                .authenticated_schema(doc, &session, &visit, &table, &lease)
                .unwrap();
            let reference = MetadataReference::from_live(&proof).unwrap();
            let choices = proof.text_column_choices().unwrap();
            let column = choices[0].reference();
            let text = stage_predicate_from_proof(
                doc,
                &table,
                &reference,
                Some(&proof),
                &[
                    PredicateColumnClause {
                        column,
                        operator: PredicateOperator::Eq,
                        text: "  exact  ",
                    },
                    PredicateColumnClause {
                        column,
                        operator: PredicateOperator::Contains,
                        text: "é",
                    },
                ],
            )
            .unwrap();
            let literal = parse_predicate_literal(&text).unwrap();
            assert_eq!(literal.as_value()["all"][0]["text"], "  exact  ");
            assert_eq!(literal.as_value()["all"][1]["op"], "contains");
            let filter = bindings(FILTER_ID, "source", literal.clone(), &[("table", "valid")]);
            let valid = bindings(
                VALIDATE_ID,
                "source",
                literal.clone(),
                &[("valid", "valid"), ("errors", "errors")],
            );
            let f = filter_authoring_fields().unwrap();
            let v = validate_authoring_fields().unwrap();
            assert_eq!(
                verify_predicate_authoring(
                    FILTER_ID,
                    1,
                    &f,
                    &filter,
                    doc,
                    &reference,
                    Some(&proof)
                ),
                Ok(())
            );
            assert_eq!(
                verify_predicate_authoring(
                    VALIDATE_ID,
                    1,
                    &v,
                    &valid,
                    doc,
                    &reference,
                    Some(&proof)
                ),
                Ok(())
            );
            assert_eq!(
                verify_predicate_authoring(
                    FILTER_ID,
                    1,
                    &[f[2], f[1], f[0]],
                    &filter,
                    doc,
                    &reference,
                    Some(&proof)
                ),
                Err(advice(PredicateAdvice::UnsupportedAction, None)),
            );
            let aliased = bindings(
                VALIDATE_ID,
                "source",
                literal.clone(),
                &[("valid", "valid"), ("errors", "valid")],
            );
            assert_eq!(
                verify_predicate_authoring(
                    VALIDATE_ID,
                    1,
                    &v,
                    &aliased,
                    doc,
                    &reference,
                    Some(&proof)
                ),
                Err(advice(PredicateAdvice::ChooseDistinctOutputs, None)),
            );
            let readonly = bindings(
                VALIDATE_ID,
                "source",
                literal.clone(),
                &[("valid", "other"), ("errors", "errors")],
            );
            assert_eq!(
                verify_predicate_authoring(
                    VALIDATE_ID,
                    1,
                    &v,
                    &readonly,
                    doc,
                    &reference,
                    Some(&proof)
                ),
                Err(advice(PredicateAdvice::ChooseWritableTable, None)),
            );
            let wrong = bindings(FILTER_ID, "source", literal.clone(), &[("table", "wrong")]);
            assert_eq!(
                verify_predicate_authoring(FILTER_ID, 1, &f, &wrong, doc, &reference, Some(&proof)),
                Err(advice(PredicateAdvice::ChooseWritableTable, None)),
            );
            let foreign = bindings(FILTER_ID, "other", literal, &[("table", "valid")]);
            assert_eq!(
                verify_predicate_authoring(
                    FILTER_ID,
                    1,
                    &f,
                    &foreign,
                    doc,
                    &reference,
                    Some(&proof)
                ),
                Err(advice(PredicateAdvice::ChooseWorkflowInputTable, Some(1))),
            );
            assert!(Action::catalog(FILTER_ID, 1, filter).is_err());
            assert!(Action::catalog(VALIDATE_ID, 1, valid.clone()).is_err());
            (reference, valid)
        };
        let v = validate_authoring_fields().unwrap();
        let reopened_ref =
            MetadataReference::decode(std::str::from_utf8(&reference.encode().unwrap()).unwrap())
                .unwrap();
        assert_eq!(
            verify_predicate_authoring(VALIDATE_ID, 1, &v, &valid, doc, &reopened_ref, None),
            Err(advice(PredicateAdvice::SourceUnavailable, None)),
        );
        let (expected, column, mut spec) = {
            let schema = authority.schema(doc, &session, &table).unwrap();
            (
                schema.revision().clone(),
                schema.columns()[0].id().clone(),
                schema.columns()[0].spec().clone(),
            )
        };
        spec.caption = "Changed but same issued column".into();
        authority
            .change_schema(
                doc,
                &session,
                &table,
                SchemaChange::Replace {
                    expected,
                    columns: vec![ColumnChange::Keep { id: column, spec }],
                },
            )
            .unwrap();
        assert!(authority
            .authenticated_schema(doc, &session, &visit, &table, &lease)
            .is_err());
        let visit = authority.begin_sort_visit(doc, &session).unwrap();
        let lease = authority.sort_lease(doc, &session, &visit, &table).unwrap();
        let proof = authority
            .authenticated_schema(doc, &session, &visit, &table, &lease)
            .unwrap();
        assert_eq!(
            verify_predicate_authoring(VALIDATE_ID, 1, &v, &valid, doc, &reference, Some(&proof)),
            Err(advice(PredicateAdvice::SourceUnavailable, None)),
        );
        assert_eq!(draft.to_bytes().unwrap(), wire);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(draft.editor().undo_depth(), 0);
    }
}
