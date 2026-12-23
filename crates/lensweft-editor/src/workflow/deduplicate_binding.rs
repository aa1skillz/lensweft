//! Lower-only wire for exact Deduplicate v1 configuration.
//! Decoding and staging do not install a provider, grant a visit or edit a workflow.

use lensweft_catalog::{self as catalog, Choices, Effect, Field, FieldType, Kind, Role};
use serde_json::{json, Map, Value};

use super::column_identity::{
    encode_with_names, verify_deduplicate_authoring, verify_distinct_writable_tables,
    AuthenticatedSchema, ColumnIdentityError, ColumnRef,
};
use super::{JsonError, JsonLiteral};
use crate::{Id, WorkflowDocument};

pub(in crate::workflow) const ID: &str = "data.deduplicate";
const VERSION: u32 = 1;
const KEEP_FIRST: &str = "keep_first";
const MAX_KEYS: usize = 32;
const MAX_KEYS_BYTES: usize = 4096;
const MAX_TOKEN_BYTES: usize = 128;
const COLUMN_FIELDS: [&str; 5] = [
    "table_id",
    "provider_id",
    "schema_id",
    "schema_revision",
    "column_id",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeduplicateBindingIssue {
    InvalidJson,
    WireTooLarge,
    Shape,
    KeyCount,
    ColumnIdentity,
    MixedSnapshot,
    DuplicateKey,
    Policy,
    Descriptor,
    Configuration(ColumnIdentityError),
}

/// Ordered, canonical directed rows, not a Factory or execution admission.
pub fn deduplicate_v1_fields() -> Option<[&'static Field; 5]> {
    let descriptor = catalog::resolve(ID, Some(VERSION)).ok()?;
    let Kind::Action(action) = &descriptor.kind else {
        return None;
    };
    if descriptor.id != ID
        || action.version != VERSION
        || action.effect != Effect::Pure
        || !action.capabilities.is_empty()
    {
        return None;
    }
    let [source, keys, policy, retained, duplicates] = action.fields else {
        return None;
    };
    let ordered = [source, keys, policy, retained, duplicates];
    ordered
        .iter()
        .zip([
            ("table", Role::Input, FieldType::DataTable),
            ("keys", Role::Input, FieldType::List),
            ("policy", Role::Input, FieldType::Text),
            ("table", Role::Output, FieldType::DataTable),
            ("duplicates", Role::Output, FieldType::DataTable),
        ])
        .all(|(field, (key, role, ty))| {
            field.key == key
                && field.role == role
                && field.ty == ty
                && field.required
                && field.choices == Choices::Unspecified
        })
        .then_some(ordered)
}

/// Syntactically closed bindings. Valid bytes are not proof of their origin.
pub struct DeduplicateLiterals {
    keys: JsonLiteral,
    policy: JsonLiteral,
    ordered: Vec<ColumnRef>,
}

impl DeduplicateLiterals {
    pub fn keys(&self) -> &Value {
        self.keys.as_value()
    }

    pub fn policy(&self) -> &Value {
        self.policy.as_value()
    }

    pub fn ordered_keys(&self) -> &[ColumnRef] {
        &self.ordered
    }
}

fn closed<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Map<String, Value>> {
    let map = value.as_object()?;
    (map.len() == keys.len() && keys.iter().all(|key| map.contains_key(*key))).then_some(map)
}

fn typed<'a>(value: &'a Value, kind: &str) -> Option<&'a Value> {
    let fields = closed(value, &["type", "value"])?;
    (fields["type"].as_str()? == kind).then_some(&fields["value"])
}

fn payload<'a>(literal: &'a JsonLiteral, kind: &str) -> Option<&'a Value> {
    let binding = closed(literal.as_value(), &["kind", "value"])?;
    if binding["kind"].as_str()? != "literal" {
        return None;
    }
    typed(&binding["value"], kind)
}

fn token_allowed(token: &str) -> bool {
    !token.trim().is_empty()
        && token.len() <= MAX_TOKEN_BYTES
        && !token.chars().any(char::is_control)
}

fn read_column(value: &Value) -> Result<ColumnRef, DeduplicateBindingIssue> {
    use DeduplicateBindingIssue as E;

    let record = typed(value, "Record")
        .and_then(|value| closed(value, &COLUMN_FIELDS))
        .ok_or(E::Shape)?;
    let text = |key: &str| {
        let token = typed(&record[key], "Text")
            .and_then(Value::as_str)
            .ok_or(E::Shape)?;
        token_allowed(token)
            .then_some(token)
            .ok_or(E::ColumnIdentity)
    };
    ColumnRef::new(
        Id::new(text("table_id")?).map_err(|_| E::ColumnIdentity)?,
        text("provider_id")?.into(),
        text("schema_id")?.into(),
        text("schema_revision")?.into(),
        text("column_id")?.into(),
    )
    .map_err(|_| E::ColumnIdentity)
}

fn key_count(count: usize) -> Result<(), DeduplicateBindingIssue> {
    if (1..=MAX_KEYS).contains(&count) {
        Ok(())
    } else {
        Err(DeduplicateBindingIssue::KeyCount)
    }
}

fn json_issue(issue: JsonError) -> DeduplicateBindingIssue {
    match issue {
        JsonError::TooLarge => DeduplicateBindingIssue::WireTooLarge,
        JsonError::Invalid | JsonError::TooDeep => DeduplicateBindingIssue::InvalidJson,
    }
}

fn closed_literals(
    keys: JsonLiteral,
    policy: JsonLiteral,
) -> Result<DeduplicateLiterals, DeduplicateBindingIssue> {
    use DeduplicateBindingIssue as E;

    if keys.compact_wire_bytes() > MAX_KEYS_BYTES {
        return Err(E::WireTooLarge);
    }
    if payload(&policy, "Text").and_then(Value::as_str) != Some(KEEP_FIRST) {
        return Err(E::Policy);
    }
    let items = payload(&keys, "List")
        .and_then(Value::as_array)
        .ok_or(E::Shape)?;
    key_count(items.len())?;

    let mut ordered: Vec<ColumnRef> = Vec::with_capacity(items.len());
    for item in items {
        let column = read_column(item)?;
        if ordered
            .first()
            .is_some_and(|other| !other.same_snapshot(&column))
        {
            return Err(E::MixedSnapshot);
        }
        if ordered.iter().any(|key| key.same_identity(&column)) {
            return Err(E::DuplicateKey);
        }
        ordered.push(column);
    }
    Ok(DeduplicateLiterals {
        keys,
        policy,
        ordered,
    })
}

/// Parse the approved tagged bindings only. A generic List or raw array is not a key wire.
pub fn parse_deduplicate_literals(
    keys: &str,
    policy: &str,
) -> Result<DeduplicateLiterals, DeduplicateBindingIssue> {
    closed_literals(
        JsonLiteral::parse(keys).map_err(json_issue)?,
        JsonLiteral::parse(policy).map_err(json_issue)?,
    )
}

fn typed_literal(kind: &str, value: Value) -> Value {
    json!({"kind":"literal","value":{"type":kind,"value":value}})
}

fn encode_literals(
    ordered_keys: &[ColumnRef],
    retain_policy: &str,
) -> Result<DeduplicateLiterals, DeduplicateBindingIssue> {
    use DeduplicateBindingIssue as E;

    key_count(ordered_keys.len())?;
    if retain_policy != KEEP_FIRST {
        return Err(E::Policy);
    }
    // Reject unbounded or invalid caller-supplied IDs before allocating tagged
    // copies. The final compact budget also covers tags and JSON escaping.
    if ordered_keys
        .iter()
        .flat_map(ColumnRef::identity_fields)
        .any(|(_, token)| !token_allowed(token))
    {
        return Err(E::ColumnIdentity);
    }
    let records = ordered_keys.iter().map(ColumnRef::tagged_record).collect();
    closed_literals(
        JsonLiteral::from_projected(typed_literal("List", Value::Array(records)))
            .map_err(json_issue)?,
        JsonLiteral::from_projected(typed_literal("Text", json!(retain_policy)))
            .map_err(json_issue)?,
    )
}

/// Both destinations already exist. Neither is an implicit declaration.
#[derive(Clone, Copy)]
pub struct DeduplicateTables<'a> {
    pub source: &'a Id,
    pub retained: &'a Id,
    pub duplicates: &'a Id,
}

/// Verify this configuration against whatever current proof the authorized caller
/// has borrowed. A successful check is not a visit token and never authorizes Apply.
pub fn stage_deduplicate_authoring(
    supplied: [&Field; 5],
    document: &WorkflowDocument,
    tables: DeduplicateTables<'_>,
    literals: &DeduplicateLiterals,
    current: Option<&AuthenticatedSchema<'_>>,
) -> Result<(), DeduplicateBindingIssue> {
    use DeduplicateBindingIssue as E;

    let canonical = deduplicate_v1_fields().ok_or(E::Descriptor)?;
    if supplied
        .into_iter()
        .zip(canonical)
        .any(|(given, expected)| !std::ptr::eq(given, expected))
    {
        return Err(E::Descriptor);
    }
    let destinations = [tables.retained, tables.duplicates];
    if destinations.contains(&tables.source) {
        return Err(E::Configuration(ColumnIdentityError::InvalidDestination));
    }
    verify_distinct_writable_tables(document, tables.retained, tables.duplicates)
        .map_err(E::Configuration)?;
    verify_deduplicate_authoring(
        document,
        tables.source,
        current,
        literals.ordered_keys(),
        KEEP_FIRST,
        destinations,
    )
    .map_err(E::Configuration)
}

/// One selected column in Review order. Equal captions never merge two
/// different stable column references or map a former revision to this one.
pub struct DeduplicateReviewKey<'a> {
    pub column: &'a ColumnRef,
    pub caption: &'a str,
}

/// Read-only authoring review borrowing the exact current proof and wire
/// configuration. This is neither a visit receipt nor an Apply request.
pub struct DeduplicateReview<'view, 'live> {
    tables: DeduplicateTables<'view>,
    keys: Vec<DeduplicateReviewKey<'view>>,
    _evidence: &'view AuthenticatedSchema<'live>,
}

impl<'view> DeduplicateReview<'view, '_> {
    pub fn tables(&self) -> DeduplicateTables<'view> {
        self.tables
    }

    pub fn ordered_keys(&self) -> &[DeduplicateReviewKey<'view>] {
        &self.keys
    }

    /// The already verified explicit policy, not a selection or default.
    pub fn retain_policy(&self) -> &'static str {
        KEEP_FIRST
    }
}

/// Produce a typed Review only after the incumbent wire/field/declaration
/// checks pass against a fresh authorized borrow. Resolve only selected
/// visible Text column captions from that same proof, never a fallback name.
pub fn prepare_deduplicate_review<'view, 'live>(
    supplied: [&Field; 5],
    document: &'view WorkflowDocument,
    tables: DeduplicateTables<'view>,
    literals: &'view DeduplicateLiterals,
    current: &'view AuthenticatedSchema<'live>,
) -> Result<DeduplicateReview<'view, 'live>, DeduplicateBindingIssue> {
    use DeduplicateBindingIssue as E;

    stage_deduplicate_authoring(supplied, document, tables, literals, Some(current))?;
    let keys = literals
        .ordered_keys()
        .iter()
        .map(|column| {
            let caption = current
                .column_caption(column)
                .ok_or(E::Configuration(ColumnIdentityError::ColumnUnavailable))?;
            Ok(DeduplicateReviewKey { column, caption })
        })
        .collect::<Result<_, E>>()?;
    Ok(DeduplicateReview {
        tables,
        keys,
        _evidence: current,
    })
}

/// Produce canonical compactable literals from already selected opaque keys,
/// only while the caller can supply live schema proof for these exact rows.
pub fn build_deduplicate_literals(
    supplied: [&Field; 5],
    document: &WorkflowDocument,
    tables: DeduplicateTables<'_>,
    ordered_keys: &[ColumnRef],
    retain_policy: &str,
    current: &AuthenticatedSchema<'_>,
) -> Result<DeduplicateLiterals, DeduplicateBindingIssue> {
    let literals = encode_with_names(&current.with_names(ordered_keys), |keys| {
        encode_literals(keys, retain_policy)
    })?;
    stage_deduplicate_authoring(supplied, document, tables, &literals, Some(current))?;
    Ok(literals)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Scalar, Scope, Variable};
    use DeduplicateBindingIssue as E;

    fn id(text: &str) -> Id {
        Id::new(text).unwrap()
    }

    fn reference(key: &str) -> ColumnRef {
        ColumnRef::new(
            id("source"),
            "issuer".into(),
            "schema".into(),
            "revision".into(),
            key.into(),
        )
        .unwrap()
    }

    fn record(key: &str) -> Value {
        reference(key).tagged_record()
    }

    fn key_wire(keys: Vec<Value>) -> String {
        typed_literal("List", Value::Array(keys)).to_string()
    }

    fn policy_wire() -> String {
        typed_literal("Text", json!(KEEP_FIRST)).to_string()
    }

    #[test]
    fn deduplicate_literal_retains_exact_order_and_closed_r3_shape() {
        let ordered = [reference("later"), reference("earlier")];
        let encoded = encode_literals(&ordered, KEEP_FIRST).unwrap();
        let keys = key_wire(vec![record("later"), record("earlier")]);
        let policy = policy_wire();
        assert_eq!(encoded.keys().to_string(), keys);
        assert_eq!(encoded.policy().to_string(), policy);
        let restored = parse_deduplicate_literals(&keys, &policy).unwrap();
        assert_eq!(restored.ordered_keys(), &ordered);

        let mut mixed = record("two");
        mixed["value"]["schema_revision"]["value"] = json!("new_revision");
        let mut extra = record("one");
        extra["value"]["ordinal"] = json!(0);
        let sort = json!({"type":"Record","value":{
            "column":record("one"),"direction":{"type":"Text","value":"asc"}
        }});
        for (items, issue) in [
            (vec![record("one"), record("one")], E::DuplicateKey),
            (vec![record("one"), mixed], E::MixedSnapshot),
            (vec![extra], E::Shape),
            (vec![sort], E::Shape),
            (vec![record("one")["value"].clone()], E::Shape),
            (vec![record(" ")], E::ColumnIdentity),
            (vec![record(&"é".repeat(65))], E::ColumnIdentity),
        ] {
            assert_eq!(
                parse_deduplicate_literals(&key_wire(items), &policy).err(),
                Some(issue)
            );
        }
        for invalid in [
            "",
            "\"keep_first\"",
            r#"{"kind":"variable","id":"keep_first"}"#,
            &typed_literal("Text", json!("KEEP_FIRST")).to_string(),
            &typed_literal("Text", json!("keep_first ")).to_string(),
        ] {
            assert!(parse_deduplicate_literals(&keys, invalid).is_err());
        }
        let duplicate = keys.replacen(
            r#""kind":"literal""#,
            r#""kind":"literal","kind":"literal""#,
            1,
        );
        assert_eq!(
            parse_deduplicate_literals(&duplicate, &policy).err(),
            Some(E::InvalidJson)
        );
    }

    #[test]
    fn deduplicate_compact_byte_and_key_limits_are_independent() {
        let make = |mut padding: usize| {
            key_wire(
                (0..12)
                    .map(|index| {
                        let head = format!("key_{index:02}");
                        let room = padding.min(MAX_TOKEN_BYTES - head.len());
                        padding -= room;
                        let value = head + &"é".repeat(room / 2) + &"x".repeat(room % 2);
                        record(&value)
                    })
                    .collect(),
            )
        };
        let policy = policy_wire();
        let room = MAX_KEYS_BYTES - make(0).len();
        let exact = make(room);
        let plus_one = make(room + 1);
        assert_eq!(exact.len(), MAX_KEYS_BYTES);
        assert_eq!(plus_one.len(), MAX_KEYS_BYTES + 1);
        assert!(parse_deduplicate_literals(&exact, &policy).is_ok());
        assert_eq!(
            parse_deduplicate_literals(&plus_one, &policy).err(),
            Some(E::WireTooLarge)
        );
        assert_eq!(
            parse_deduplicate_literals(&key_wire(vec![]), &policy).err(),
            Some(E::KeyCount)
        );
        assert!(key_count(MAX_KEYS).is_ok());
        assert_eq!(key_count(MAX_KEYS + 1), Err(E::KeyCount));
    }

    #[test]
    fn deduplicate_never_treats_valid_bytes_or_foreign_rows_as_authority() {
        let source = id("source");
        let retained = id("retained");
        let duplicate = id("duplicate");
        let wrong = id("wrong");
        let document = WorkflowDocument::with_variables(
            id("workflow"),
            7,
            vec![],
            [
                (&source, Scalar::DataTable, Scope::Input),
                (&retained, Scalar::DataTable, Scope::Output),
                (&duplicate, Scalar::DataTable, Scope::Local),
                (&wrong, Scalar::Text, Scope::Output),
            ]
            .into_iter()
            .map(|(id, ty, scope)| Variable {
                id: id.clone(),
                name: "Same".into(),
                ty,
                scope,
            })
            .collect(),
        )
        .unwrap();
        let configuration =
            parse_deduplicate_literals(&key_wire(vec![record("opaque_key")]), &policy_wire())
                .unwrap();
        let [input, keys, policy, output, duplicates] = deduplicate_v1_fields().unwrap();
        let canonical = [input, keys, policy, output, duplicates];
        let check = |supplied, retained, duplicates| {
            stage_deduplicate_authoring(
                supplied,
                &document,
                DeduplicateTables {
                    source: &source,
                    retained,
                    duplicates,
                },
                &configuration,
                None,
            )
        };
        let detached = Field {
            key: output.key,
            role: Role::Output,
            ty: FieldType::DataTable,
            required: true,
            choices: Choices::Unspecified,
        };
        assert_eq!(
            check(
                [output, keys, policy, input, duplicates],
                &retained,
                &duplicate
            ),
            Err(E::Descriptor)
        );
        assert_eq!(
            check(
                [input, keys, policy, &detached, duplicates],
                &retained,
                &duplicate
            ),
            Err(E::Descriptor)
        );
        assert_eq!(
            check(canonical, &retained, &retained),
            Err(E::Configuration(ColumnIdentityError::DestinationCollision))
        );
        for (first, second) in [
            (&source, &duplicate),
            (&retained, &source),
            (&wrong, &duplicate),
        ] {
            assert_eq!(
                check(canonical, first, second),
                Err(E::Configuration(ColumnIdentityError::InvalidDestination))
            );
        }
        assert_eq!(
            check(canonical, &retained, &duplicate),
            Err(E::Configuration(ColumnIdentityError::ProviderUnavailable))
        );

        let exact_raw = serde_json::to_vec_pretty(&json!({
            "schema_version":1, "workflow_id":"workflow", "name":"Inert Deduplicate",
            "revision":7,"layout":{"positions":{}},"resources":[],"subflows":[],
            "variables":[
                {"id":"source","name":"Source","type":"DataTable","scope":"input"},
                {"id":"retained","name":"Retained","type":"DataTable","scope":"output"},
                {"id":"duplicate","name":"Duplicate","type":"DataTable","scope":"local"}
            ],
            "body":[{
                "kind":"action","id":"dedup","action":"data.deduplicate","version":1,
                "inputs":{
                    "table":{"kind":"variable","id":"source"},
                    "keys":configuration.keys(),"policy":configuration.policy()
                },
                "outputs":{"table":"retained","duplicates":"duplicate"}
            }]
        }))
        .unwrap();
        let super::super::OpenedWorkflow::ReadOnly(opaque) =
            super::super::decode(&exact_raw).unwrap()
        else {
            panic!("configuration codec must not activate a cold Deduplicate action");
        };
        assert_eq!(opaque.original_bytes(), exact_raw);
    }

    #[test]
    fn deduplicate_review_keeps_twin_captions_in_authored_order_and_refuses_old_schema() {
        use crate::workflow::column_identity::authoring_provider::{
            ColumnChange, ColumnSpec, SchemaChange,
        };
        use crate::workflow::WorkflowDraft;
        use crate::EditorSession;
        use std::rc::Rc;

        let source = id("source");
        let retained = id("retained");
        let duplicates = id("duplicates");
        let tables = DeduplicateTables {
            source: &source,
            retained: &retained,
            duplicates: &duplicates,
        };
        let document = WorkflowDocument::with_variables(
            id("dedup_review"),
            7,
            vec![],
            [
                (&source, Scope::Input),
                (&retained, Scope::Output),
                (&duplicates, Scope::Local),
            ]
            .into_iter()
            .map(|(id, scope)| Variable {
                id: id.clone(),
                name: "Same name".into(),
                ty: Scalar::DataTable,
                scope,
            })
            .collect(),
        )
        .unwrap();
        let mut draft = WorkflowDraft::new("Dedup authoring only", EditorSession::new(document));
        let wire = draft.to_bytes().unwrap();
        let history = draft.editor().history_state();
        let session = Rc::new(());
        let duplicate_caption = ColumnSpec {
            caption: "Tên giống nhau".into(),
            kind: Scalar::Text,
            nullable: false,
            available: true,
        };
        let request = draft
            .stage_native_sort_define(
                &session,
                &source,
                vec![
                    duplicate_caption.clone(),
                    duplicate_caption.clone(),
                    ColumnSpec {
                        nullable: true,
                        ..duplicate_caption
                    },
                ],
            )
            .unwrap();
        let (mut attachment, _) = draft.apply_native_sort_define(&session, request).unwrap();
        let workflow = draft.editor().document();
        let supplied = deduplicate_v1_fields().unwrap();
        let old_visit = attachment.begin_sort_visit(workflow, &session).unwrap();
        let old_lease = attachment
            .sort_lease(workflow, &session, &old_visit, &source)
            .unwrap();
        let detached = {
            let proof = attachment
                .authenticated_schema(workflow, &session, &old_visit, &source, &old_lease)
                .unwrap();
            let choices = proof.text_column_choices().unwrap();
            let [first, second] = choices.as_slice() else {
                panic!("only two non-null Text columns")
            };
            let ordered = [second.reference().clone(), first.reference().clone()];
            let literals = build_deduplicate_literals(
                supplied, workflow, tables, &ordered, KEEP_FIRST, &proof,
            )
            .unwrap();
            let review =
                prepare_deduplicate_review(supplied, workflow, tables, &literals, &proof).unwrap();
            let keys = review.ordered_keys();
            assert_eq!(keys.len(), 2);
            assert_eq!(keys[0].column, second.reference());
            assert_eq!(keys[1].column, first.reference());
            assert_ne!(keys[0].column, keys[1].column);
            assert_eq!(keys[0].caption, "Tên giống nhau");
            assert_eq!(keys[0].caption, keys[1].caption);
            assert_eq!(review.tables().source, &source);
            assert_eq!(review.tables().retained, &retained);
            assert_eq!(review.tables().duplicates, &duplicates);
            assert_eq!(review.retain_policy(), KEEP_FIRST);
            assert_eq!(
                prepare_deduplicate_review(
                    supplied,
                    workflow,
                    DeduplicateTables {
                        duplicates: &retained,
                        ..tables
                    },
                    &literals,
                    &proof
                )
                .err(),
                Some(E::Configuration(ColumnIdentityError::DestinationCollision)),
            );
            literals
        };
        // Reorder the exact columns; neither captions nor column IDs change.
        // A stale receipt still must not become a current Review.
        let replacement = {
            let schema = attachment.schema(workflow, &session, &source).unwrap();
            SchemaChange::Replace {
                expected: schema.revision().clone(),
                columns: schema
                    .columns()
                    .iter()
                    .rev()
                    .map(|column| ColumnChange::Keep {
                        id: column.id().clone(),
                        spec: column.spec().clone(),
                    })
                    .collect(),
            }
        };
        attachment
            .change_schema(workflow, &session, &source, replacement)
            .unwrap();
        assert!(attachment
            .authenticated_schema(workflow, &session, &old_visit, &source, &old_lease)
            .is_err());
        let visit = attachment.begin_sort_visit(workflow, &session).unwrap();
        let lease = attachment
            .sort_lease(workflow, &session, &visit, &source)
            .unwrap();
        let proof = attachment
            .authenticated_schema(workflow, &session, &visit, &source, &lease)
            .unwrap();
        assert_eq!(
            prepare_deduplicate_review(supplied, workflow, tables, &detached, &proof).err(),
            Some(E::Configuration(ColumnIdentityError::StaleSchema)),
        );
        assert_eq!(draft.to_bytes().unwrap(), wire);
        assert_eq!(draft.editor().history_state(), history);
    }
}
