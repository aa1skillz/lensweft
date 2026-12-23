//! Producer integration witnesses for authenticated Group/Deduplicate Apply.
//! Synthetic workflow bytes and the existing native Define provider only.

use std::rc::Rc;

use lensweft_editor::{
    workflow::{
        column_identity::{
            authoring_provider::{
                ColumnChange, ColumnSpec, GroupingApplyIssue, GroupingConsumerVisit,
                GroupingFormStage, GroupingFormTargets, GroupingSchemaLease, GroupingStage,
                GroupingTargets, MetadataError, NativeGroupingOperation,
                NativeSortSchemaAttachment, SchemaChange, StagedGrouping,
            },
            ColumnIdentityError, ColumnRef,
        },
        decode,
        deduplicate_binding::{
            build_deduplicate_literals, deduplicate_v1_fields, DeduplicateBindingIssue,
            DeduplicateTables,
        },
        group_join::{
            group::{build_group_literals, group_v1_fields},
            DraftIssue,
        },
        OpenedWorkflow, WorkflowDraft,
    },
    Action, Command, EditError, EditorSession, HistoryStateId, Id, InsertionSlot, Node, Scalar,
    Scope, Variable, WorkflowDocument,
};
use serde_json::{json, Value};

use GroupingApplyIssue as Apply;
use NativeGroupingOperation::{Deduplicate, Group};

const COUNT_ALIAS: &str = "  Số hàng  ";
const KEEP_FIRST: &str = "keep_first";

fn id(raw: &str) -> Id {
    Id::new(raw).unwrap()
}

struct Fixture {
    draft: WorkflowDraft,
    session: Rc<()>,
    source: Id,
    retained: Id,
    duplicates: Id,
    read_only: Id,
}

impl Fixture {
    fn new() -> Self {
        let source = id("source_rows");
        let retained = id("retained_rows");
        let duplicates = id("duplicate_rows");
        let read_only = id("other_input");
        let vars = [
            (&source, Scope::Input),
            (&retained, Scope::Output),
            (&duplicates, Scope::Local),
            (&read_only, Scope::Input),
        ]
        .into_iter()
        .map(|(id, scope)| Variable {
            id: id.clone(),
            name: "Same display name".into(),
            ty: Scalar::DataTable,
            scope,
        })
        .collect();
        let body = ["before", "after"].map(|name| Node::Action {
            id: id(name),
            action: Action::Log {
                message: name.into(),
            },
        });
        let document =
            WorkflowDocument::with_variables(id("workflow"), 9, body.to_vec(), vars).unwrap();
        Self {
            draft: WorkflowDraft::new("Inert group and deduplicate", EditorSession::new(document)),
            session: Rc::new(()),
            source,
            retained,
            duplicates,
            read_only,
        }
    }

    fn slot(&self) -> InsertionSlot {
        let current = self.draft.editor().document();
        InsertionSlot {
            workflow: current.id().clone(),
            revision: current.revision(),
            scope: vec![],
            left: Some(id("before")),
            right: Some(id("after")),
        }
    }

    fn install(&mut self) -> NativeSortSchemaAttachment {
        let spec = |caption: &str, nullable| ColumnSpec {
            caption: caption.into(),
            kind: Scalar::Text,
            available: true,
            nullable,
        };
        let columns = vec![
            spec("Department", false),
            spec("Region", false),
            spec("Nullable", true),
        ];
        let request = self
            .draft
            .stage_native_sort_define(&self.session, &self.source, columns)
            .unwrap();
        self.draft
            .apply_native_sort_define(&self.session, request)
            .unwrap()
            .0
    }

    fn expected_keys(&self, attachment: &NativeSortSchemaAttachment) -> [String; 2] {
        let schema = attachment
            .schema(self.draft.editor().document(), &self.session, &self.source)
            .unwrap();
        [1, 0].map(|i| schema.columns()[i].id().as_str().to_owned())
    }
}

fn snapshot(draft: &WorkflowDraft) -> (Vec<u8>, HistoryStateId, usize) {
    (
        draft.to_bytes().unwrap(),
        draft.editor().history_state(),
        draft.editor().undo_depth(),
    )
}

fn graph(draft: &WorkflowDraft) -> Value {
    let mut value: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    value.as_object_mut().unwrap().remove("revision");
    value
}

fn assert_wire(
    f: &Fixture,
    action: &str,
    node: &str,
    expected_keys: &[String; 2],
    outputs: Value,
) -> Value {
    let bytes = f.draft.to_bytes().unwrap();
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    let value = &document["body"][1];
    assert_eq!(value["action"], action);
    assert_eq!(value["version"], 1);
    assert_eq!(value["id"], node);
    assert_eq!(
        value["inputs"]["table"],
        json!({"kind":"variable", "id":f.source.as_str()})
    );
    assert_eq!(value["outputs"], outputs);
    let keys = &value["inputs"]["keys"];
    assert_eq!(keys["kind"], "literal");
    assert_eq!(keys["value"]["type"], "List");
    let list = keys["value"]["value"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    for (entry, expected) in list.iter().zip(expected_keys) {
        assert_eq!(entry["type"], "Record");
        let fields = entry["value"].as_object().unwrap();
        assert_eq!(fields.len(), 5);
        for key in [
            "table_id",
            "provider_id",
            "schema_id",
            "schema_revision",
            "column_id",
        ] {
            assert_eq!(fields[key]["type"], "Text");
            assert!(fields[key]["value"].is_string());
        }
        assert_eq!(fields["column_id"]["value"], expected.as_str());
        assert_eq!(fields["table_id"]["value"], f.source.as_str());
    }
    assert_eq!(
        lensweft_catalog::availability(action, Some(1)),
        lensweft_catalog::Availability::Unsupported
    );
    let OpenedWorkflow::ReadOnly(cold) = decode(&bytes).unwrap() else {
        panic!("a saved typed action may not acquire a live operation proof on cold Open");
    };
    assert_eq!(cold.original_bytes(), bytes);
    value.clone()
}

fn assert_generic_copy_refused(f: &Fixture) {
    let Node::Action { action, .. } = &f.draft.editor().document().body()[1] else {
        panic!("expected actual persisted authored node");
    };
    let mut other = Fixture::new();
    let before = snapshot(&other.draft);
    let slot = other.slot();
    assert_eq!(
        other.draft.dispatch(Command::InsertAction {
            slot,
            node_id: id("unproved"),
            action: action.clone()
        }),
        Err(EditError::InvalidBinding),
    );
    assert_eq!(snapshot(&other.draft), before);
}

fn undo_once(f: &mut Fixture, before_graph: &Value, old_depth: usize) {
    assert_eq!(f.draft.editor().undo_depth(), old_depth + 1);
    f.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(f.draft.editor().undo_depth(), old_depth);
    assert_eq!(graph(&f.draft), *before_graph);
}

fn reverse_schema(f: &Fixture, attachment: &mut NativeSortSchemaAttachment) {
    let current = f.draft.editor().document();
    let replacement = {
        let schema = attachment.schema(current, &f.session, &f.source).unwrap();
        SchemaChange::Replace {
            expected: schema.revision().clone(),
            columns: schema
                .columns()
                .iter()
                .rev()
                .map(|col| ColumnChange::Keep {
                    id: col.id().clone(),
                    spec: col.spec().clone(),
                })
                .collect(),
        }
    };
    attachment
        .change_schema(current, &f.session, &f.source, replacement)
        .unwrap();
}

struct Wire {
    keys: String,
    argument: String,
}

impl Wire {
    fn group<'a>(&'a self, destination: &'a Id) -> GroupingTargets<'a> {
        GroupingTargets::Group {
            fields: group_v1_fields().unwrap(),
            destination,
            keys: &self.keys,
            aggregations: &self.argument,
        }
    }

    fn deduplicate<'a>(&'a self, retained: &'a Id, duplicates: &'a Id) -> GroupingTargets<'a> {
        GroupingTargets::Deduplicate {
            fields: deduplicate_v1_fields().unwrap(),
            retained,
            duplicates,
            keys: &self.keys,
            policy: &self.argument,
        }
    }
}

fn wire_for(
    f: &Fixture,
    attachment: &NativeSortSchemaAttachment,
    visit: &GroupingConsumerVisit,
    lease: &GroupingSchemaLease,
    operation: NativeGroupingOperation,
) -> Wire {
    let document = f.draft.editor().document();
    let proof = attachment
        .grouping_schema(&f.draft, &f.session, visit, lease)
        .unwrap();
    let choices = proof.text_column_choices().unwrap();
    let [first, second] = choices.as_slice() else {
        panic!("only non-null Text is eligible");
    };
    match operation {
        Group => {
            let built = build_group_literals(
                document,
                group_v1_fields().unwrap(),
                &f.source,
                &f.retained,
                &proof,
                &[second, first],
                COUNT_ALIAS,
            )
            .unwrap();
            Wire {
                keys: built.keys().to_owned(),
                argument: built.aggregations().to_owned(),
            }
        }
        Deduplicate => {
            let keys = [second.reference().clone(), first.reference().clone()];
            let built = build_deduplicate_literals(
                deduplicate_v1_fields().unwrap(),
                document,
                DeduplicateTables {
                    source: &f.source,
                    retained: &f.retained,
                    duplicates: &f.duplicates,
                },
                &keys,
                KEEP_FIRST,
                &proof,
            )
            .unwrap();
            Wire {
                keys: built.keys().to_string(),
                argument: built.policy().to_string(),
            }
        }
    }
}

fn stage(
    f: &Fixture,
    attachment: &NativeSortSchemaAttachment,
    visit: &GroupingConsumerVisit,
    lease: &GroupingSchemaLease,
    node: &str,
    targets: GroupingTargets<'_>,
) -> Result<StagedGrouping, Apply> {
    attachment.stage_grouping(
        &f.draft,
        &f.session,
        visit,
        lease,
        GroupingStage {
            slot: f.slot(),
            node_id: id(node),
            targets,
        },
    )
}

#[test]
fn group_and_deduplicate_apply_exact_authored_wire_with_one_undo_and_cold_readonly() {
    for operation in [Group, Deduplicate] {
        let mut f = Fixture::new();
        let mut attachment = f.install();
        let slot = f.slot();
        let prior = snapshot(&f.draft);
        let before_graph = graph(&f.draft);
        let expected_keys = f.expected_keys(&attachment);
        let visit = attachment
            .begin_grouping_visit(&f.draft, &f.session, operation, &f.source)
            .unwrap();
        let lease = attachment
            .grouping_lease(&f.draft, &f.session, &visit)
            .unwrap();
        let wire = wire_for(&f, &attachment, &visit, &lease, operation);
        let (targets, action, outputs, option, expected) = match operation {
            Group => (
                wire.group(&f.retained),
                "data.group",
                json!({"table":f.retained.as_str()}),
                "aggregations",
                json!({"kind":"literal","value":{"type":"JSON","value":{"op":"count_rows","alias":COUNT_ALIAS}}}),
            ),
            Deduplicate => (
                wire.deduplicate(&f.retained, &f.duplicates),
                "data.deduplicate",
                json!({"table":f.retained.as_str(),"duplicates":f.duplicates.as_str()}),
                "policy",
                json!({"kind":"literal","value":{"type":"Text","value":KEEP_FIRST}}),
            ),
        };
        let prepared = stage(&f, &attachment, &visit, &lease, "authored", targets).unwrap();
        assert_eq!(snapshot(&f.draft), prior);
        attachment
            .apply_grouping(&mut f.draft, &f.session, &visit, &lease, &slot, prepared)
            .unwrap();
        let step = assert_wire(&f, action, "authored", &expected_keys, outputs);
        assert_eq!(step["inputs"][option], expected);
        assert_eq!(f.draft.editor().document().revision(), slot.revision + 1);
        assert!(attachment
            .grouping_schema(&f.draft, &f.session, &visit, &lease)
            .is_err());
        assert_generic_copy_refused(&f);
        undo_once(&mut f, &before_graph, prior.2);
    }
}

#[test]
fn grouping_requires_matching_operation_distinct_writable_outputs_and_unique_alias() {
    let mut f = Fixture::new();
    let mut attachment = f.install();
    let prior = snapshot(&f.draft);
    let group_visit = attachment
        .begin_grouping_visit(&f.draft, &f.session, Group, &f.source)
        .unwrap();
    let group_lease = attachment
        .grouping_lease(&f.draft, &f.session, &group_visit)
        .unwrap();
    let group = wire_for(&f, &attachment, &group_visit, &group_lease, Group);
    let colliding = Wire {
        keys: group.keys.clone(),
        argument: json!({"kind":"literal","value":{"type":"JSON","value":{"op":"count_rows","alias":"Department"}}}).to_string(),
    };
    assert_eq!(
        stage(
            &f,
            &attachment,
            &group_visit,
            &group_lease,
            "alias",
            colliding.group(&f.retained)
        )
        .err(),
        Some(Apply::Group(DraftIssue::OutputColumnCollision)),
    );
    assert_eq!(
        stage(
            &f,
            &attachment,
            &group_visit,
            &group_lease,
            "readonly",
            group.group(&f.read_only)
        )
        .err(),
        Some(Apply::Group(DraftIssue::Destination)),
    );
    assert_eq!(snapshot(&f.draft), prior);
    let dedup_visit = attachment
        .begin_grouping_visit(&f.draft, &f.session, Deduplicate, &f.source)
        .unwrap();
    let dedup_lease = attachment
        .grouping_lease(&f.draft, &f.session, &dedup_visit)
        .unwrap();
    let dedup = wire_for(&f, &attachment, &dedup_visit, &dedup_lease, Deduplicate);
    assert_eq!(
        stage(
            &f,
            &attachment,
            &dedup_visit,
            &dedup_lease,
            "wrong_operation",
            group.group(&f.retained)
        )
        .err(),
        Some(Apply::OperationMismatch),
    );
    assert_eq!(
        stage(
            &f,
            &attachment,
            &dedup_visit,
            &dedup_lease,
            "aliased",
            dedup.deduplicate(&f.retained, &f.retained)
        )
        .err(),
        Some(Apply::Deduplicate(DeduplicateBindingIssue::Configuration(
            ColumnIdentityError::DestinationCollision
        ))),
    );
    assert_eq!(
        stage(
            &f,
            &attachment,
            &dedup_visit,
            &dedup_lease,
            "readonly",
            dedup.deduplicate(&f.retained, &f.read_only)
        )
        .err(),
        Some(Apply::Deduplicate(DeduplicateBindingIssue::Configuration(
            ColumnIdentityError::InvalidDestination
        ))),
    );
    assert_eq!(snapshot(&f.draft), prior);
}

#[test]
fn staged_group_refuses_a_second_current_lease_and_a_different_valid_gap() {
    let mut f = Fixture::new();
    let mut attachment = f.install();
    let slot = f.slot();
    let before = snapshot(&f.draft);
    let visit = attachment
        .begin_grouping_visit(&f.draft, &f.session, Group, &f.source)
        .unwrap();
    let original = attachment
        .grouping_lease(&f.draft, &f.session, &visit)
        .unwrap();
    let alias = attachment
        .grouping_lease(&f.draft, &f.session, &visit)
        .unwrap();
    let wire = wire_for(&f, &attachment, &visit, &original, Group);

    // An independent current lease can borrow the proof on this same visit,
    // but cannot substitute for the exact lease used to seal the Stage.
    assert!(attachment
        .grouping_schema(&f.draft, &f.session, &visit, &alias)
        .is_ok());
    let held = stage(
        &f,
        &attachment,
        &visit,
        &original,
        "held",
        wire.group(&f.retained),
    )
    .unwrap();
    assert_eq!(
        attachment.apply_grouping(&mut f.draft, &f.session, &visit, &alias, &slot, held),
        Err(Apply::Authority(MetadataError::ForeignSession)),
    );
    let moved = InsertionSlot {
        left: None,
        right: Some(id("before")),
        ..slot.clone()
    };
    let held = stage(
        &f,
        &attachment,
        &visit,
        &original,
        "held",
        wire.group(&f.retained),
    )
    .unwrap();
    assert_eq!(
        attachment.apply_grouping(&mut f.draft, &f.session, &visit, &original, &moved, held),
        Err(Apply::TargetChanged),
    );
    assert_eq!(snapshot(&f.draft), before);
}

#[test]
fn deduplicate_reborrow_refuses_both_retired_lease_and_old_ordered_wire() {
    let mut f = Fixture::new();
    let mut attachment = f.install();
    let slot = f.slot();
    let before = snapshot(&f.draft);
    let old_visit = attachment
        .begin_grouping_visit(&f.draft, &f.session, Deduplicate, &f.source)
        .unwrap();
    let old_lease = attachment
        .grouping_lease(&f.draft, &f.session, &old_visit)
        .unwrap();
    let old = wire_for(&f, &attachment, &old_visit, &old_lease, Deduplicate);
    let staged = stage(
        &f,
        &attachment,
        &old_visit,
        &old_lease,
        "old",
        old.deduplicate(&f.retained, &f.duplicates),
    )
    .unwrap();

    reverse_schema(&f, &mut attachment);
    assert_eq!(
        attachment.apply_grouping(
            &mut f.draft,
            &f.session,
            &old_visit,
            &old_lease,
            &slot,
            staged
        ),
        Err(Apply::Authority(MetadataError::ForeignSession)),
    );
    let visit = attachment
        .begin_grouping_visit(&f.draft, &f.session, Deduplicate, &f.source)
        .unwrap();
    let lease = attachment
        .grouping_lease(&f.draft, &f.session, &visit)
        .unwrap();
    assert_eq!(
        stage(
            &f,
            &attachment,
            &visit,
            &lease,
            "stale",
            old.deduplicate(&f.retained, &f.duplicates)
        )
        .err(),
        Some(Apply::Deduplicate(DeduplicateBindingIssue::Configuration(
            ColumnIdentityError::StaleSchema
        ))),
    );
    assert_eq!(snapshot(&f.draft), before);

    let fresh = wire_for(&f, &attachment, &visit, &lease, Deduplicate);
    let prepared = stage(
        &f,
        &attachment,
        &visit,
        &lease,
        "fresh",
        fresh.deduplicate(&f.retained, &f.duplicates),
    )
    .unwrap();
    let expected_keys = {
        let schema = attachment
            .schema(f.draft.editor().document(), &f.session, &f.source)
            .unwrap();
        // After reversing, the nullable column is first and never a choice.
        [2, 1].map(|i| schema.columns()[i].id().as_str().to_owned())
    };
    attachment
        .apply_grouping(&mut f.draft, &f.session, &visit, &lease, &slot, prepared)
        .unwrap();
    assert_eq!(f.draft.editor().undo_depth(), before.2 + 1);
    assert_wire(
        &f,
        "data.deduplicate",
        "fresh",
        &expected_keys,
        json!({"table":f.retained.as_str(),"duplicates":f.duplicates.as_str()}),
    );
}

#[test]
fn native_predicate_and_grouping_visits_stay_type_separate_and_revocable() {
    use lensweft_editor::workflow::column_identity::authoring_provider::NativePredicateOperation;

    let mut f = Fixture::new();
    let mut attachment = f.install();
    let before = snapshot(&f.draft);
    let predicate = attachment
        .begin_predicate_visit(
            &f.draft,
            &f.session,
            NativePredicateOperation::Filter,
            &f.source,
        )
        .unwrap();
    let predicate_lease = attachment
        .predicate_lease(&f.draft, &f.session, &predicate)
        .unwrap();
    let group = attachment
        .begin_grouping_visit(&f.draft, &f.session, Group, &f.source)
        .unwrap();
    let lease = attachment
        .grouping_lease(&f.draft, &f.session, &group)
        .unwrap();
    assert!(attachment
        .predicate_schema(&f.draft, &f.session, &predicate, &predicate_lease)
        .is_err());
    assert!(!attachment.revoke_predicate_visit(&predicate));
    assert!(attachment
        .grouping_schema(&f.draft, &f.session, &group, &lease)
        .is_ok());
    let dedup = attachment
        .begin_grouping_visit(&f.draft, &f.session, Deduplicate, &f.source)
        .unwrap();
    assert!(!attachment.revoke_grouping_visit(&group));
    assert!(attachment.revoke_grouping_visit(&dedup));
    assert_eq!(snapshot(&f.draft), before);
}

#[test]
fn typed_grouping_keeps_exact_wire_and_checks_choices_before_sealing() {
    for operation in [Group, Deduplicate] {
        let mut f = Fixture::new();
        let mut attachment = f.install();
        let slot = f.slot();
        let before = snapshot(&f.draft);
        let graph_before = graph(&f.draft);
        let projected_keys = f.expected_keys(&attachment);
        let visit = attachment
            .begin_grouping_visit(&f.draft, &f.session, operation, &f.source)
            .unwrap();
        let lease = attachment
            .grouping_lease(&f.draft, &f.session, &visit)
            .unwrap();
        let legacy = wire_for(&f, &attachment, &visit, &lease, operation);
        let ordered = {
            let proof = attachment
                .grouping_schema(&f.draft, &f.session, &visit, &lease)
                .unwrap();
            let choices = proof.text_column_choices().unwrap();
            let [first, second] = choices.as_slice() else {
                panic!("exact eligible choices")
            };
            [second.reference().clone(), first.reference().clone()]
        };
        let stage_form = |keys: &[ColumnRef], option: &str| {
            let targets = match operation {
                Group => GroupingFormTargets::Group {
                    fields: group_v1_fields().unwrap(),
                    destination: &f.retained,
                    ordered_keys: keys,
                    count_alias: option,
                },
                Deduplicate => GroupingFormTargets::Deduplicate {
                    fields: deduplicate_v1_fields().unwrap(),
                    retained: &f.retained,
                    duplicates: &f.duplicates,
                    ordered_keys: keys,
                    retain_policy: option,
                },
            };
            attachment.stage_grouping_form(
                &f.draft,
                &f.session,
                &visit,
                &lease,
                GroupingFormStage {
                    slot: slot.clone(),
                    node_id: id("typed"),
                    targets,
                },
            )
        };

        let [duplicate, _] = &ordered;
        let duplicate = [duplicate.clone(), duplicate.clone()];
        let (action, field, option, outputs, bad, issue, duplicate_issue) = match operation {
            Group => (
                "data.group",
                "aggregations",
                COUNT_ALIAS,
                json!({"table":f.retained.as_str()}),
                "Department",
                Apply::Group(DraftIssue::OutputColumnCollision),
                Apply::Group(DraftIssue::DuplicateKey),
            ),
            Deduplicate => (
                "data.deduplicate",
                "policy",
                KEEP_FIRST,
                json!({"table":f.retained.as_str(),"duplicates":f.duplicates.as_str()}),
                "keep_last",
                Apply::Deduplicate(DeduplicateBindingIssue::Policy),
                Apply::Deduplicate(DeduplicateBindingIssue::DuplicateKey),
            ),
        };
        assert_eq!(stage_form(&ordered, bad).err(), Some(issue));
        assert_eq!(stage_form(&duplicate, option).err(), Some(duplicate_issue));
        assert_eq!(snapshot(&f.draft), before);

        let staged = stage_form(&ordered, option).unwrap();
        assert_eq!(snapshot(&f.draft), before);
        attachment
            .apply_grouping(&mut f.draft, &f.session, &visit, &lease, &slot, staged)
            .unwrap();
        let persisted = assert_wire(&f, action, "typed", &projected_keys, outputs);
        assert_eq!(
            persisted["inputs"]["keys"],
            serde_json::from_str::<Value>(&legacy.keys).unwrap()
        );
        assert_eq!(
            persisted["inputs"][field],
            serde_json::from_str::<Value>(&legacy.argument).unwrap()
        );
        undo_once(&mut f, &graph_before, before.2);
    }
}

#[test]
fn saved_grouping_rechecks_the_exact_lease_and_reopens_without_rebinding() {
    use lensweft_editor::workflow::column_identity::{
        authoring_provider::{GroupingSavedStage, SavedTableTarget},
        saved::{grouping_options, open_for_authoring},
    };
    for operation in [Group, Deduplicate] {
        let mut f = Fixture::new();
        let mut owner = f.install();
        let slot = f.slot();
        let visit = owner
            .begin_grouping_visit(&f.draft, &f.session, operation, &f.source)
            .unwrap();
        let lease = owner.grouping_lease(&f.draft, &f.session, &visit).unwrap();
        let wire = wire_for(&f, &owner, &visit, &lease, operation);
        let targets = match operation {
            Group => wire.group(&f.retained),
            Deduplicate => wire.deduplicate(&f.retained, &f.duplicates),
        };
        let insert = stage(&f, &owner, &visit, &lease, "saved", targets).unwrap();
        owner
            .apply_grouping(&mut f.draft, &f.session, &visit, &lease, &slot, insert)
            .unwrap();
        let target = SavedTableTarget {
            workflow: slot.workflow,
            revision: f.draft.editor().document().revision(),
            node_id: id("saved"),
        };
        let before = snapshot(&f.draft);
        let before_graph = graph(&f.draft);
        let visit = owner
            .begin_grouping_visit(&f.draft, &f.session, operation, &f.source)
            .unwrap();
        let lease = owner.grouping_lease(&f.draft, &f.session, &visit).unwrap();
        let other = owner.grouping_lease(&f.draft, &f.session, &visit).unwrap();
        let proof = owner
            .grouping_schema(&f.draft, &f.session, &visit, &lease)
            .unwrap();
        let keys = proof
            .text_column_choices()
            .unwrap()
            .into_iter()
            .map(|c| c.reference().clone())
            .collect::<Vec<_>>();
        let prepare = || {
            let selection = match operation {
                Group => GroupingFormTargets::Group {
                    fields: group_v1_fields().unwrap(),
                    destination: &f.duplicates,
                    ordered_keys: &keys,
                    count_alias: COUNT_ALIAS,
                },
                Deduplicate => GroupingFormTargets::Deduplicate {
                    fields: deduplicate_v1_fields().unwrap(),
                    retained: &f.duplicates,
                    duplicates: &f.retained,
                    ordered_keys: &keys,
                    retain_policy: KEEP_FIRST,
                },
            };
            owner
                .stage_saved_grouping_controls(
                    &f.draft,
                    &f.session,
                    &visit,
                    &lease,
                    GroupingSavedStage {
                        target: target.clone(),
                        selection,
                    },
                )
                .unwrap()
        };
        let wrong = prepare();
        let ready = prepare();
        assert!(owner
            .apply_saved_grouping_controls(&mut f.draft, &f.session, &visit, &other, &target, wrong)
            .is_err());
        assert_eq!(snapshot(&f.draft), before);
        owner
            .apply_saved_grouping_controls(&mut f.draft, &f.session, &visit, &lease, &target, ready)
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("saved.lwflow");
        f.draft.save_as(&path).unwrap();
        let OpenedWorkflow::Editable(reopened) = open_for_authoring(&path).unwrap() else {
            panic!("exact configuration")
        };
        assert_eq!(reopened.to_bytes().unwrap(), f.draft.to_bytes().unwrap());
        assert!(!reopened.editor().document().body().is_empty());
        let Node::Action {
            action: Action::Catalog(node),
            ..
        } = &reopened.editor().document().body()[1]
        else {
            panic!("saved node")
        };
        assert_eq!(grouping_options(node).unwrap().0, keys);
        assert_eq!(node.bindings().outputs["table"], f.duplicates);
        assert!(owner
            .schema(reopened.editor().document(), &f.session, &f.source)
            .is_err());
        let mut bad: Value = serde_json::from_slice(&reopened.to_bytes().unwrap()).unwrap();
        bad["body"][1]["inputs"]["keys"]["value"]["value"][0]["value"]["table_id"]["value"] =
            json!("another");
        for mutation in ["foreign", "extra", "wrong type", "scope"] {
            let mut tampered: Value =
                serde_json::from_slice(&reopened.to_bytes().unwrap()).unwrap();
            let step = &mut tampered["body"][1];
            match mutation {
                "foreign" => tampered = bad.clone(),
                "extra" => step["inputs"]["keys"]["extra"] = json!(true),
                "wrong type" => step["inputs"]["keys"]["value"]["type"] = json!("JSON"),
                _ => step["outputs"]["table"] = json!("source_rows"),
            }
            let bytes = serde_json::to_vec(&tampered).unwrap();
            std::fs::write(&path, &bytes).unwrap();
            let OpenedWorkflow::ReadOnly(cold) = open_for_authoring(&path).unwrap() else {
                panic!("unexpected admission: {mutation}")
            };
            assert_eq!(cold.original_bytes(), bytes);
        }
        undo_once(&mut f, &before_graph, before.2);
    }
}
