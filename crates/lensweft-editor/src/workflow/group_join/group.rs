//! Source rows are never consulted here: Group count_rows draft only.
use lensweft_catalog::{Field, FieldType, Role};

use super::super::column_identity::{
    encode_with_names, verify_ordered_text_keys, AuthenticatedSchema, ColumnRef, TextColumnChoice,
};
use super::syntax;
use super::{DraftIssue, RemainingProof};
use crate::{Id, WorkflowDocument};

pub(in crate::workflow) const ID: &str = "data.group";
const COUNT_ROWS: &str = "count_rows";

pub fn group_v1_fields() -> Option<[&'static Field; 4]> {
    syntax::directed_v1(
        ID,
        [
            ("table", Role::Input, FieldType::DataTable),
            ("keys", Role::Input, FieldType::List),
            ("aggregations", Role::Input, FieldType::JSON),
            ("table", Role::Output, FieldType::DataTable),
        ],
    )
}

/// Exact staged options. Binding admission still requires current proof.
pub struct GroupOptions {
    ordered: Vec<ColumnRef>,
    alias: String,
}

impl GroupOptions {
    pub fn ordered_keys(&self) -> &[ColumnRef] {
        &self.ordered
    }
    pub fn count_alias(&self) -> &str {
        &self.alias
    }
}

/// Only the approved tagged List and one closed JSON {op,alias} object.
pub fn parse_group_options(keys: &str, aggregation: &str) -> Result<GroupOptions, DraftIssue> {
    let keys = syntax::literal_binding(keys)?;
    let aggregation = syntax::literal_binding(aggregation)?;
    let config = syntax::closed(syntax::body(&aggregation, "JSON")?, &["op", "alias"])
        .ok_or(DraftIssue::Shape)?;
    if config["op"].as_str() != Some(COUNT_ROWS) {
        return Err(DraftIssue::Operation);
    }
    let alias = config["alias"].as_str().ok_or(DraftIssue::Shape)?;
    if !syntax::exact_label_token(alias) {
        return Err(DraftIssue::InvalidToken);
    }
    let mut ordered = Vec::new();
    for key in syntax::list(&keys)? {
        syntax::push_unique_column(&mut ordered, syntax::column(key)?)?;
    }
    Ok(GroupOptions {
        ordered,
        alias: alias.to_owned(),
    })
}

/// Configuration only. The existing codec and provider still govern any
/// future Apply; these bytes do not admit a node or carry authorization.
pub struct GroupDraftLiterals {
    keys: String,
    aggregations: String,
}

impl GroupDraftLiterals {
    pub fn keys(&self) -> &str {
        &self.keys
    }

    pub fn aggregations(&self) -> &str {
        &self.aggregations
    }
}

/// Non-persistable typed staging. This borrows the same authenticated proof
/// that was used to verify the exact directed v1 rows and output captions.
/// It cannot re-open a schema, enter generic dispatch, or authorize Apply.
pub struct VerifiedGroupCandidate<'view, 'live> {
    source: &'view Id,
    destination: &'view Id,
    options: GroupOptions,
    key_captions: Vec<&'view str>,
    _evidence: &'view AuthenticatedSchema<'live>,
}

impl VerifiedGroupCandidate<'_, '_> {
    pub fn source(&self) -> &Id {
        self.source
    }

    pub fn destination(&self) -> &Id {
        self.destination
    }

    pub fn ordered_keys(&self) -> &[ColumnRef] {
        self.options.ordered_keys()
    }

    pub fn output_columns(&self) -> Vec<GroupOutputColumn<'_>> {
        group_output_columns(
            self.key_captions.iter().copied(),
            self.options.count_alias(),
        )
    }

    /// Configuration payload only, not a saved action or transferable proof.
    /// A consumer must stage it again with fresh evidence before using it.
    pub fn literals(&self) -> Result<GroupDraftLiterals, DraftIssue> {
        encode_group_options(&self.options)
    }
}

/// Reconnect detached Group literals to current authoring metadata. Parsing
/// alone cannot produce this candidate, and a stale schema fails closed even
/// if it still has an identically named column.
pub fn stage_group_authoring<'view, 'live>(
    workflow: &'view WorkflowDocument,
    supplied: [&Field; 4],
    source: &'view Id,
    destination: &'view Id,
    current: &'view AuthenticatedSchema<'live>,
    keys: &str,
    aggregations: &str,
) -> Result<VerifiedGroupCandidate<'view, 'live>, DraftIssue> {
    stage_group_options(
        workflow,
        supplied,
        source,
        destination,
        current,
        parse_group_options(keys, aggregations)?,
    )
}

fn stage_group_options<'view, 'live>(
    workflow: &'view WorkflowDocument,
    supplied: [&Field; 4],
    source: &'view Id,
    destination: &'view Id,
    current: &'view AuthenticatedSchema<'live>,
    options: GroupOptions,
) -> Result<VerifiedGroupCandidate<'view, 'live>, DraftIssue> {
    let key_captions = verified_group_key_captions(
        workflow,
        supplied,
        source,
        destination,
        Some(current),
        &options,
    )?;
    Ok(VerifiedGroupCandidate {
        source,
        destination,
        options,
        key_captions,
        _evidence: current,
    })
}

/// Preserve explicit key order and the exact count alias. Recheck all chosen
/// refs against the current schema, not the proof from which they were painted.
pub fn build_group_literals(
    workflow: &WorkflowDocument,
    supplied: [&Field; 4],
    source: &Id,
    destination: &Id,
    current: &AuthenticatedSchema<'_>,
    choices: &[&TextColumnChoice<'_>],
    count_alias: &str,
) -> Result<GroupDraftLiterals, DraftIssue> {
    build_group_literals_from_refs(
        workflow,
        supplied,
        source,
        destination,
        current,
        choices.iter().map(|choice| choice.reference()),
        count_alias,
    )
}

pub(in crate::workflow) fn build_group_literals_from_refs<'a>(
    workflow: &WorkflowDocument,
    supplied: [&Field; 4],
    source: &Id,
    destination: &Id,
    current: &AuthenticatedSchema<'_>,
    keys: impl ExactSizeIterator<Item = &'a ColumnRef>,
    count_alias: &str,
) -> Result<GroupDraftLiterals, DraftIssue> {
    syntax::require_key_count(keys.len())?;
    if !syntax::exact_label_token(count_alias) {
        return Err(DraftIssue::InvalidToken);
    }
    let mut ordered = Vec::with_capacity(keys.len());
    for key in current.with_names(keys) {
        syntax::push_unique_column(&mut ordered, key)?;
    }
    let options = GroupOptions {
        ordered,
        alias: count_alias.to_owned(),
    };
    stage_group_options(workflow, supplied, source, destination, current, options)?.literals()
}

fn encode_group_options(options: &GroupOptions) -> Result<GroupDraftLiterals, DraftIssue> {
    use serde_json::json;

    let keys = encode_with_names(&options.ordered, |keys| {
        syntax::encode_literal(
            "List",
            serde_json::Value::Array(keys.iter().map(ColumnRef::tagged_record).collect()),
        )
    })?;
    let aggregations = syntax::encode_literal(
        "JSON",
        json!({"op": COUNT_ROWS, "alias": options.count_alias()}),
    )?;
    parse_group_options(&keys, &aggregations)?;
    Ok(GroupDraftLiterals { keys, aggregations })
}

/// Scope and live reference checks only: collision-free output keys/alias
/// must be verified against authenticated provider captions before any Apply.
pub fn verify_group_draft(
    workflow: &WorkflowDocument,
    supplied: [&Field; 4],
    source: &Id,
    destination: &Id,
    current: Option<&AuthenticatedSchema<'_>>,
    options: &GroupOptions,
) -> Result<RemainingProof, DraftIssue> {
    let canonical = group_v1_fields().ok_or(DraftIssue::DirectedFields)?;
    syntax::require_exact_rows(supplied, canonical)?;
    let mut outputs = workflow
        .variables()
        .iter()
        .filter(|var| &var.id == destination);
    if source == destination
        || outputs
            .next()
            .is_none_or(|var| var.validate_reference(canonical[3]).is_err())
        || outputs.next().is_some()
    {
        return Err(DraftIssue::Destination);
    }
    verify_ordered_text_keys(workflow, source, current, options.ordered_keys())
        .map_err(DraftIssue::Provider)?;
    Ok(RemainingProof::OutputColumns)
}

/// Metadata of one projected Group output column, not a row or runtime value.
#[derive(Debug, Eq, PartialEq)]
pub struct GroupOutputColumn<'a> {
    pub caption: &'a str,
    pub kind: FieldType,
}

/// Project only metadata already attested by the live issuer. Selected keys
/// remain in authored order, followed by the exact Integer count caption.
pub fn verified_group_output_columns<'a>(
    workflow: &WorkflowDocument,
    supplied: [&Field; 4],
    source: &Id,
    destination: &Id,
    current: Option<&'a AuthenticatedSchema<'_>>,
    options: &'a GroupOptions,
) -> Result<Vec<GroupOutputColumn<'a>>, DraftIssue> {
    let captions =
        verified_group_key_captions(workflow, supplied, source, destination, current, options)?;
    Ok(group_output_columns(captions, options.count_alias()))
}

fn verified_group_key_captions<'view>(
    workflow: &WorkflowDocument,
    supplied: [&Field; 4],
    source: &Id,
    destination: &Id,
    current: Option<&'view AuthenticatedSchema<'_>>,
    options: &GroupOptions,
) -> Result<Vec<&'view str>, DraftIssue> {
    let RemainingProof::OutputColumns =
        verify_group_draft(workflow, supplied, source, destination, current, options)?
    else {
        return Err(DraftIssue::MissingOutputMetadata);
    };
    let current = current.ok_or(DraftIssue::MissingOutputMetadata)?;
    let mut captions = Vec::with_capacity(options.ordered_keys().len());
    let mut unique = std::collections::HashSet::new();
    for key in options.ordered_keys() {
        let caption = current
            .column_caption(key)
            .filter(|caption| syntax::exact_label_token(caption))
            .ok_or(DraftIssue::MissingOutputMetadata)?;
        if !unique.insert(caption) {
            return Err(DraftIssue::OutputColumnCollision);
        }
        captions.push(caption);
    }
    if !unique.insert(options.count_alias()) {
        return Err(DraftIssue::OutputColumnCollision);
    }
    Ok(captions)
}

fn group_output_columns<'a>(
    captions: impl IntoIterator<Item = &'a str>,
    alias: &'a str,
) -> Vec<GroupOutputColumn<'a>> {
    captions
        .into_iter()
        .map(|caption| GroupOutputColumn {
            caption,
            kind: FieldType::Text,
        })
        .chain(std::iter::once(GroupOutputColumn {
            caption: alias,
            kind: FieldType::Integer,
        }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::syntax::fixture::{col, document, id, literal};
    use super::*;
    use crate::workflow::column_identity::ColumnIdentityError;
    use lensweft_catalog::Availability;
    use serde_json::json;

    fn opts() -> (String, String) {
        (
            literal("List", json!([col("left_in", "b"), col("left_in", "a")])),
            literal("JSON", json!({"op":"count_rows","alias":" Số hàng " })),
        )
    }

    #[test]
    fn exact_count_rows_keeps_order_and_alias_bytes() {
        let (keys, aggregation) = opts();
        let parsed = parse_group_options(&keys, &aggregation).unwrap();
        assert_eq!(parsed.count_alias(), " Số hàng ");
        let first =
            parse_group_options(&literal("List", json!([col("left_in", "b")])), &aggregation)
                .unwrap();
        assert!(parsed.ordered_keys()[0] == first.ordered_keys()[0]);
        assert!(parsed.ordered_keys()[0] != parsed.ordered_keys()[1]);
        let [source, _, _, output] = group_v1_fields().unwrap();
        assert_eq!(source.key, output.key);
        assert!(!std::ptr::eq(source, output));
        assert_eq!(
            lensweft_catalog::availability(ID, Some(1)),
            Availability::Unsupported
        );
    }

    #[test]
    fn rejects_duplicate_json_extra_aggregate_and_stale_key_claims() {
        let (keys, aggregation) = opts();
        let parse = |k: &str, a: &str| parse_group_options(k, a).err();
        assert_eq!(
            parse(
                &keys,
                r#"{"kind":"literal","value":{"type":"JSON","value":{"op":"count_rows","op":"sum","alias":"x"}}}"#
            ),
            Some(DraftIssue::Syntax)
        );
        assert_eq!(
            parse(&keys, &literal("JSON", json!({"op":"sum","alias":"x"}))),
            Some(DraftIssue::Operation)
        );
        assert_eq!(
            parse(
                &keys,
                &literal("JSON", json!({"op":"count_rows","alias":"x","extra":true}))
            ),
            Some(DraftIssue::Shape)
        );
        assert_eq!(
            parse(
                &keys,
                &literal("JSON", json!({"op":"count_rows","alias":"\t"}))
            ),
            Some(DraftIssue::InvalidToken)
        );
        assert_eq!(
            parse(
                &literal("List", json!([col("left_in", "a"), col("left_in", "a")])),
                &aggregation
            ),
            Some(DraftIssue::DuplicateKey)
        );
        assert_eq!(
            parse(
                &literal("List", json!([col("left_in", "a"), col("right_in", "a")])),
                &aggregation
            ),
            Some(DraftIssue::MixedSnapshot)
        );
        assert_eq!(
            parse(&literal("List", json!(["a"])), &aggregation),
            Some(DraftIssue::Shape)
        );
        assert_eq!(
            parse(
                &keys,
                &literal("JSON", json!({"op":"count_rows","alias":"x".repeat(4096)}))
            ),
            Some(DraftIssue::TooLarge)
        );
    }

    #[test]
    fn valid_claim_does_not_change_draft_or_create_provider() {
        let workflow = document();
        let (keys, aggregation) = opts();
        let parsed = parse_group_options(&keys, &aggregation).unwrap();
        let fields = group_v1_fields().unwrap();
        assert_eq!(
            verify_group_draft(
                &workflow,
                fields,
                &id("left_in"),
                &id("matched"),
                None,
                &parsed
            ),
            Err(DraftIssue::Provider(
                ColumnIdentityError::ProviderUnavailable
            ))
        );
        assert_eq!(
            verify_group_draft(
                &workflow,
                fields,
                &id("left_in"),
                &id("wrong"),
                None,
                &parsed
            ),
            Err(DraftIssue::Destination)
        );
        let mut wrong = fields;
        wrong.swap(0, 3);
        assert_eq!(
            verify_group_draft(
                &workflow,
                wrong,
                &id("left_in"),
                &id("matched"),
                None,
                &parsed
            ),
            Err(DraftIssue::DirectedFields)
        );
        assert_eq!(workflow.revision(), 9);
        assert!(workflow.body().is_empty());
    }

    #[test]
    fn current_native_issuer_stages_group_without_workflow_mutation() {
        use crate::workflow::column_identity::authoring_provider::ColumnSpec;
        use crate::workflow::WorkflowDraft;
        use crate::{EditorSession, Scalar};
        use std::rc::Rc;

        let mut draft = WorkflowDraft::new("Group authoring only", EditorSession::new(document()));
        let bytes_before = draft.to_bytes().unwrap();
        let history_before = draft.editor().history_state();
        let source = id("left_in");
        let destination = id("matched");
        let session = Rc::new(());
        let request = draft
            .stage_native_sort_define(
                &session,
                &source,
                ["Dept", "Region"]
                    .map(|caption| ColumnSpec {
                        caption: caption.into(),
                        kind: Scalar::Text,
                        nullable: false,
                        available: true,
                    })
                    .to_vec(),
            )
            .unwrap();
        let (mut attachment, _) = draft.apply_native_sort_define(&session, request).unwrap();
        let workflow = draft.editor().document();
        let visit = attachment.begin_sort_visit(workflow, &session).unwrap();
        let lease = attachment
            .sort_lease(workflow, &session, &visit, &source)
            .unwrap();
        let proof = attachment
            .authenticated_schema(workflow, &session, &visit, &source, &lease)
            .unwrap();
        let choices = proof.text_column_choices().unwrap();
        let [dept, region] = choices.as_slice() else {
            panic!("two choices")
        };
        let fields = group_v1_fields().unwrap();
        let alias = "  Số \"hàng\"  ";
        let chosen = [region, dept];
        let built = build_group_literals(
            workflow,
            fields,
            &source,
            &destination,
            &proof,
            &chosen,
            alias,
        )
        .unwrap();
        assert_eq!(
            built.aggregations(),
            literal("JSON", json!({"op":"count_rows","alias":alias}))
        );
        let decoded = parse_group_options(built.keys(), built.aggregations()).unwrap();
        assert_eq!(decoded.count_alias(), alias);
        assert!(decoded
            .ordered_keys()
            .iter()
            .zip(chosen)
            .all(|(key, choice)| key == choice.reference()));
        let output = verified_group_output_columns(
            workflow,
            fields,
            &source,
            &destination,
            Some(&proof),
            &decoded,
        )
        .unwrap();
        assert_eq!(
            output,
            [
                GroupOutputColumn {
                    caption: "Region",
                    kind: FieldType::Text
                },
                GroupOutputColumn {
                    caption: "Dept",
                    kind: FieldType::Text
                },
                GroupOutputColumn {
                    caption: alias,
                    kind: FieldType::Integer
                },
            ]
        );
        assert_eq!(
            build_group_literals(
                workflow,
                fields,
                &source,
                &destination,
                &proof,
                &chosen,
                "Dept"
            )
            .err(),
            Some(DraftIssue::OutputColumnCollision)
        );
        assert_eq!(
            build_group_literals(
                workflow,
                fields,
                &source,
                &destination,
                &proof,
                &[region, region],
                alias
            )
            .err(),
            Some(DraftIssue::DuplicateKey)
        );
        let mut reverse_role = fields;
        reverse_role.swap(0, 3);
        assert_eq!(
            build_group_literals(
                workflow,
                reverse_role,
                &source,
                &destination,
                &proof,
                &chosen,
                alias
            )
            .err(),
            Some(DraftIssue::DirectedFields)
        );
        assert_eq!(
            build_group_literals(
                &workflow.clone(),
                fields,
                &source,
                &destination,
                &proof,
                &chosen,
                alias
            )
            .err(),
            Some(DraftIssue::Provider(ColumnIdentityError::StaleSchema))
        );
        assert_eq!(draft.to_bytes().unwrap(), bytes_before);
        assert_eq!(draft.editor().history_state(), history_before);
    }

    #[test]
    fn group_stage_reborrows_revised_schema_and_refuses_detached_old_literals() {
        use crate::workflow::column_identity::authoring_provider::{
            ColumnChange, ColumnSpec, SchemaChange,
        };
        use crate::workflow::WorkflowDraft;
        use crate::{EditorSession, Scalar};
        use std::rc::Rc;

        let mut draft =
            WorkflowDraft::new("Group reprojection only", EditorSession::new(document()));
        let wire_before = draft.to_bytes().unwrap();
        let history_before = draft.editor().history_state();
        let session = Rc::new(());
        let source = id("left_in");
        let destination = id("matched");
        let fields = group_v1_fields().unwrap();
        let spec = |caption: &str| ColumnSpec {
            caption: caption.into(),
            kind: Scalar::Text,
            nullable: false,
            available: true,
        };
        let request = draft
            .stage_native_sort_define(&session, &source, vec![spec("Department")])
            .unwrap();
        let (mut attachment, _) = draft.apply_native_sort_define(&session, request).unwrap();
        let workflow = draft.editor().document();
        let old_visit = attachment.begin_sort_visit(workflow, &session).unwrap();
        let old_lease = attachment
            .sort_lease(workflow, &session, &old_visit, &source)
            .unwrap();
        let old = {
            let proof = attachment
                .authenticated_schema(workflow, &session, &old_visit, &source, &old_lease)
                .unwrap();
            let choices = proof.text_column_choices().unwrap();
            build_group_literals(
                workflow,
                fields,
                &source,
                &destination,
                &proof,
                &[&choices[0]],
                "Rows",
            )
            .unwrap()
        };
        let replacement = {
            let schema = attachment.schema(workflow, &session, &source).unwrap();
            SchemaChange::Replace {
                expected: schema.revision().clone(),
                columns: vec![ColumnChange::Keep {
                    id: schema.columns()[0].id().clone(),
                    spec: spec("Sales team"),
                }],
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
            stage_group_authoring(
                workflow,
                fields,
                &source,
                &destination,
                &proof,
                old.keys(),
                old.aggregations()
            )
            .err(),
            Some(DraftIssue::Provider(ColumnIdentityError::StaleSchema))
        );

        let choices = proof.text_column_choices().unwrap();
        let fresh = build_group_literals(
            workflow,
            fields,
            &source,
            &destination,
            &proof,
            &[&choices[0]],
            "Rows",
        )
        .unwrap();
        let candidate = stage_group_authoring(
            workflow,
            fields,
            &source,
            &destination,
            &proof,
            fresh.keys(),
            fresh.aggregations(),
        )
        .unwrap();
        assert_eq!(candidate.source(), &source);
        assert_eq!(candidate.destination(), &destination);
        assert_eq!(candidate.ordered_keys(), &[choices[0].reference().clone()]);
        assert_eq!(
            candidate.output_columns(),
            [
                GroupOutputColumn {
                    caption: "Sales team",
                    kind: FieldType::Text
                },
                GroupOutputColumn {
                    caption: "Rows",
                    kind: FieldType::Integer
                },
            ]
        );
        let staged_literals = candidate.literals().unwrap();
        assert_eq!(staged_literals.keys(), fresh.keys());
        assert_eq!(staged_literals.aggregations(), old.aggregations());
        assert_ne!(staged_literals.keys(), old.keys());
        assert_eq!(draft.to_bytes().unwrap(), wire_before);
        assert_eq!(draft.editor().history_state(), history_before);
    }
}
