//! Sort and Filter version 2 through the live columns: one edit, one Undo, and
//! nothing changes when it is refused. All data is synthetic.
use lensweft_editor::{
    workflow::{
        column_identity::{
            authoring_provider::{
                ColumnSpec, GroupingStage, GroupingTargets, MetadataError, NativeGroupingOperation,
                NativeSortSchemaAttachment, SavedTableTarget, TypedTableApplyIssue,
                TypedTableStage, TypedTableTarget,
            },
            saved::{decode_for_run, keeps_names, open_for_authoring},
            ColumnRef, SortDirection,
        },
        decode,
        group_join::group::{build_group_literals, group_v1_fields},
        predicate::PredicateOperator,
        sort_binding::saved_sort_keys,
        typed_table::*,
        OpenedWorkflow, WorkflowDraft,
    },
    Action, CatalogAction, Command, EditorSession, Id, InsertionSlot, Node, Scalar, Scope,
    Variable, WorkflowDocument,
};
use serde_json::{json, Value};
use std::rc::Rc;

/// Saved by the version of 2026-12-24 with a Sort and a Filter of version 1.
const OLD_FILE: &[u8] = include_bytes!("fixtures/tables-v1.lwflow");

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

struct Form {
    /// In a box: the live columns belong to a draft that stays in its place.
    draft: Box<WorkflowDraft>,
    session: Rc<()>,
    columns: NativeSortSchemaAttachment,
}

impl Form {
    fn new() -> Self {
        let variables = [
            ("rows", Scalar::DataTable, Scope::Input),
            ("sorted", Scalar::DataTable, Scope::Local),
            ("counted", Scalar::DataTable, Scope::Local),
            ("kept", Scalar::DataTable, Scope::Output),
            ("most", Scalar::Integer, Scope::Input),
            ("name", Scalar::Text, Scope::Input),
            ("later", Scalar::Integer, Scope::Local),
        ]
        .map(|(name, ty, scope)| Variable {
            id: id(name),
            name: name.into(),
            ty,
            scope,
        });
        let document =
            WorkflowDocument::with_variables(id("flow"), 0, vec![], variables.into()).unwrap();
        let mut draft = Box::new(WorkflowDraft::new("Typed", EditorSession::new(document)));
        let session = Rc::new(());
        let columns = vec![text_column("Amount"), text_column("Due")];
        let request = draft
            .stage_native_sort_define(&session, &id("rows"), columns)
            .unwrap();
        let columns = draft.apply_native_sort_define(&session, request).unwrap().0;
        Self {
            draft,
            session,
            columns,
        }
    }

    /// Count the rows of each amount: "counted" has Amount and a whole number.
    fn group(&mut self) {
        let TypedTableTarget::Insert { slot, node_id } = self.end() else {
            unreachable!()
        };
        let (columns, session) = (&mut self.columns, &self.session);
        let (rows, counted) = (id("rows"), id("counted"));
        let operation = NativeGroupingOperation::Group;
        let visit = columns
            .begin_grouping_visit(&self.draft, session, operation, &rows)
            .unwrap();
        let lease = columns
            .grouping_lease(&self.draft, session, &visit)
            .unwrap();
        let built = {
            let schema = columns
                .grouping_schema(&self.draft, session, &visit, &lease)
                .unwrap();
            let choices = schema.text_column_choices().unwrap();
            build_group_literals(
                self.draft.editor().document(),
                group_v1_fields().unwrap(),
                &rows,
                &counted,
                &schema,
                &[&choices[0]],
                "Count",
            )
            .unwrap()
        };
        let request = GroupingStage {
            slot: slot.clone(),
            node_id,
            targets: GroupingTargets::Group {
                fields: group_v1_fields().unwrap(),
                destination: &counted,
                keys: built.keys(),
                aggregations: built.aggregations(),
            },
        };
        let staged = columns
            .stage_grouping(&self.draft, session, &visit, &lease, request)
            .unwrap();
        columns
            .apply_grouping(&mut self.draft, session, &visit, &lease, &slot, staged)
            .unwrap();
    }

    /// The live columns of a table that a typed comparison can read.
    fn choices(&mut self, table: &str) -> Vec<ColumnRef> {
        let (columns, session) = (&mut self.columns, &self.session);
        let visit = columns
            .begin_typed_table_visit(&self.draft, session, &id(table))
            .unwrap();
        let lease = columns
            .typed_table_lease(&self.draft, session, &visit)
            .unwrap();
        let schema = columns
            .typed_table_schema(&self.draft, session, &visit, &lease)
            .unwrap();
        let choices = schema.typed_column_choices().unwrap();
        choices.iter().map(|c| c.reference().clone()).collect()
    }

    fn end(&self) -> TypedTableTarget {
        let document = self.draft.editor().document();
        TypedTableTarget::Insert {
            slot: InsertionSlot {
                workflow: document.id().clone(),
                revision: document.revision(),
                scope: vec![],
                left: document.body().last().map(|node| node.id().clone()),
                right: None,
            },
            node_id: id(&format!("step{}", document.body().len())),
        }
    }

    fn saved(&self, node: &str) -> TypedTableTarget {
        let document = self.draft.editor().document();
        TypedTableTarget::Saved(SavedTableTarget {
            workflow: document.id().clone(),
            revision: document.revision(),
            node_id: id(node),
        })
    }

    fn put(
        &mut self,
        source: &str,
        target: TypedTableTarget,
        destination: &str,
        config: TypedTableConfig,
    ) -> Result<(), TypedTableApplyIssue> {
        let (columns, session) = (&mut self.columns, &self.session);
        let visit = columns
            .begin_typed_table_visit(&self.draft, session, &id(source))
            .unwrap();
        let lease = columns
            .typed_table_lease(&self.draft, session, &visit)
            .unwrap();
        let request = TypedTableStage {
            target: target.clone(),
            destination: id(destination),
            config,
        };
        let staged = columns.stage_typed_table(&self.draft, session, &visit, &lease, request)?;
        columns.apply_typed_table(&mut self.draft, session, &visit, &lease, &target, staged)
    }

    fn bytes(&self) -> Vec<u8> {
        self.draft.to_bytes().unwrap()
    }

    fn step(&self, index: usize) -> &CatalogAction {
        let Node::Action {
            action: Action::Catalog(action),
            ..
        } = &self.draft.editor().document().body()[index]
        else {
            panic!("a table step")
        };
        action
    }
}

fn text_column(caption: &str) -> ColumnSpec {
    ColumnSpec {
        caption: caption.into(),
        kind: Scalar::Text,
        nullable: false,
        available: true,
    }
}

fn plain() -> CellCompare {
    CellCompare::Number(NumberFormat::PLAIN)
}

fn by(column: &ColumnRef, compare: CellCompare) -> TypedTableConfig {
    TypedTableConfig::Sort(vec![TypedSortKey {
        column: column.clone(),
        direction: SortDirection::Desc,
        compare,
    }])
}

fn at_most(column: &ColumnRef, value: RuleValue) -> TypedTableConfig {
    TypedTableConfig::Filter(TypedCondition {
        rule_match: RuleMatch::All,
        rows: MatchingRows::Keep,
        rules: vec![TypedRule {
            column: column.clone(),
            compare: plain(),
            operator: RuleOperator::AtMost,
            values: vec![value],
        }],
    })
}

fn graph(bytes: &[u8]) -> Value {
    let mut workflow: Value = serde_json::from_slice(bytes).unwrap();
    workflow.as_object_mut().unwrap().remove("revision");
    workflow
}

#[test]
fn a_sort_and_a_filter_on_its_result_are_one_edit_each_and_reopen_exactly() {
    let mut form = Form::new();
    let empty = form.bytes();
    let amount = form.choices("rows")[0].clone();
    form.put("rows", form.end(), "sorted", by(&amount, plain()))
        .unwrap();
    assert_eq!(form.draft.editor().undo_depth(), 1);
    let one = form.bytes();

    // The result has the columns of its source, so the next step can use them.
    let amount = form.choices("sorted")[0].clone();
    let config = at_most(&amount, RuleValue::Variable(id("most")));
    form.put("sorted", form.end(), "kept", config.clone())
        .unwrap();
    assert_eq!(form.draft.editor().undo_depth(), 2);
    let two = form.bytes();
    assert_eq!(saved_typed_table(form.step(1)), Some(config));
    assert_eq!(
        form.step(1).rule_variables(),
        [(id("most"), Scalar::Integer)]
    );
    assert_eq!(keeps_names(form.step(0)), Some(true));
    let wire: Value = serde_json::from_slice(&two).unwrap();
    assert_eq!(wire["body"][0]["version"], 2);
    let rule = &wire["body"][1]["inputs"]["condition"]["value"]["value"]["rules"][0];
    assert_eq!(
        rule["compare"],
        json!({"kind":"number","decimal":".","group":""})
    );
    assert_eq!(rule["values"], json!([{"kind":"variable","id":"most"}]));

    // A plain Open keeps the file as it is and cannot change it.
    let OpenedWorkflow::ReadOnly(cold) = decode(&two).unwrap() else {
        panic!("only a table form opens a typed step")
    };
    assert_eq!(cold.original_bytes(), two);
    let OpenedWorkflow::Editable(open) = decode_for_run(&two).unwrap() else {
        panic!("a typed step reopens")
    };
    assert_eq!(open.to_bytes().unwrap(), two);

    form.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(graph(&form.bytes()), graph(&one));
    form.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(graph(&form.bytes()), graph(&empty));
    // As for every table step, the proof of the live columns ended with the
    // edit: there is no Redo.
    assert!(!form.draft.can_redo());
}

#[test]
fn a_refused_edit_changes_nothing() {
    let mut form = Form::new();
    form.group();
    let amount = &form.choices("rows")[0];
    let [_, count] = &form.choices("counted")[..] else {
        panic!("the amount and the count")
    };
    // The same place, but in a table that was defined apart.
    let foreign = Form::new().choices("rows")[0].clone();
    let before = form.bytes();
    let text = CellCompare::Text { ignore_case: false };
    let literal = |text: &str| RuleValue::Literal(text.into());
    for (source, destination, config, issue) in [
        (
            "rows",
            "rows",
            by(amount, plain()),
            Some(TypedTableIssue::Destination),
        ),
        (
            "rows",
            "most",
            by(amount, plain()),
            Some(TypedTableIssue::Destination),
        ),
        ("counted", "sorted", by(count, text), None),
        (
            "rows",
            "sorted",
            at_most(amount, literal("n/a")),
            Some(TypedTableIssue::Value),
        ),
        (
            "rows",
            "sorted",
            at_most(amount, RuleValue::Variable(id("name"))),
            Some(TypedTableIssue::Variable),
        ),
        (
            "rows",
            "sorted",
            at_most(amount, RuleValue::Variable(id("none"))),
            Some(TypedTableIssue::Variable),
        ),
    ] {
        let end = form.end();
        match form.put(source, end, destination, config).unwrap_err() {
            TypedTableApplyIssue::Config(error) => {
                assert!(issue.is_none_or(|issue| error.issue == issue), "{error:?}");
            }
            error => panic!("{error:?}"),
        }
    }
    // A Local that no earlier step has written.
    let end = form.end();
    let unwritten = at_most(amount, RuleValue::Variable(id("later")));
    assert!(matches!(
        form.put("rows", end, "sorted", unwritten),
        Err(TypedTableApplyIssue::Edit(_))
    ));
    for column in [&foreign, count] {
        let end = form.end();
        assert!(form
            .put("rows", end, "sorted", by(column, plain()))
            .is_err());
    }
    assert_eq!(form.bytes(), before);
    assert_eq!(form.draft.editor().undo_depth(), 1);
    // The count itself is a number for a typed step.
    let end = form.end();
    form.put("counted", end, "sorted", by(count, plain()))
        .unwrap();
    assert_eq!(form.draft.editor().undo_depth(), 2);

    // A stage of a form that was closed since.
    let (columns, session) = (&mut form.columns, &form.session);
    let visit = columns
        .begin_typed_table_visit(&form.draft, session, &id("rows"))
        .unwrap();
    let lease = columns
        .typed_table_lease(&form.draft, session, &visit)
        .unwrap();
    assert!(columns.revoke_typed_table_visit(&visit));
    assert!(matches!(
        columns.typed_table_schema(&form.draft, session, &visit, &lease),
        Err(MetadataError::ForeignSession)
    ));
}

/// Steps of version 1 stay version 1 until the user changes them.
#[test]
fn a_file_of_an_earlier_version_opens_unchanged_and_one_edit_makes_it_typed() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("old.lwflow");
    std::fs::write(&path, OLD_FILE).unwrap();
    let OpenedWorkflow::Editable(draft) = open_for_authoring(&path).unwrap() else {
        panic!("a file with version 1 table steps opens")
    };
    let mut draft = Box::new(draft);
    assert_eq!(draft.to_bytes().unwrap(), OLD_FILE);
    let steps: Vec<CatalogAction> = {
        let body = draft.editor().document().body().iter();
        body.map(|node| match node {
            Node::Action {
                action: Action::Catalog(action),
                ..
            } => action.as_ref().clone(),
            _ => panic!("a table step"),
        })
        .collect()
    };
    let names = |columns: Vec<&ColumnRef>| -> Vec<String> {
        columns
            .iter()
            .map(|c| c.saved_name().unwrap().to_owned())
            .collect()
    };
    let keys = saved_sort_keys(&steps[0]).unwrap();
    assert_eq!(
        names(keys.iter().map(|k| &k.column).collect()),
        ["Số lượng", "Ngày"]
    );
    let condition = match steps[1].bindings().inputs.get("condition") {
        Some(lensweft_editor::Input::Json(condition)) => condition,
        _ => panic!("a condition"),
    };
    let rules =
        lensweft_editor::workflow::predicate::saved_predicate_rules(condition, &id("orders"))
            .unwrap();
    assert_eq!(
        (rules[0].1, rules[0].2.as_str()),
        (PredicateOperator::Eq, "100")
    );
    assert!(steps.iter().all(|step| saved_typed_table(step).is_none()));
    assert!(steps.iter().all(|step| step.rule_variables().is_empty()));

    let session = Rc::new(());
    let request = draft
        .stage_native_sort_define(
            &session,
            &id("orders"),
            vec![text_column("Số lượng"), text_column("Ngày")],
        )
        .unwrap();
    let columns = draft.apply_native_sort_define(&session, request).unwrap().0;
    let mut form = Form {
        draft,
        session,
        columns,
    };
    let amount = form.choices("orders")[0].clone();
    let config = by(&amount, plain());
    // The step at this place must be of the same kind.
    let other = form.saved("two");
    assert_eq!(
        form.put("orders", other, "first", config.clone()),
        Err(TypedTableApplyIssue::TargetChanged)
    );
    let target = form.saved("one");
    form.put("orders", target.clone(), "first", config.clone())
        .unwrap();
    assert_eq!(form.draft.editor().undo_depth(), 1);
    assert_eq!(saved_typed_table(form.step(0)), Some(config.clone()));
    let changed = graph(&form.bytes());
    assert_eq!(changed["body"][0]["version"], 2);
    assert_eq!(changed["body"][1], graph(OLD_FILE)["body"][1]);
    // The same settings again are no edit, and an old target is refused.
    let same = form.saved("one");
    form.put("orders", same, "first", config.clone()).unwrap();
    assert_eq!(form.draft.editor().undo_depth(), 1);
    assert!(form.put("orders", target, "first", config).is_err());
    form.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(graph(&form.bytes()), graph(OLD_FILE));
}
