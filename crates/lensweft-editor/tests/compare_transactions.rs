//! Live two-source authoring, saved references and the result schema.
use lensweft_editor::{
    workflow::{
        column_identity::{
            authoring_provider::*,
            saved::{decode_for_run, keeps_names},
            MAX_SAVED_NAME_BYTES,
        },
        typed_join::*,
        OpenedWorkflow, WorkflowDraft,
    },
    Action, Command, EditError, EditorSession, Id, InsertionSlot, Node, Scalar, Scope, Variable,
    WorkflowDocument,
};
use serde_json::{json, Value};
use std::rc::Rc;

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

struct Form {
    draft: Box<WorkflowDraft>,
    session: Rc<()>,
    columns: NativeSortSchemaAttachment,
}

impl Form {
    fn new() -> Self {
        Self::with_key("invoice")
    }

    fn with_key(key: &str) -> Self {
        let variables = ["a", "b", "out"].map(|name| Variable {
            id: id(name),
            name: name.into(),
            ty: Scalar::DataTable,
            scope: if name == "out" {
                Scope::Local
            } else {
                Scope::Input
            },
        });
        let doc =
            WorkflowDocument::with_variables(id("flow"), 0, vec![], variables.into()).unwrap();
        let mut draft = Box::new(WorkflowDraft::new("Compare", EditorSession::new(doc)));
        let session = Rc::new(());
        let specs = || {
            [key, "amount"]
                .map(|name| ColumnSpec {
                    caption: name.into(),
                    kind: Scalar::Text,
                    nullable: false,
                    available: true,
                })
                .to_vec()
        };
        let request = draft
            .stage_native_sort_define(&session, &id("a"), specs())
            .unwrap();
        let mut columns = draft.apply_native_sort_define(&session, request).unwrap().0;
        columns
            .change_described_schema(
                draft.editor().document(),
                &session,
                &id("b"),
                SchemaChange::Define(specs()),
            )
            .unwrap();
        Self {
            draft,
            session,
            columns,
        }
    }

    fn slot(&self) -> InsertionSlot {
        let doc = self.draft.editor().document();
        InsertionSlot {
            workflow: id("flow"),
            revision: doc.revision(),
            scope: vec![],
            left: doc.body().last().map(|node| node.id().clone()),
            right: None,
        }
    }

    fn stage(&mut self, tables: [&str; 2]) -> (JoinConsumerVisit, JoinSourceLease, CompareStage) {
        let slot = self.slot();
        let target = if slot.left.is_none() {
            TypedTableTarget::Insert {
                slot,
                node_id: id("check"),
            }
        } else {
            TypedTableTarget::Saved(SavedTableTarget {
                workflow: id("flow"),
                revision: slot.revision,
                node_id: id("check"),
            })
        };
        let visit = self
            .columns
            .begin_join_visit(&self.draft, &self.session, tables.map(id).each_ref())
            .unwrap();
        let lease = self
            .columns
            .join_source_lease(&self.draft, &self.session, &visit)
            .unwrap();
        let [a, b] = self
            .columns
            .join_schemas(&self.draft, &self.session, &visit, &lease)
            .unwrap()
            .map(|schema| {
                schema
                    .listed_column_choices()
                    .unwrap()
                    .iter()
                    .map(|c| c.reference().clone())
                    .collect::<Vec<_>>()
            });
        let compare = JoinCompare::Text {
            ignore_case: false,
            ignore_spaces: false,
            normalize_nfc: false,
            ignore_leading_zeros: false,
        };
        let config = CompareTables {
            pairs: vec![JoinPair {
                left: a[0].clone(),
                right: b[0].clone(),
                compare,
            }],
            values: vec![CompareValue {
                left: a[1].clone(),
                right: b[1].clone(),
                compare,
                label: "amount".into(),
                left_name: "first".into(),
                right_name: "second".into(),
            }],
            status: CompareStatus {
                name: "difference".into(),
                only_left: "A".into(),
                only_right: "B".into(),
                same: "same".into(),
            },
            rows: CompareRows::Different,
        };
        (
            visit,
            lease,
            CompareStage {
                target,
                destination: id("out"),
                declare: vec![],
                compare: config,
            },
        )
    }

    fn put(&mut self, tables: [&str; 2]) {
        let (visit, lease, request) = self.stage(tables);
        let target = request.target.clone();
        let before = self.draft.to_bytes().unwrap();
        let staged = self
            .columns
            .stage_compare(&self.draft, &self.session, &visit, &lease, request)
            .unwrap();
        let wire = self
            .columns
            .compare_wire(&self.draft, &self.session, &visit, &lease, &staged)
            .unwrap();
        assert_eq!(self.draft.to_bytes().unwrap(), before);
        self.columns
            .apply_compare(
                &mut self.draft,
                &self.session,
                &visit,
                &lease,
                &target,
                staged,
            )
            .unwrap();
        assert_eq!(self.draft.to_bytes().unwrap(), wire.bytes);
    }

    fn graph(&self) -> Value {
        let wire: Value = serde_json::from_slice(&self.draft.to_bytes().unwrap()).unwrap();
        wire["body"].clone()
    }

    fn result(&self) -> Vec<String> {
        let schema = self
            .columns
            .describe_schema(self.draft.editor().document(), &self.session, &id("out"))
            .unwrap();
        schema
            .columns()
            .iter()
            .map(|c| c.spec().caption.clone())
            .collect()
    }
}

#[test]
fn preview_apply_recall_and_replace_both_sources() {
    let mut form = Form::new();
    form.put(["a", "b"]);
    let first = form.graph();
    assert_eq!(form.draft.editor().undo_depth(), 1);
    assert_eq!(form.result(), ["invoice", "first", "second", "difference"]);
    let editor = form.draft.editor();
    assert!(editor
        .prior_tables(&form.slot())
        .unwrap()
        .contains(&&id("out")));
    for source in ["a", "b"] {
        assert_eq!(
            editor.document().input_used_by(&id(source)).unwrap(),
            [&id("check")]
        );
    }
    let Node::Action {
        action: Action::Catalog(node),
        ..
    } = &editor.document().body()[0]
    else {
        panic!()
    };
    assert_eq!(keeps_names(node), Some(true));
    assert_eq!(saved_compare(node).unwrap().values[0].label, "amount");
    let bytes = form.draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(open) = decode_for_run(&bytes).unwrap() else {
        panic!()
    };
    let mut draft = Box::new(open);
    let session = Rc::new(());
    let columns = draft.recall_saved_columns(&session).unwrap();
    let reopened = Form {
        draft,
        session,
        columns,
    };
    assert_eq!(reopened.result(), form.result());
    assert_eq!(reopened.draft.to_bytes().unwrap(), bytes);
    form.put(["b", "a"]);
    let second = form.graph();
    assert_eq!(second[0]["inputs"]["left"]["id"], "b");
    form.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(form.graph(), first);
    form.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(form.graph(), json!([]));
    form.draft.redo().unwrap();
    form.draft.redo().unwrap();
    assert_eq!(form.graph(), second);
    form.draft
        .dispatch(Command::RenameVariable {
            workflow: id("flow"),
            revision: form.slot().revision,
            variable: id("a"),
            name: "Invoices".into(),
        })
        .unwrap();
    assert_eq!(form.graph(), second);
}

#[test]
fn stale_lease_never_applies() {
    let mut form = Form::new();
    let (visit, lease, request) = form.stage(["a", "b"]);
    let target = request.target.clone();
    let staged = form
        .columns
        .stage_compare(&form.draft, &form.session, &visit, &lease, request)
        .unwrap();
    let doc = form.draft.editor().document();
    let old = form
        .columns
        .describe_schema(doc, &form.session, &id("a"))
        .unwrap();
    let change = SchemaChange::Replace {
        expected: old.revision().clone(),
        columns: vec![ColumnChange::New(old.columns()[0].spec().clone())],
    };
    form.columns
        .change_described_schema(doc, &form.session, &id("a"), change)
        .unwrap();
    assert!(form
        .columns
        .apply_compare(
            &mut form.draft,
            &form.session,
            &visit,
            &lease,
            &target,
            staged
        )
        .is_err());
    assert_eq!(form.draft.editor().undo_depth(), 0);
}

#[test]
fn options_are_closed_and_names_unique() {
    let mut form = Form::new();
    form.put(["a", "b"]);
    let wire: Value = serde_json::from_slice(&form.draft.to_bytes().unwrap()).unwrap();
    let reject = |change: &dyn Fn(&mut Value)| {
        let mut copy = wire.clone();
        change(&mut copy["body"][0]["inputs"]["options"]["value"]["value"]);
        assert!(!matches!(
            decode_for_run(&serde_json::to_vec(&copy).unwrap()),
            Ok(OpenedWorkflow::Editable(_))
        ));
    };
    reject(&|o| o["extra"] = json!(true));
    reject(&|o| o["status"]["extra"] = json!(true));
    reject(&|o| o["values"][0]["extra"] = json!(true));
    reject(&|o| o["pairs"][0]["compare"]["extra"] = json!(true));
    reject(&|o| o["rows"] = json!("matching"));
    reject(&|o| o["status"]["same"] = json!("A"));
    reject(&|o| o["status"]["name"] = json!("invoice"));
    reject(&|o| o["values"][0]["left_name"] = json!("second"));
    reject(&|o| o["values"][0]["label"] = json!(" "));
    // A difference must not read like another state or another value.
    for state in ["A", "B", "same"] {
        reject(&|o| o["values"][0]["label"] = json!(state));
    }
    reject(&|o| {
        let mut second = o["values"][0].clone();
        second["left_name"] = json!("third");
        second["right_name"] = json!("fourth");
        o["values"].as_array_mut().unwrap().push(second);
    });
    // A row can differ in several values. Their labels must not read together
    // like one label, like other labels or like another state.
    let labelled = |labels: &[&str], same: &str| {
        let mut copy = wire.clone();
        let options = &mut copy["body"][0]["inputs"]["options"]["value"]["value"];
        let value = options["values"][0].clone();
        options["status"]["same"] = json!(same);
        options["values"] = labels
            .iter()
            .enumerate()
            .map(|(at, label)| {
                let mut value = value.clone();
                value["label"] = json!(label);
                value["left_name"] = json!(format!("first {at}"));
                value["right_name"] = json!(format!("second {at}"));
                value
            })
            .collect();
        matches!(
            decode_for_run(&serde_json::to_vec(&copy).unwrap()),
            Ok(OpenedWorkflow::Editable(_))
        )
    };
    assert!(labelled(&["Amount", "Date"], "same"));
    assert!(labelled(
        &["Amount, VND", "Fee, VND", "Date"],
        "same, exactly"
    ));
    // "Amount, VND" can only come from these two in their own order.
    assert!(labelled(&["VND", "Amount", "Amount, VND"], "same"));
    assert!(!labelled(&["Amount", "VND", "Amount, VND"], "same"));
    assert!(!labelled(&["Amount, VND", "Amount", "VND"], "same"));
    assert!(!labelled(&["Amount", "Date"], "Amount, Date"));
    assert!(!labelled(&["a", "b, c", "a, b", "c"], "same"));
    reject(&|o| o["values"][0]["right"]["table_id"] = json!("a"));
    reject(&|o| o["pairs"] = json!([]));
    reject(&|o| o["values"] = json!(vec![o["values"][0].clone(); 17]));
}

#[test]
fn a_key_without_a_saved_name_lends_its_limits_to_no_other_name() {
    let key = "k".repeat(MAX_SAVED_NAME_BYTES + 1);
    let compare = Form::with_key(&key).stage(["a", "b"]).2.compare;
    assert_eq!(compare.pairs[0].left.saved_name(), None);
    assert!(compare.check().is_ok());
    let invalid_name = Err(TypedJoinError {
        issue: TypedJoinIssue::Shape,
        at: Some(0),
    });
    let long = "n".repeat(129);
    let mut value = compare.clone();
    value.values[0].left_name = long.clone();
    assert_eq!(value.check(), invalid_name);
    let mut status = compare;
    status.values.clear();
    assert!(status.check().is_ok());
    status.status.name = long;
    assert_eq!(status.check(), invalid_name);
}

#[test]
fn redo_restores_the_new_local_and_only_the_recorded_comparison() {
    let mut form = Form::new();
    let (visit, lease, mut request) = form.stage(["a", "b"]);
    let target = request.target.clone();
    request.destination = id("differences");
    request.declare.push(Variable {
        id: id("differences"),
        name: "Differences".into(),
        scope: Scope::Local,
        ty: Scalar::DataTable,
    });
    let staged = form
        .columns
        .stage_compare(&form.draft, &form.session, &visit, &lease, request)
        .unwrap();
    form.columns
        .apply_compare(
            &mut form.draft,
            &form.session,
            &visit,
            &lease,
            &target,
            staged,
        )
        .unwrap();
    let graph = form.graph();
    let declared = |draft: &WorkflowDraft| {
        draft
            .editor()
            .document()
            .variables()
            .iter()
            .any(|var| var.id == id("differences"))
    };
    assert!(declared(&form.draft));
    form.draft.dispatch(Command::Undo).unwrap();
    assert!(!declared(&form.draft));
    form.draft.redo().unwrap();
    assert!(declared(&form.draft));
    assert_eq!(form.graph(), graph);
    form.draft.dispatch(Command::Undo).unwrap();
    form.draft
        .dispatch(Command::RenameVariable {
            workflow: id("flow"),
            revision: form.slot().revision,
            variable: id("a"),
            name: "Invoices".into(),
        })
        .unwrap();
    assert!(!form.draft.can_redo());
}

#[test]
fn only_its_own_form_adds_a_step_on_tables() {
    let mut form = Form::new();
    form.put(["a", "b"]);
    let document = form.draft.editor().document();
    let Node::Action { action, .. } = &document.body()[0] else {
        panic!("the comparison is there");
    };
    let (action, revision) = (action.clone(), document.revision());
    let slot = form.slot();
    assert_eq!(slot.revision, revision);
    let before = form.graph();
    let new = Variable {
        id: id("another"),
        name: "Another".into(),
        ty: Scalar::DataTable,
        scope: Scope::Local,
    };
    for variables in [vec![], vec![new]] {
        let copy = Command::InsertActionWithLocals {
            slot: slot.clone(),
            node_id: id("copy"),
            action: action.clone(),
            variables,
        };
        let refused = form.draft.dispatch(copy);
        assert_eq!(refused, Err(EditError::InvalidBinding));
        assert_eq!(form.graph(), before);
    }
}
