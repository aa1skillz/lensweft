//! Canonical Sort v1 staging for a live, directed authoring candidate.
//! Parsing the approved wire never grants authority or mutates a workflow.
use std::{collections::BTreeMap, rc::Rc};

use lensweft_catalog::{self as catalog, Field, FieldType, Kind, Role};
use serde_json::{Map, Value};

use super::column_identity::authoring_provider::{
    MetadataError, SortSchemaAuthority, SortSchemaLease,
};
use super::column_identity::{
    encode_with_names, verify_sort_keys, AuthenticatedSchema, ColumnIdentityError, ColumnRef,
    SortDirection, SortKey,
};
use super::{v1, DraftEditError, JsonLiteral, WorkflowDraft, WorkflowError};
use crate::{
    Action, Bindings, CatalogAction, EditError, Id, Input, InsertionSlot, Scalar, Scope,
    WorkflowDocument,
};

const MAX_BYTES: usize = 4096;
const MAX_KEYS: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SortBindingIssue {
    InvalidJson,
    WireTooLarge,
    Shape,
    KeyCount,
    ColumnIdentity,
    MixedSnapshot,
    DuplicateKey,
    Direction,
    Descriptor,
    Destination,
    Provider(ColumnIdentityError),
}

fn closed<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Map<String, Value>> {
    let map = value.as_object()?;
    (keys.len() == map.len() && keys.iter().all(|key| map.contains_key(*key))).then_some(map)
}

fn typed<'a>(value: &'a Value, kind: &str) -> Option<&'a Value> {
    let map = closed(value, &["type", "value"])?;
    (map["type"].as_str()? == kind).then_some(&map["value"])
}

/// Construct the existing Sort v1 List from explicitly ordered, live-verified
/// choices. The returned bytes carry configuration only: Apply must still use
/// the normal authenticated Editor transaction and revalidate the live schema.
pub fn build_sort_literal(
    document: &WorkflowDocument,
    table: &Id,
    current: &AuthenticatedSchema<'_>,
    keys: &[SortKey],
) -> Result<String, SortBindingIssue> {
    use SortBindingIssue as E;

    if !(1..=MAX_KEYS).contains(&keys.len()) {
        return Err(E::KeyCount);
    }
    verify_sort_keys(document, table, Some(current), keys).map_err(E::Provider)?;
    let named = current.with_names(keys.iter().map(|key| &key.column));
    encode_with_names(&named, |columns| encode_sort_keys(keys, columns))
}

fn encode_sort_keys(keys: &[SortKey], columns: &[ColumnRef]) -> Result<String, SortBindingIssue> {
    use serde_json::json;
    use SortBindingIssue as E;

    let fields: Vec<Value> = keys
        .iter()
        .zip(columns)
        .map(|(key, column)| {
            let direction = match key.direction {
                SortDirection::Asc => "asc",
                SortDirection::Desc => "desc",
            };
            json!({
                "type": "Record",
                "value": {
                    "column": column.tagged_record(),
                    "direction": {"type":"Text","value":direction},
                },
            })
        })
        .collect();
    let literal = JsonLiteral::from_projected(json!({
        "kind": "literal",
        "value": {"type":"List","value":fields},
    }))
    .map_err(|_| E::InvalidJson)?;
    // Reuse the existing literal validator, including the compact byte budget.
    parse_sort_literal(&literal)?;
    serde_json::to_string(literal.as_value()).map_err(|_| E::InvalidJson)
}

/// Decode staging metadata. A successfully parsed literal is not proof of its origin.
pub fn parse_sort_binding(text: &str) -> Result<Vec<SortKey>, SortBindingIssue> {
    let literal = JsonLiteral::parse(text).map_err(|_| SortBindingIssue::InvalidJson)?;
    parse_sort_literal(&literal)
}

/// Read back configuration only. A fresh proof is required to use these keys.
pub fn saved_sort_keys(action: &CatalogAction) -> Option<Vec<SortKey>> {
    parse_sort_literal(action.sort_columns.as_ref()?).ok()
}

fn parse_sort_literal(literal: &JsonLiteral) -> Result<Vec<SortKey>, SortBindingIssue> {
    use SortBindingIssue as E;

    // The incumbent duplicate-aware literal parser supplies depth, source-size
    // and compact byte accounting. Never accept an overloaded text/ordinal form.
    if literal.bytes > MAX_BYTES {
        return Err(E::WireTooLarge);
    }
    let binding = closed(literal.as_value(), &["kind", "value"]).ok_or(E::Shape)?;
    if binding["kind"].as_str() != Some("literal") {
        return Err(E::Shape);
    }
    let keys = typed(&binding["value"], "List")
        .and_then(Value::as_array)
        .ok_or(E::Shape)?;
    if !(1..=MAX_KEYS).contains(&keys.len()) {
        return Err(E::KeyCount);
    }
    let mut result: Vec<SortKey> = Vec::with_capacity(keys.len());
    for key in keys {
        let key = typed(key, "Record")
            .and_then(|value| closed(value, &["column", "direction"]))
            .ok_or(E::Shape)?;
        let column = typed(&key["column"], "Record")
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
            .ok_or(E::ColumnIdentity)?;
        let field = |key: &str| {
            typed(&column[key], "Text")
                .and_then(Value::as_str)
                .ok_or(E::ColumnIdentity)
        };
        let reference = ColumnRef::new(
            Id::new(field("table_id")?).map_err(|_| E::ColumnIdentity)?,
            field("provider_id")?.into(),
            field("schema_id")?.into(),
            field("schema_revision")?.into(),
            field("column_id")?.into(),
        )
        .map_err(|_| E::ColumnIdentity)?;
        if result
            .first()
            .is_some_and(|first| !first.column.same_snapshot(&reference))
        {
            return Err(E::MixedSnapshot);
        }
        if result
            .iter()
            .any(|key| key.column.same_identity(&reference))
        {
            return Err(E::DuplicateKey);
        }
        let direction = typed(&key["direction"], "Text")
            .and_then(Value::as_str)
            .ok_or(E::Direction)
            .and_then(|text| SortDirection::parse(text).map_err(|_| E::Direction))?;
        result.push(SortKey {
            column: reference,
            direction,
        });
    }
    Ok(result)
}

/// Revalidate the directed bound input with the same live provider gate.
/// Without real evidence, callers must leave the workflow unchanged.
pub fn verify_sort_binding(
    text: &str,
    workflow: &WorkflowDocument,
    table: &Id,
    evidence: Option<&AuthenticatedSchema<'_>>,
) -> Result<Vec<SortKey>, SortBindingIssue> {
    let keys = parse_sort_binding(text)?;
    verify_sort_keys(workflow, table, evidence, &keys).map_err(SortBindingIssue::Provider)?;
    Ok(keys)
}

pub(crate) const SORT_ID: &str = "data.sort";
const SORT_VERSION: u32 = 1;
const SORT_FIELDS: &[(&str, Role, FieldType, bool)] = &[
    ("table", Role::Input, FieldType::DataTable, true),
    ("columns", Role::Input, FieldType::List, true),
    ("table", Role::Output, FieldType::DataTable, true),
];

/// The only directed rows a Sort authoring consumer may project.
pub fn sort_authoring_fields() -> Option<[&'static Field; 3]> {
    let entry = catalog::resolve(SORT_ID, Some(SORT_VERSION)).ok()?;
    let Kind::Action(action) = &entry.kind else {
        return None;
    };
    if entry.id != SORT_ID
        || action.version != SORT_VERSION
        || !crate::action::exact_pure_fields(action, SORT_FIELDS)
    {
        return None;
    }
    let [first, second, third] = action.fields else {
        return None;
    };
    if [
        (first.key, &first.role),
        (second.key, &second.role),
        (third.key, &third.role),
    ] != [
        ("table", &Role::Input),
        ("columns", &Role::Input),
        ("table", &Role::Output),
    ] {
        return None;
    }
    Some([first, second, third])
}

/// A staged configuration borrows its live proof and exact declarations.
/// It cannot be deserialized or enter ordinary Editor command dispatch.
pub struct VerifiedSortCandidate<'view, 'live> {
    source: &'view Id,
    destination: &'view Id,
    keys: Vec<SortKey>,
    literal: JsonLiteral,
    _evidence: &'view AuthenticatedSchema<'live>,
}

impl VerifiedSortCandidate<'_, '_> {
    pub fn source(&self) -> &Id {
        self.source
    }
    pub fn destination(&self) -> &Id {
        self.destination
    }
    pub fn literal(&self) -> &Value {
        self.literal.as_value()
    }

    pub fn keys(&self) -> &[SortKey] {
        &self.keys
    }
    pub(super) fn into_action(self) -> Action {
        Action::Catalog(Box::new(CatalogAction {
            id: SORT_ID,
            version: SORT_VERSION,
            bindings: Bindings {
                inputs: BTreeMap::from([("table".into(), Input::Variable(self.source.clone()))]),
                outputs: BTreeMap::from([("table".into(), self.destination.clone())]),
            },
            text_parts: None,
            sort_columns: Some(self.literal),
        }))
    }
}

/// Single canonical bridge from a directed binding draft to verified staging.
/// Existing writable targets only, and the provider must be for this very draft.
pub fn stage_sort_authoring<'view, 'live>(
    requested: [&Field; 3],
    literal: &str,
    document: &'view WorkflowDocument,
    source: &'view Id,
    destination: &'view Id,
    evidence: Option<&'view AuthenticatedSchema<'live>>,
) -> Result<VerifiedSortCandidate<'view, 'live>, SortBindingIssue> {
    use SortBindingIssue as E;

    let canonical = sort_authoring_fields().ok_or(E::Descriptor)?;
    if !canonical
        .iter()
        .zip(requested)
        .all(|(&known, field)| std::ptr::eq(known, field))
    {
        return Err(E::Descriptor);
    }
    verify_destination(document, source, destination)?;
    let literal = JsonLiteral::parse(literal).map_err(|_| E::InvalidJson)?;
    let keys = parse_sort_literal(&literal)?;
    verify_sort_keys(document, source, evidence, &keys).map_err(E::Provider)?;
    let evidence = evidence.ok_or(E::Provider(ColumnIdentityError::ProviderUnavailable))?;
    Ok(VerifiedSortCandidate {
        source,
        destination,
        keys,
        literal,
        _evidence: evidence,
    })
}

fn verify_destination(
    document: &WorkflowDocument,
    source: &Id,
    destination: &Id,
) -> Result<(), SortBindingIssue> {
    let mut matching = document.variables().iter().filter(|v| &v.id == destination);
    if source == destination
        || !matching.next().is_some_and(|v| {
            v.ty == Scalar::DataTable && matches!(v.scope, Scope::Local | Scope::Output)
        })
        || matching.next().is_some()
    {
        return Err(SortBindingIssue::Destination);
    }
    Ok(())
}

/// The form may retain only request data and the opaque lease, never a staged
/// proof. Apply reborrows from the current attachment after checking the slot.
pub struct SortInsertion<'a> {
    pub slot: InsertionSlot,
    pub node_id: Id,
    pub fields: [&'a Field; 3],
    pub literal: &'a str,
    pub source: &'a Id,
    pub destination: &'a Id,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SortInsertIssue {
    Authority(MetadataError),
    Binding(SortBindingIssue),
    Edit(DraftEditError),
}

impl WorkflowDraft {
    /// The only authoring transaction for this profile. Imported metadata and
    /// ordinary Editor Commands cannot create or change a Sort node.
    pub fn insert_authenticated_sort(
        &mut self,
        request: SortInsertion<'_>,
        provider: Option<&SortSchemaAuthority>,
        session: &Rc<()>,
        visit: &Rc<()>,
        lease: &SortSchemaLease,
    ) -> Result<(), SortInsertIssue> {
        use SortInsertIssue as E;
        self.editor
            .check_target(&request.slot.workflow, request.slot.revision)
            .map_err(|error| E::Edit(DraftEditError::Edit(error)))?;
        let provider = provider.ok_or(E::Binding(SortBindingIssue::Provider(
            ColumnIdentityError::ProviderUnavailable,
        )))?;
        let action = {
            let document = self.editor.document();
            let proof = provider
                .authenticated_schema(document, session, visit, request.source, lease)
                .map_err(E::Authority)?;
            let staged = stage_sort_authoring(
                request.fields,
                request.literal,
                document,
                request.source,
                request.destination,
                Some(&proof),
            )
            .map_err(E::Binding)?;
            staged.into_action()
        };
        let mut wire_too_large = false;
        let metadata = &self.metadata;
        self.editor
            .preflight_authoring_edit(
                |candidate| candidate.insert(request.slot, request.node_id, action, Vec::new()),
                |candidate| {
                    v1::encode(candidate, metadata)
                        .map(|_| ())
                        .map_err(|error| {
                            wire_too_large = matches!(error, WorkflowError::TooLarge);
                            EditError::InvalidBinding
                        })
                },
            )
            .map_err(|error| {
                E::Edit(if wire_too_large {
                    DraftEditError::WireTooLarge
                } else {
                    DraftEditError::Edit(error)
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn envelope(keys: Vec<Value>) -> Value {
        json!({"kind":"literal","value":{"type":"List","value":keys}})
    }

    fn key(column: &str, direction: &str) -> Value {
        let text = |value: &str| json!({"type":"Text","value":value});
        json!({"type":"Record","value":{
            "column":{"type":"Record","value":{
                "table_id":text("table"),"provider_id":text("p"),"schema_id":text("s"),
                "schema_revision":text("r"),"column_id":text(column)
            }},
            "direction":text(direction)
        }})
    }

    fn refuses(value: &Value, issue: SortBindingIssue) {
        assert_eq!(parse_sort_binding(&value.to_string()).err(), Some(issue));
    }

    #[test]
    fn exact_typed_records_preserve_order_and_modes() {
        let wire = envelope(vec![key("opaque_b", "desc"), key("opaque_a", "asc")]);
        let result = parse_sort_binding(&wire.to_string()).unwrap();
        assert_eq!(result[0].direction, SortDirection::Desc);
        assert_eq!(result[1].direction, SortDirection::Asc);
        assert!(result[0].column != result[1].column);
        refuses(
            &envelope(vec![key("opaque", "DESC")]),
            SortBindingIssue::Direction,
        );
        refuses(
            &envelope(vec![key("opaque", "asc"), key("opaque", "desc")]),
            SortBindingIssue::DuplicateKey,
        );
    }

    #[test]
    fn rejects_raw_json_extra_fields_wrong_modes_and_mixed_provider() {
        let mut other = key("two", "asc");
        other["value"]["column"]["value"]["provider_id"]["value"] = json!("another");
        refuses(
            &envelope(vec![key("one", "asc"), other]),
            SortBindingIssue::MixedSnapshot,
        );
        let mut item = key("opaque", "asc");
        item["value"]["ordinal"] = json!(0);
        refuses(&envelope(vec![item]), SortBindingIssue::Shape);
        refuses(
            &json!({"kind":"variable","id":"in"}),
            SortBindingIssue::Shape,
        );
        assert_eq!(
            parse_sort_binding(r#"{"kind":"literal","kind":"literal","value":null}"#).err(),
            Some(SortBindingIssue::InvalidJson)
        );
    }

    #[test]
    fn byte_and_key_bounds_are_inclusive() {
        refuses(&envelope(vec![]), SortBindingIssue::KeyCount);
        let make = |n| envelope((0..n).map(|i| key(&format!("opaque_{i}"), "asc")).collect());
        // Thirty-two maximal typed records exceed the compact budget; neither
        // limit overrides the other. Use the compact one-key case for the byte edge.
        let one = envelope(vec![key("x", "asc")]);
        let n = one.to_string().len();
        let at_limit = envelope(vec![key(&"x".repeat(MAX_BYTES - n + 1), "asc")]);
        assert_eq!(at_limit.to_string().len(), MAX_BYTES);
        assert!(parse_sort_binding(&at_limit.to_string()).is_ok());
        refuses(
            &envelope(vec![key(&"x".repeat(MAX_BYTES - n + 2), "asc")]),
            SortBindingIssue::WireTooLarge,
        );
        assert_eq!(
            parse_sort_binding(&make(33).to_string()).err(),
            Some(SortBindingIssue::WireTooLarge)
        );
    }

    #[test]
    fn descriptors_must_be_the_canonical_directed_fields_and_wire_is_not_proof() {
        use crate::Variable;

        let source = Id::new("table").unwrap();
        let destination = Id::new("result").unwrap();
        let document = WorkflowDocument::with_variables(
            Id::new("workflow").unwrap(),
            7,
            vec![],
            vec![
                Variable {
                    id: source.clone(),
                    name: "Source".into(),
                    ty: Scalar::DataTable,
                    scope: Scope::Input,
                },
                Variable {
                    id: destination.clone(),
                    name: "Result".into(),
                    ty: Scalar::DataTable,
                    scope: Scope::Output,
                },
            ],
        )
        .unwrap();
        let [a, b, c] = sort_authoring_fields().unwrap();
        let wire = envelope(vec![key("opaque", "asc")]).to_string();
        assert_eq!(
            stage_sort_authoring([c, b, a], &wire, &document, &source, &destination, None).err(),
            Some(SortBindingIssue::Descriptor),
        );
        assert_eq!(
            stage_sort_authoring([a, b, c], &wire, &document, &source, &source, None).err(),
            Some(SortBindingIssue::Destination),
        );
        assert_eq!(
            stage_sort_authoring([a, b, c], &wire, &document, &source, &destination, None).err(),
            Some(SortBindingIssue::Provider(
                ColumnIdentityError::ProviderUnavailable
            )),
        );
    }
}
