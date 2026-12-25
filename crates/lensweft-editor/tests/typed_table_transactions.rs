//! Sort and Filter version 2 through the live columns: one edit, one Undo, and
//! nothing changes when it is refused. All data is synthetic.
use lensweft_editor::{
    workflow::{
        column_identity::{
            authoring_provider::{
                ColumnSpec, GroupingStage, GroupingTargets, MetadataError, NativeGroupingOperation,
                NativeSortSchemaAttachment, RowColumn, RowLoopIssue, RowLoopStage, RowLoopTarget,
                SavedTableTarget, TypedTableApplyIssue, TypedTableStage, TypedTableTarget,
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
    Action, CatalogAction, Command, EditorSession, Id, Input, InsertionSlot, Node, Scalar, Scope,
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
            ("found", Scalar::Text, Scope::Local),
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
        self.put_new(source, target, destination, vec![], config)
    }

    fn put_new(
        &mut self,
        source: &str,
        target: TypedTableTarget,
        destination: &str,
        declare: Vec<Variable>,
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
            declare,
            config,
        };
        let staged = columns.stage_typed_table(&self.draft, session, &visit, &lease, request)?;
        // The preview reads what the edit is going to save, and changes nothing.
        let before = self.draft.to_bytes().unwrap();
        let wire = columns.typed_table_wire(&self.draft, session, &visit, &lease, &staged)?;
        assert_eq!(self.draft.to_bytes().unwrap(), before);
        columns.apply_typed_table(&mut self.draft, session, &visit, &lease, &target, staged)?;
        assert_eq!(self.draft.to_bytes().unwrap(), wire.bytes);
        assert_eq!(self.draft.editor().document().revision(), wire.revision);
        Ok(())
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

fn new_table(name: &str) -> Variable {
    Variable {
        id: id(name),
        name: name.into(),
        ty: Scalar::DataTable,
        scope: Scope::Local,
    }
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

/// A saved step can read another table, if that one is written before it.
#[test]
fn a_saved_step_takes_another_table_that_is_there_before_it() {
    let mut form = Form::new();
    let amount = form.choices("rows")[0].clone();
    let end = form.end();
    form.put("rows", end, "sorted", by(&amount, plain()))
        .unwrap();
    form.group();
    let sorted = form.choices("sorted")[0].clone();
    let end = form.end();
    let few = RuleValue::Literal("9".into());
    form.put("sorted", end, "kept", at_most(&sorted, few.clone()))
        .unwrap();

    // Not the table that it fills itself, also when an earlier step filled it.
    let before = form.bytes();
    let sorted = form.choices("sorted")[0].clone();
    let saved = form.saved("step2");
    assert!(form
        .put("sorted", saved, "sorted", at_most(&sorted, few.clone()))
        .is_err());
    assert_eq!(form.bytes(), before);

    // The first step runs before anything wrote these.
    for table in ["counted", "kept"] {
        let column = form.choices(table)[0].clone();
        let first = form.saved("step0");
        assert_eq!(
            form.put(table, first, "sorted", by(&column, plain())),
            Err(TypedTableApplyIssue::TargetChanged),
            "{table}"
        );
    }
    assert_eq!(form.bytes(), before);

    // From the sorted rows to the counted ones, and back with one Undo.
    let before = form.bytes();
    let counted = form.choices("counted")[0].clone();
    let saved = form.saved("step2");
    form.put("counted", saved, "kept", at_most(&counted, few))
        .unwrap();
    assert_eq!(
        form.step(2).bindings().inputs["table"],
        Input::Variable(id("counted"))
    );
    form.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(graph(&form.bytes())["body"], graph(&before)["body"]);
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

fn worked_out(
    name: &str,
    work: Work,
    column: &ColumnRef,
    compare: CellCompare,
) -> NamedCalculation {
    NamedCalculation {
        name: name.into(),
        calculation: Calculation::Of {
            column: column.clone(),
            work,
            compare,
        },
    }
}

fn count_rows(name: &str) -> NamedCalculation {
    NamedCalculation {
        name: name.into(),
        calculation: Calculation::CountRows,
    }
}

fn by_key(column: &ColumnRef, calculations: Vec<NamedCalculation>) -> TypedGroup {
    TypedGroup {
        keys: vec![GroupKey {
            column: column.clone(),
            ignore_case: true,
            ignore_spaces: true,
        }],
        empty: EmptyKeys::Share,
        unfit: UnfitCells::Refuse,
        calculations,
    }
}

#[test]
fn a_group_is_one_edit_and_its_new_columns_can_be_used() {
    let mut form = Form::new();
    let choices = form.choices("rows");
    let (amount, due) = (&choices[0], &choices[1]);
    let config = TypedTableConfig::Group(by_key(
        due,
        vec![
            count_rows("Orders"),
            worked_out("Total", Work::Total, amount, plain()),
            worked_out("Mean", Work::Average { decimals: 2 }, amount, plain()),
        ],
    ));
    form.put("rows", form.end(), "sorted", config.clone())
        .unwrap();
    assert_eq!(form.draft.editor().undo_depth(), 1);
    assert_eq!(saved_typed_table(form.step(0)), Some(config));
    assert_eq!(keeps_names(form.step(0)), Some(true));
    let one = form.bytes();
    let wire: Value = serde_json::from_slice(&one).unwrap();
    let options = &wire["body"][0]["inputs"]["options"]["value"]["value"];
    assert_eq!(
        options["calculations"][0],
        json!({"name":"Orders","work":"count_rows"})
    );
    assert_eq!(options["calculations"][2]["decimals"], "2");

    // The key and the three new columns, each a number for the next step.
    let columns = form.choices("sorted");
    assert_eq!(columns.len(), 4);
    for (at, column) in columns.iter().enumerate().skip(1) {
        let to = if at == 3 { "kept" } else { "counted" };
        let end = form.end();
        form.put("sorted", end, to, by(column, plain())).unwrap();
    }
    let all = form.bytes();
    let OpenedWorkflow::Editable(open) = decode_for_run(&all).unwrap() else {
        panic!("a typed group reopens")
    };
    assert_eq!(open.to_bytes().unwrap(), all);
    for _ in 0..3 {
        form.draft.dispatch(Command::Undo).unwrap();
    }
    assert_eq!(graph(&form.bytes()), graph(&one));
}

/// A saved count of version 1 becomes a group of version 2 in its place.
#[test]
fn a_saved_group_is_changed_in_its_place() {
    let mut form = Form::new();
    form.group();
    let before = form.bytes();
    assert_eq!(graph(&before)["body"][0]["version"], 1);
    let amount = form.choices("rows")[0].clone();
    let config = TypedTableConfig::Group(by_key(&amount, vec![count_rows("Count")]));
    let target = form.saved("step0");
    form.put("rows", target, "counted", config.clone()).unwrap();
    assert_eq!(graph(&form.bytes())["body"][0]["version"], 2);
    assert_eq!(saved_typed_table(form.step(0)), Some(config.clone()));
    // Another kind of step does not take its place.
    let target = form.saved("step0");
    assert_eq!(
        form.put("rows", target, "counted", by(&amount, plain())),
        Err(TypedTableApplyIssue::TargetChanged)
    );
    form.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(graph(&form.bytes()), graph(&before));
}

#[test]
fn a_refused_group_names_the_place_and_changes_nothing() {
    use TypedTableIssue as E;

    let mut form = Form::new();
    let choices = form.choices("rows");
    let (amount, due) = (&choices[0], &choices[1]);
    let before = form.bytes();
    let exact = CellCompare::Text { ignore_case: false };
    let comma = NumberFormat::new(Separator::Comma, None).unwrap();
    let date = CellCompare::Date(DatePattern::new("yyyy-MM-dd").unwrap());
    let total = |name| worked_out(name, Work::Total, amount, plain());
    let mut twice = by_key(due, vec![total("Total")]);
    twice.keys.push(twice.keys[0].clone());
    let cases = [
        (by_key(due, vec![]), E::Count, None),
        (by_key(due, vec![total("x"); 33]), E::Count, None),
        (twice, E::DuplicateKey, Some(1)),
        (by_key(due, vec![total(" ")]), E::Name, Some(1)),
        (by_key(due, vec![total("a\nb")]), E::Name, Some(1)),
        (
            by_key(due, vec![count_rows("Total"), total("Total")]),
            E::SameName,
            Some(2),
        ),
        // The name of the key.
        (
            by_key(due, vec![count_rows("Orders"), total("Due")]),
            E::SameName,
            Some(2),
        ),
        (
            by_key(due, vec![worked_out("x", Work::Total, amount, date)]),
            E::Operator,
            Some(1),
        ),
        (
            by_key(due, vec![worked_out("x", Work::Largest, amount, exact)]),
            E::Operator,
            Some(1),
        ),
        (
            by_key(
                due,
                vec![worked_out(
                    "x",
                    Work::Average { decimals: 11 },
                    amount,
                    plain(),
                )],
            ),
            E::Operator,
            Some(1),
        ),
        // One column has one meaning in a step.
        (
            by_key(
                due,
                vec![
                    total("Total"),
                    worked_out("Filled", Work::CountFilled, amount, exact),
                    worked_out("Most", Work::Largest, amount, CellCompare::Number(comma)),
                ],
            ),
            E::OtherReading,
            Some(3),
        ),
    ];
    for (group, issue, at) in cases {
        let end = form.end();
        let refused = form.put("rows", end, "sorted", TypedTableConfig::Group(group));
        let error = TypedTableError { issue, at };
        assert_eq!(refused, Err(TypedTableApplyIssue::Config(error)));
    }
    assert_eq!(form.bytes(), before);
    // Without a key all rows are one group.
    let mut all = by_key(due, vec![count_rows("Orders"), total("Total")]);
    all.keys.clear();
    let end = form.end();
    form.put("rows", end, "sorted", TypedTableConfig::Group(all))
        .unwrap();
    assert_eq!(form.choices("sorted").len(), 2);
    // Counting them needs no column at all.
    let mut count = by_key(due, vec![count_rows("Orders")]);
    count.keys.clear();
    let end = form.end();
    form.put("sorted", end, "counted", TypedTableConfig::Group(count))
        .unwrap();
    assert_eq!(form.choices("counted").len(), 1);
    // Every place for a calculation can be used beside a key.
    let total = |n| worked_out(&format!("Total {n}"), Work::Total, amount, plain());
    let full = by_key(due, (0..32).map(total).collect());
    let end = form.end();
    form.put("rows", end, "kept", TypedTableConfig::Group(full))
        .unwrap();
    assert_eq!(form.choices("kept").len(), 33);
    assert_eq!(keeps_names(form.step(1)), Some(true));

    // Nothing is guessed from a file with an unknown or a half setting.
    let wire: Value = serde_json::from_slice(&form.bytes()).unwrap();
    let understood = |change: &dyn Fn(&mut Value)| {
        let mut wire = wire.clone();
        change(&mut wire["body"][0]["inputs"]["options"]["value"]["value"]);
        let opened = decode_for_run(&serde_json::to_vec(&wire).unwrap());
        matches!(opened, Ok(OpenedWorkflow::Editable(_)))
    };
    assert!(understood(&|_| {}));
    assert!(understood(&|options| options["unfit"] = json!("pass_over")));
    let changes: [&dyn Fn(&mut Value); 8] = [
        &|options| options["unfit"] = json!("ignore"),
        &|options| options["empty"] = json!(false),
        &|options| options["more"] = json!(1),
        &|options| options["keys"] = json!([1]),
        &|options| options["calculations"] = json!([]),
        &|options| options["calculations"][0]["column"] = json!(null),
        &|options| options["calculations"][1]["work"] = json!("median"),
        &|options| options["calculations"][1]["work"] = json!("average"),
    ];
    for (at, change) in changes.into_iter().enumerate() {
        assert!(!understood(change), "{at}");
    }
}

fn as_it_is(name: Option<&str>, column: &ColumnRef) -> ListedColumn {
    ListedColumn {
        name: name.map(str::to_owned),
        value: ColumnValue::Cell(column.clone()),
    }
}

fn joined(name: &str, parts: Vec<TextPart>) -> ListedColumn {
    ListedColumn {
        name: Some(name.into()),
        value: ColumnValue::Text(parts),
    }
}

fn calculated(name: &str, left: Operand, operator: Operator, right: Operand) -> ListedColumn {
    ListedColumn {
        name: Some(name.into()),
        value: ColumnValue::Calculation(RowCalculation {
            left,
            operator,
            right,
            decimals: Some(2),
        }),
    }
}

fn number_in(column: &ColumnRef) -> Operand {
    Operand::Cell {
        column: column.clone(),
        format: NumberFormat::PLAIN,
    }
}

fn typed_number(text: &str) -> Operand {
    Operand::Given(RuleValue::Literal(text.into()))
}

fn list(others: OtherColumns, columns: Vec<ListedColumn>) -> TypedTableConfig {
    TypedTableConfig::Columns(ColumnList {
        others,
        unfit: UnfitResult::Refuse,
        columns,
    })
}

#[test]
fn a_list_of_columns_is_one_edit_and_its_result_can_be_used() {
    let mut form = Form::new();
    let choices = form.choices("rows");
    let (amount, due) = (&choices[0], &choices[1]);
    let most = Operand::Given(RuleValue::Variable(id("most")));
    let columns = vec![
        as_it_is(Some("Day"), due),
        joined(
            "Label",
            vec![
                TextPart::Cell(due.clone()),
                TextPart::Given(RuleValue::Literal(": ".into())),
                TextPart::Given(RuleValue::Variable(id("name"))),
            ],
        ),
        calculated("Tax", number_in(amount), Operator::Multiply, most),
        as_it_is(None, amount),
    ];
    let config = list(OtherColumns::LeaveOut, columns.clone());
    form.put("rows", form.end(), "sorted", config.clone())
        .unwrap();
    assert_eq!(form.draft.editor().undo_depth(), 1);
    assert_eq!(saved_typed_table(form.step(0)), Some(config));
    assert_eq!(keeps_names(form.step(0)), Some(true));
    assert_eq!(
        form.step(0).rule_variables(),
        [(id("name"), Scalar::Text), (id("most"), Scalar::Integer)]
    );
    let one = form.bytes();
    let wire: Value = serde_json::from_slice(&one).unwrap();
    assert_eq!(wire["body"][0]["action"], "data.map_columns");
    assert_eq!(wire["body"][0]["version"], 2);

    // The next steps see the new columns under their new names.
    let captions = |form: &mut Form, table: &str| -> Vec<_> {
        let choices = form.choices(table);
        let all = form.columns.column_captions();
        let name = |column: &ColumnRef| all.iter().find(|(one, _)| one == column).unwrap();
        choices.iter().map(|one| name(one).1.clone()).collect()
    };
    let made = form.choices("sorted");
    assert_eq!(
        captions(&mut form, "sorted"),
        ["Day", "Label", "Tax", "Amount"]
    );
    form.put("sorted", form.end(), "counted", by(&made[2], plain()))
        .unwrap();
    // The other way, every column stays in its place.
    let keep = list(OtherColumns::Keep, columns);
    form.put("rows", form.end(), "kept", keep).unwrap();
    assert_eq!(form.choices("kept").len(), 4);
    assert_eq!(
        captions(&mut form, "kept"),
        ["Amount", "Day", "Label", "Tax"]
    );

    let all = form.bytes();
    let OpenedWorkflow::Editable(open) = decode_for_run(&all).unwrap() else {
        panic!("a list of columns reopens")
    };
    assert_eq!(open.to_bytes().unwrap(), all);
    for _ in 0..2 {
        form.draft.dispatch(Command::Undo).unwrap();
    }
    assert_eq!(graph(&form.bytes()), graph(&one));
}

#[test]
fn a_refused_list_of_columns_names_the_place_and_changes_nothing() {
    use TypedTableIssue as E;

    let mut form = Form::new();
    let before = form.bytes();
    let choices = form.choices("rows");
    let (amount, due) = (&choices[0], &choices[1]);
    let text = |given: &str| TextPart::Given(RuleValue::Literal(given.into()));
    let variable = |name| Operand::Given(RuleValue::Variable(id(name)));
    let times = |right| calculated("New", number_in(amount), Operator::Multiply, right);
    let by = |right| calculated("New", number_in(amount), Operator::Divide, right);
    let mut no_places = by(typed_number("2"));
    if let ColumnValue::Calculation(one) = &mut no_places.value {
        one.decimals = None;
    }
    let mut too_many = times(typed_number("2"));
    if let ColumnValue::Calculation(one) = &mut too_many.value {
        one.decimals = Some(MAX_CALCULATED_DECIMALS + 1);
    }
    let unnamed = ListedColumn {
        name: None,
        value: ColumnValue::Text(vec![text("x")]),
    };
    let only = |last: ListedColumn| list(OtherColumns::LeaveOut, vec![as_it_is(None, due), last]);
    let cases = [
        (list(OtherColumns::Keep, vec![]), E::Count, None),
        (only(unnamed), E::Name, Some(1)),
        (only(as_it_is(Some(""), amount)), E::Name, Some(1)),
        (only(joined("New", vec![])), E::ValueCount, Some(1)),
        (
            only(joined("New", vec![text("x"); MAX_TEXT_PARTS + 1])),
            E::ValueCount,
            Some(1),
        ),
        (only(as_it_is(None, due)), E::DuplicateKey, Some(1)),
        (only(as_it_is(Some("Due"), amount)), E::SameName, Some(1)),
        // The other column of the table stays and has this name.
        (
            list(OtherColumns::Keep, vec![joined("Due", vec![text("x")])]),
            E::SameName,
            Some(0),
        ),
        (
            list(
                OtherColumns::Keep,
                vec![as_it_is(Some("A"), due), as_it_is(Some("B"), due)],
            ),
            E::DuplicateKey,
            Some(1),
        ),
        (only(times(typed_number("1,5"))), E::Value, Some(1)),
        (only(by(typed_number("0.0"))), E::Value, Some(1)),
        (only(no_places), E::Operator, Some(1)),
        (only(too_many), E::Operator, Some(1)),
        // A calculation has a column.
        (
            only(calculated(
                "New",
                typed_number("1"),
                Operator::Add,
                typed_number("2"),
            )),
            E::Operator,
            Some(1),
        ),
    ];
    for (config, issue, at) in cases {
        let end = form.end();
        let refused = form.put("rows", end, "sorted", config);
        let error = TypedTableError { issue, at };
        assert_eq!(refused, Err(TypedTableApplyIssue::Config(error)));
    }
    // A variable must have a value there, and the right type.
    for name in ["later", "name"] {
        let end = form.end();
        let refused = form.put("rows", end, "sorted", only(times(variable(name))));
        assert!(refused.is_err(), "{name}");
    }
    assert_eq!(form.bytes(), before);

    // One column can be there twice under two names, or change its name with
    // another one.
    let end = form.end();
    form.put("rows", end, "sorted", only(as_it_is(Some("Again"), due)))
        .unwrap();
    let swap = vec![as_it_is(Some("Due"), amount), as_it_is(Some("Amount"), due)];
    let end = form.end();
    form.put("rows", end, "counted", list(OtherColumns::Keep, swap))
        .unwrap();

    // Nothing is guessed from a file with an unknown or a half setting.
    let end = form.end();
    form.put("rows", end, "kept", only(times(typed_number("2"))))
        .unwrap();
    let wire: Value = serde_json::from_slice(&form.bytes()).unwrap();
    let understood = |change: &dyn Fn(&mut Value)| {
        let mut wire = wire.clone();
        change(&mut wire["body"][2]["inputs"]["options"]["value"]["value"]);
        let opened = decode_for_run(&serde_json::to_vec(&wire).unwrap());
        matches!(opened, Ok(OpenedWorkflow::Editable(_)))
    };
    assert!(understood(&|_| {}));
    assert!(understood(&|options| options["unfit"] = json!("empty")));
    let changes: [&dyn Fn(&mut Value); 9] = [
        &|options| options["unfit"] = json!("pass_over"),
        &|options| options["others"] = json!(true),
        &|options| options["more"] = json!(1),
        &|options| options["columns"] = json!([]),
        &|options| options["columns"][1]["name"] = json!(""),
        &|options| options["columns"][1]["value"]["operator"] = json!("power"),
        &|options| options["columns"][1]["value"]["decimals"] = json!(2),
        &|options| options["columns"][1]["value"]["decimals"] = json!("02"),
        &|options| options["columns"][1]["value"]["left"]["compare"] = json!({"kind": "text"}),
    ];
    for (at, change) in changes.into_iter().enumerate() {
        assert!(!understood(change), "{at}");
    }
}

impl Form {
    fn rows(
        &mut self,
        source: &str,
        target: RowLoopTarget,
        columns: Vec<RowColumn>,
    ) -> Result<(), RowLoopIssue> {
        let (live, session) = (&mut self.columns, &self.session);
        let visit = live
            .begin_typed_table_visit(&self.draft, session, &id(source))
            .unwrap();
        let lease = live
            .typed_table_lease(&self.draft, session, &visit)
            .unwrap();
        let request = RowLoopStage {
            target: target.clone(),
            columns,
        };
        let staged = live.stage_row_loop(&self.draft, session, &visit, &lease, request)?;
        live.apply_row_loop(&mut self.draft, session, &visit, &lease, &target, staged)
    }

    fn new_loop(&self) -> RowLoopTarget {
        let TypedTableTarget::Insert { slot, node_id } = self.end() else {
            unreachable!()
        };
        let item = local("row", "Row number");
        RowLoopTarget::Insert {
            slot,
            node_id,
            item,
        }
    }

    fn saved_loop(&self, node: &str) -> RowLoopTarget {
        let TypedTableTarget::Saved(target) = self.saved(node) else {
            unreachable!()
        };
        RowLoopTarget::Saved(target)
    }

    fn names(&self) -> Vec<&str> {
        let variables = self.draft.editor().document().variables().iter();
        variables.map(|variable| variable.name.as_str()).collect()
    }
}

fn local(key: &str, name: &str) -> Variable {
    Variable {
        id: id(key),
        name: name.into(),
        ty: Scalar::Text,
        scope: Scope::Local,
    }
}

fn cell(column: &ColumnRef, key: &str, name: &str) -> RowColumn {
    RowColumn {
        column: column.clone(),
        item: local(key, name),
    }
}

#[test]
fn a_loop_over_rows_is_one_edit_and_keeps_the_names_of_its_columns() {
    let mut form = Form::new();
    let choices = form.choices("rows");
    let (amount, due) = (&choices[0], &choices[1]);
    let (before, names) = (form.bytes(), form.names().len());
    let target = form.new_loop();
    form.rows(
        "rows",
        target,
        vec![cell(due, "day", "Day"), cell(amount, "money", "Money")],
    )
    .unwrap();
    assert_eq!(form.draft.editor().undo_depth(), 1);
    assert_eq!(form.names()[names..], ["Row number", "Day", "Money"]);
    let saved = form.bytes();
    let wire = graph(&saved);
    assert_eq!(wire["body"][0]["version"], 2);
    assert_eq!(wire["body"][0]["items"], "rows");
    assert_eq!(wire["body"][0]["cells"][1]["item"], "money");

    // Opened again, the file has the same bytes and tells its columns.
    let OpenedWorkflow::Editable(mut open) = decode_for_run(&saved).unwrap() else {
        panic!("a saved loop reopens")
    };
    assert_eq!(open.to_bytes().unwrap(), saved);
    let session = Rc::new(());
    let mut live = open.recall_saved_columns(&session).unwrap();
    let visit = live
        .begin_typed_table_visit(&open, &session, &id("rows"))
        .unwrap();
    let lease = live.typed_table_lease(&open, &session, &visit).unwrap();
    let schema = live
        .typed_table_schema(&open, &session, &visit, &lease)
        .unwrap();
    let recalled = schema.typed_column_choices().unwrap();
    let recalled: Vec<_> = recalled.iter().map(|choice| choice.caption()).collect();
    assert_eq!(recalled, ["Due", "Amount"]);

    form.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(graph(&form.bytes()), graph(&before));
    assert_eq!(form.names().len(), names);
}

#[test]
fn a_saved_loop_gets_other_columns_in_one_edit() {
    let mut form = Form::new();
    let choices = form.choices("rows");
    let (amount, due) = (choices[0].clone(), choices[1].clone());
    let target = form.new_loop();
    form.rows("rows", target, vec![cell(&due, "day", "Day")])
        .unwrap();
    let first = form.bytes();

    // Day goes and Money comes. The number of the row stays.
    let target = form.saved_loop("step0");
    form.rows(
        "rows",
        target.clone(),
        vec![cell(&amount, "money", "Money")],
    )
    .unwrap();
    let names = form.names();
    assert!(names.contains(&"Money") && names.contains(&"Row number"));
    assert!(!names.contains(&"Day"));
    // The same again is no edit, and the old place is refused.
    let same = form.saved_loop("step0");
    let depth = form.draft.editor().undo_depth();
    form.rows("rows", same, vec![cell(&amount, "money", "Money")])
        .unwrap();
    assert_eq!(form.draft.editor().undo_depth(), depth);
    assert!(form.rows("rows", target, vec![]).is_err());
    // A new name of a kept column.
    let renamed = form.saved_loop("step0");
    form.rows("rows", renamed, vec![cell(&amount, "money", "Sum")])
        .unwrap();
    assert!(form.names().contains(&"Sum") && !form.names().contains(&"Money"));
    form.draft.dispatch(Command::Undo).unwrap();
    form.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(graph(&form.bytes()), graph(&first));

    // A copy has its own variables, and all of them go with it.
    let document = form.draft.editor().document();
    let slot = InsertionSlot {
        workflow: document.id().clone(),
        revision: document.revision(),
        scope: vec![],
        left: Some(id("step0")),
        right: None,
    };
    let copy = Command::DuplicateForEach {
        slot,
        node_id: id("step0"),
        nodes: vec![(id("step0"), id("copy"))],
        items: vec![
            (id("row"), local("row2", "Row number 2")),
            (id("day"), local("day2", "Day 2")),
        ],
    };
    form.draft.dispatch(copy).unwrap();
    let wire = graph(&form.bytes());
    assert_eq!(wire["body"][1]["cells"][0]["item"], "day2");
    let remove = Command::DeleteForEach {
        workflow: form.draft.editor().document().id().clone(),
        revision: form.draft.editor().document().revision(),
        scope: vec![],
        node_id: id("copy"),
    };
    form.draft.dispatch(remove).unwrap();
    assert!(!form.names().contains(&"Day 2"));
    form.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(graph(&form.bytes()), wire);
}

#[test]
fn a_refused_loop_over_rows_changes_nothing() {
    let mut form = Form::new();
    let choices = form.choices("rows");
    let (amount, due) = (&choices[0], &choices[1]);
    let before = form.bytes();
    let many = (0..33).map(|n| cell(amount, &format!("c{n}"), &format!("C {n}")));
    let mut number = cell(amount, "number", "Number");
    number.item.ty = Scalar::Integer;
    let cases = [
        many.collect(),
        vec![cell(amount, "a", "A"), cell(amount, "b", "B")],
        vec![cell(amount, "a", "Same"), cell(due, "b", "same")],
        vec![cell(amount, "a", "A"), cell(due, "a", "B")],
        // The names and variables that are there already.
        vec![cell(amount, "a", "sorted")],
        vec![cell(amount, "name", "New")],
        vec![cell(amount, "row", "New")],
        vec![number],
    ];
    for (index, columns) in cases.into_iter().enumerate() {
        let target = form.new_loop();
        assert!(form.rows("rows", target, columns).is_err(), "{index}");
        assert_eq!(form.bytes(), before);
    }
    assert_eq!(form.draft.editor().undo_depth(), 0);
}

#[test]
fn two_columns_of_a_loop_can_take_each_others_name() {
    let mut form = Form::new();
    let choices = form.choices("rows");
    let (amount, due) = (choices[0].clone(), choices[1].clone());
    let both = |first, second| vec![cell(&due, "day", first), cell(&amount, "money", second)];
    let target = form.new_loop();
    form.rows("rows", target, both("Day", "Money")).unwrap();
    let before = form.bytes();
    let target = form.saved_loop("step0");
    form.rows("rows", target, both("Money", "Day")).unwrap();
    let names = form.names();
    assert_eq!(names[names.len() - 2..], ["Money", "Day"]);
    form.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(graph(&form.bytes()), graph(&before));
}

fn look_up(column: &ColumnRef, value: RuleValue, result: &ColumnRef) -> TypedLookup {
    TypedLookup {
        rule_match: RuleMatch::All,
        rules: vec![TypedRule {
            column: column.clone(),
            compare: plain(),
            operator: RuleOperator::Is,
            values: vec![value],
        }],
        result: result.clone(),
        no_row: NoRow::Refuse,
        several: SeveralRows::Refuse,
    }
}

#[test]
fn a_lookup_is_one_edit_and_gives_a_text() {
    let mut form = Form::new();
    form.group();
    let choices = form.choices("rows");
    let (amount, due) = (&choices[0], &choices[1]);
    let before = form.bytes();
    let config = TypedTableConfig::Lookup(TypedLookup {
        no_row: NoRow::Give(" none ".into()),
        several: SeveralRows::First,
        ..look_up(amount, RuleValue::Variable(id("most")), due)
    });
    form.put("rows", form.end(), "found", config.clone())
        .unwrap();
    assert_eq!(saved_typed_table(form.step(1)), Some(config));
    assert_eq!(keeps_names(form.step(1)), Some(true));
    assert_eq!(
        form.step(1).rule_variables(),
        [(id("most"), Scalar::Integer)]
    );
    let wire: Value = serde_json::from_slice(&form.bytes()).unwrap();
    let step = &wire["body"][1];
    assert_eq!(
        (&step["action"], &step["version"]),
        (&json!("data.lookup"), &json!(2))
    );
    assert_eq!(step["outputs"], json!({"value": "found"}));
    let Ok(OpenedWorkflow::Editable(again)) = decode_for_run(&form.bytes()) else {
        panic!("the step opens")
    };
    assert_eq!(graph(&again.to_bytes().unwrap()), graph(&form.bytes()));
    // A text has no columns: nothing is left to work out for it.
    let document = form.draft.editor().document();
    form.columns
        .add_recalled_columns(document, &form.session, None);
    let again = form
        .columns
        .add_recalled_columns(document, &form.session, None);
    assert!(!again);
    form.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(graph(&form.bytes()), graph(&before));

    // The text can be a rule of the next lookup, but not of the step itself.
    let mut form = Form::new();
    let choices = form.choices("rows");
    let (amount, due) = (&choices[0], &choices[1]);
    let first = TypedTableConfig::Lookup(look_up(due, RuleValue::Literal("5".into()), amount));
    form.put("rows", form.end(), "found", first).unwrap();
    let text = CellCompare::Text { ignore_case: false };
    let mut next = look_up(due, RuleValue::Variable(id("found")), amount);
    next.rules[0].compare = text;
    let filter = TypedTableConfig::Filter(TypedCondition {
        rule_match: RuleMatch::All,
        rows: MatchingRows::Keep,
        rules: next.rules.clone(),
    });
    let own = form.put("rows", form.end(), "found", TypedTableConfig::Lookup(next));
    let error = TypedTableError {
        issue: TypedTableIssue::Variable,
        at: None,
    };
    assert_eq!(own, Err(TypedTableApplyIssue::Config(error)));
    form.put("rows", form.end(), "kept", filter).unwrap();
}

#[test]
fn a_refused_lookup_changes_nothing() {
    let mut form = Form::new();
    let choices = form.choices("rows");
    let (amount, due) = (&choices[0], &choices[1]);
    let good = look_up(amount, RuleValue::Literal("5".into()), due);
    let before = form.bytes();
    let cases = [
        (
            TypedLookup {
                rules: vec![],
                ..good.clone()
            },
            TypedTableIssue::Count,
            None,
        ),
        (
            TypedLookup {
                rules: vec![good.rules[0].clone(); 33],
                ..good.clone()
            },
            TypedTableIssue::Count,
            None,
        ),
        (
            look_up(amount, RuleValue::Literal("five".into()), due),
            TypedTableIssue::Value,
            Some(0),
        ),
        (
            look_up(amount, RuleValue::Variable(id("name")), due),
            TypedTableIssue::Variable,
            None,
        ),
        (
            TypedLookup {
                no_row: NoRow::Give("a".repeat(8193)),
                ..good.clone()
            },
            TypedTableIssue::Value,
            None,
        ),
    ];
    for (lookup, issue, at) in cases {
        let refused = form.put(
            "rows",
            form.end(),
            "found",
            TypedTableConfig::Lookup(lookup),
        );
        let error = TypedTableError { issue, at };
        assert_eq!(refused, Err(TypedTableApplyIssue::Config(error)));
    }
    let good = TypedTableConfig::Lookup(good);
    // A table, a number and an input take no text.
    for wrong in ["kept", "later", "name"] {
        assert!(form.put("rows", form.end(), wrong, good.clone()).is_err());
    }
    assert_eq!(form.bytes(), before);
    form.put("rows", form.end(), "found", good).unwrap();

    let wire: Value = serde_json::from_slice(&form.bytes()).unwrap();
    let understood = |change: &dyn Fn(&mut Value)| {
        let mut wire = wire.clone();
        change(&mut wire["body"][0]["inputs"]["options"]["value"]["value"]);
        let opened = decode_for_run(&serde_json::to_vec(&wire).unwrap());
        matches!(opened, Ok(OpenedWorkflow::Editable(_)))
    };
    assert!(understood(&|_| {}));
    assert!(understood(&|options| options["several"] = json!("first")));
    let changes: [&dyn Fn(&mut Value); 6] = [
        &|options| options["several"] = json!("last"),
        &|options| options["more"] = json!(1),
        &|options| options["rules"] = json!([]),
        &|options| options["result"] = json!(null),
        &|options| options["no_row"] = json!({"kind": "give"}),
        &|options| options["no_row"] = json!({"kind": "refuse", "text": ""}),
    ];
    for (at, change) in changes.into_iter().enumerate() {
        assert!(!understood(change), "{at}");
    }
}

#[test]
fn a_step_declares_its_result_in_the_same_edit_and_undo() {
    let mut form = Form::new();
    let empty = form.bytes();
    let amount = form.choices("rows")[0].clone();
    let config = || by(&amount, plain());
    form.put_new(
        "rows",
        form.end(),
        "fresh",
        vec![new_table("fresh")],
        config(),
    )
    .unwrap();
    assert_eq!(form.draft.editor().undo_depth(), 1);
    assert_eq!(form.choices("fresh").len(), 2);
    form.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(graph(&form.bytes()), graph(&empty));

    // The same tables again after Undo, and then what is refused.
    form = Form::new();
    let amount = form.choices("rows")[0].clone();
    let config = || by(&amount, plain());
    form.put("rows", form.end(), "sorted", config()).unwrap();
    let (before, depth) = (form.bytes(), form.draft.editor().undo_depth());
    let renamed = |name: &str| Variable {
        name: name.into(),
        ..new_table("fresh")
    };
    let of_kind = |ty| Variable {
        ty,
        ..new_table("fresh")
    };
    let output = Variable {
        scope: Scope::Output,
        ..new_table("fresh")
    };
    for (target, destination, declare) in [
        // No step writes it.
        (form.end(), "sorted", vec![new_table("fresh")]),
        (
            form.end(),
            "fresh",
            vec![new_table("fresh"), new_table("other")],
        ),
        // Declared twice, or already there.
        (
            form.end(),
            "fresh",
            vec![new_table("fresh"), new_table("fresh")],
        ),
        (form.end(), "sorted", vec![new_table("sorted")]),
        (form.end(), "step1", vec![new_table("step1")]),
        (form.end(), "fresh", vec![renamed("Sorted")]),
        (form.end(), "fresh", vec![renamed(" ")]),
        (form.end(), "fresh", vec![of_kind(Scalar::Text)]),
        (form.end(), "fresh", vec![output]),
        // A saved step keeps the tables it has.
        (form.saved("step0"), "fresh", vec![new_table("fresh")]),
        // Not declared at all.
        (form.end(), "fresh", vec![]),
    ] {
        form.put_new("rows", target, destination, declare, config())
            .unwrap_err();
        assert_eq!(form.bytes(), before);
        assert_eq!(form.draft.editor().undo_depth(), depth);
    }
}

#[test]
fn undo_after_later_declarations_takes_only_the_new_table() {
    let mut form = Form::new();
    let amount = form.choices("rows")[0].clone();
    let config = by(&amount, plain());
    form.put_new(
        "rows",
        form.end(),
        "fresh",
        vec![new_table("fresh")],
        config,
    )
    .unwrap();
    let with_step = form.bytes();
    let document = form.draft.editor().document();
    let later = Command::AddVariable {
        workflow: document.id().clone(),
        revision: document.revision(),
        variable: new_table("another"),
    };
    form.draft.dispatch(later).unwrap();
    form.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(graph(&form.bytes()), graph(&with_step));
    form.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(
        graph(&form.bytes()),
        graph(&Form::new().draft.to_bytes().unwrap())
    );
}

#[test]
fn a_staged_step_is_refused_after_another_edit_or_with_another_form() {
    let mut form = Form::new();
    let amount = form.choices("rows")[0].clone();
    let target = form.end();
    let (columns, session) = (&mut form.columns, &form.session);
    let visit = columns
        .begin_typed_table_visit(&form.draft, session, &id("rows"))
        .unwrap();
    let lease = columns
        .typed_table_lease(&form.draft, session, &visit)
        .unwrap();
    let request = TypedTableStage {
        target: target.clone(),
        destination: id("fresh"),
        declare: vec![new_table("fresh")],
        config: by(&amount, plain()),
    };
    let staged = columns
        .stage_typed_table(&form.draft, session, &visit, &lease, request)
        .unwrap();

    let next = columns
        .begin_typed_table_visit(&form.draft, session, &id("rows"))
        .unwrap();
    let next_lease = columns
        .typed_table_lease(&form.draft, session, &next)
        .unwrap();
    columns
        .typed_table_wire(&form.draft, session, &next, &next_lease, &staged)
        .unwrap_err();

    let document = form.draft.editor().document();
    let other = Command::AddVariable {
        workflow: document.id().clone(),
        revision: document.revision(),
        variable: new_table("other"),
    };
    form.draft.dispatch(other).unwrap();
    let before = form.draft.to_bytes().unwrap();
    columns
        .typed_table_wire(&form.draft, session, &visit, &lease, &staged)
        .unwrap_err();
    columns
        .apply_typed_table(&mut form.draft, session, &visit, &lease, &target, staged)
        .unwrap_err();
    assert_eq!(form.draft.to_bytes().unwrap(), before);
}
