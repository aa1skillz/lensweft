//! Join version 2 through the live columns of both tables: one edit, one Undo,
//! and nothing changes when it is refused. All data is synthetic.
use lensweft_editor::{
    workflow::{
        column_identity::{
            authoring_provider::{
                ColumnSpec, MetadataError, NativeSortSchemaAttachment, SavedTableTarget,
                SchemaChange, TypedJoinApplyIssue, TypedJoinStage, TypedTableTarget,
            },
            saved::{decode_for_run, keeps_names, open_for_authoring},
            ColumnIdentityError, ColumnRef,
        },
        decode,
        typed_join::*,
        typed_table::*,
        OpenedWorkflow, WorkflowDraft,
    },
    Action, CatalogAction, Command, EditorSession, Id, InsertionSlot, Node, Scalar, Scope,
    Variable, WorkflowDocument,
};
use serde_json::{json, Value};
use std::rc::Rc;

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

const TABLES: [&str; 2] = ["orders", "customers"];
const RESULTS: [&str; 2] = ["joined", "rest"];

struct Form {
    /// In a box: the live columns belong to a draft that stays in its place.
    draft: Box<WorkflowDraft>,
    session: Rc<()>,
    columns: NativeSortSchemaAttachment,
}

fn column(caption: &str, kind: Scalar) -> ColumnSpec {
    ColumnSpec {
        caption: caption.into(),
        kind,
        nullable: false,
        available: true,
    }
}

impl Form {
    fn new() -> Self {
        let variables = [
            ("orders", Scalar::DataTable, Scope::Input),
            ("customers", Scalar::DataTable, Scope::Input),
            ("joined", Scalar::DataTable, Scope::Local),
            ("rest", Scalar::DataTable, Scope::Output),
            ("again", Scalar::DataTable, Scope::Output),
            ("others", Scalar::DataTable, Scope::Local),
            ("name", Scalar::Text, Scope::Input),
        ]
        .map(|(name, ty, scope)| Variable {
            id: id(name),
            name: name.into(),
            ty,
            scope,
        });
        let document =
            WorkflowDocument::with_variables(id("flow"), 0, vec![], variables.into()).unwrap();
        let mut draft = Box::new(WorkflowDraft::new("Join", EditorSession::new(document)));
        let session = Rc::new(());
        let text = |caption| column(caption, Scalar::Text);
        let orders = vec![text("Customer"), text("Day"), text("City")];
        let request = draft
            .stage_native_sort_define(&session, &id("orders"), orders)
            .unwrap();
        let mut columns = draft.apply_native_sort_define(&session, request).unwrap().0;
        let customers = vec![
            text("Name"),
            text("Since"),
            text("City"),
            text("Visits"),
            column("Active", Scalar::Boolean),
        ];
        let (document, define) = (draft.editor().document(), SchemaChange::Define(customers));
        columns
            .change_described_schema(document, &session, &id("customers"), define)
            .unwrap();
        Self {
            draft,
            session,
            columns,
        }
    }

    /// The live columns of both tables.
    fn choices(&mut self, tables: [&str; 2]) -> [Vec<ColumnRef>; 2] {
        let [left, right] = tables.map(id);
        let (columns, session) = (&mut self.columns, &self.session);
        let visit = columns
            .begin_join_visit(&self.draft, session, [&left, &right])
            .unwrap();
        let lease = columns
            .join_source_lease(&self.draft, session, &visit)
            .unwrap();
        let schemas = columns
            .join_schemas(&self.draft, session, &visit, &lease)
            .unwrap();
        schemas.map(|schema| {
            let choices = schema.listed_column_choices().unwrap();
            choices.iter().map(|c| c.reference().clone()).collect()
        })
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
        tables: [&str; 2],
        target: TypedTableTarget,
        destinations: [&str; 2],
        join: TypedJoin,
    ) -> Result<(), TypedJoinApplyIssue> {
        self.put_new(tables, target, destinations, vec![], join)
    }

    fn put_new(
        &mut self,
        tables: [&str; 2],
        target: TypedTableTarget,
        destinations: [&str; 2],
        declare: Vec<Variable>,
        join: TypedJoin,
    ) -> Result<(), TypedJoinApplyIssue> {
        let [left, right] = tables.map(id);
        let (columns, session) = (&mut self.columns, &self.session);
        let visit = columns
            .begin_join_visit(&self.draft, session, [&left, &right])
            .unwrap();
        let lease = columns
            .join_source_lease(&self.draft, session, &visit)
            .unwrap();
        let request = TypedJoinStage {
            target: target.clone(),
            destinations: destinations.map(id),
            declare,
            join,
        };
        let staged = columns.stage_typed_join(&self.draft, session, &visit, &lease, request)?;
        // The preview reads what the edit is going to save, and changes nothing.
        let before = self.draft.to_bytes().unwrap();
        let wire = columns.typed_join_wire(&self.draft, session, &visit, &lease, &staged)?;
        assert_eq!(self.draft.to_bytes().unwrap(), before);
        columns.apply_typed_join(&mut self.draft, session, &visit, &lease, &target, staged)?;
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

const LOOSE: JoinCompare = JoinCompare::Text {
    ignore_case: true,
    ignore_spaces: true,
    normalize_nfc: false,
    ignore_leading_zeros: false,
};

fn pair(left: &ColumnRef, right: &ColumnRef, compare: JoinCompare) -> JoinPair {
    JoinPair {
        left: left.clone(),
        right: right.clone(),
        compare,
    }
}

fn join(pairs: Vec<JoinPair>, columns: Option<Vec<ColumnRef>>) -> TypedJoin {
    TypedJoin {
        pairs,
        alone: RowsAlone::Keep,
        several: SeveralPartners::Refuse,
        columns,
    }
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
fn a_join_and_a_join_on_its_result_are_one_edit_each_and_reopen_exactly() {
    let mut form = Form::new();
    let empty = form.bytes();
    let [orders, customers] = form.choices(TABLES);
    let days = JoinCompare::Date {
        left: DatePattern::new("dd/MM/yyyy").unwrap(),
        right: DatePattern::new("yyyy-MM-dd").unwrap(),
    };
    let config = join(
        vec![
            pair(&orders[0], &customers[0], LOOSE),
            pair(&orders[1], &customers[1], days),
        ],
        // In the order of the user; the city of the customer is left out.
        Some(vec![customers[3].clone(), customers[1].clone()]),
    );
    form.put(TABLES, form.end(), RESULTS, config.clone())
        .unwrap();
    assert_eq!(form.draft.editor().undo_depth(), 1);
    assert_eq!(saved_typed_join(form.step(0)), Some(config));
    assert_eq!(keeps_names(form.step(0)), Some(true));
    let one = form.bytes();
    let wire: Value = serde_json::from_slice(&one).unwrap();
    let step = &wire["body"][0];
    assert_eq!(
        (&step["action"], &step["version"]),
        (&json!("data.join"), &json!(2))
    );
    let options = &step["inputs"]["options"]["value"]["value"];
    assert_eq!(options["alone"], "keep");
    assert_eq!(options["several"], "refuse");
    assert_eq!(options["columns"].as_array().unwrap().len(), 2);
    assert_eq!(
        options["pairs"][1]["compare"],
        json!({"left":{"kind":"date","pattern":"dd/MM/yyyy"},
            "right":{"kind":"date","pattern":"yyyy-MM-dd"},"ignore_spaces":false})
    );

    // The result: the order, then Visits and Since. The rows without a partner
    // have only the columns of the order.
    let [joined, rest] = form.choices(["joined", "rest"]);
    assert_eq!((joined.len(), rest.len()), (5, 3));
    // Visits can have empty cells now, so it is a text that can be a number.
    let number = JoinCompare::Number {
        left: NumberFormat::PLAIN,
        right: NumberFormat::PLAIN,
    };
    let [joined, customers] = form.choices(["joined", "customers"]);
    let again = join(vec![pair(&joined[3], &customers[3], number)], Some(vec![]));
    form.put(
        ["joined", "customers"],
        form.end(),
        ["again", "others"],
        again,
    )
    .unwrap();
    assert_eq!(form.draft.editor().undo_depth(), 2);
    let two = form.bytes();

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
}

#[test]
fn a_saved_join_is_changed_in_its_place() {
    let mut form = Form::new();
    let [orders, customers] = form.choices(TABLES);
    let by_name = || pair(&orders[0], &customers[0], LOOSE);
    let visits = || Some(vec![customers[3].clone()]);
    form.put(TABLES, form.end(), RESULTS, join(vec![by_name()], visits()))
        .unwrap();
    let first = form.bytes();
    let [orders, customers] = form.choices(TABLES);
    let mut changed = join(vec![by_name()], Some(vec![customers[1].clone()]));
    changed.alone = RowsAlone::LeaveOut;
    changed.several = SeveralPartners::Every;
    form.put(TABLES, form.saved("step0"), RESULTS, changed.clone())
        .unwrap();
    assert_eq!(saved_typed_join(form.step(0)), Some(changed.clone()));
    assert_eq!(form.draft.editor().undo_depth(), 2);
    // The same again is no edit.
    form.put(TABLES, form.saved("step0"), RESULTS, changed.clone())
        .unwrap();
    assert_eq!(form.draft.editor().undo_depth(), 2);

    // Not from the other side, and not another step.
    let turned = join(vec![pair(&customers[0], &orders[0], LOOSE)], Some(vec![]));
    let target = form.saved("step0");
    assert_eq!(
        form.put(["customers", "orders"], target, RESULTS, turned),
        Err(TypedJoinApplyIssue::TargetChanged)
    );
    let target = form.saved("step9");
    assert_eq!(
        form.put(TABLES, target, RESULTS, changed),
        Err(TypedJoinApplyIssue::TargetChanged)
    );
    form.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(graph(&form.bytes()), graph(&first));
}

#[test]
fn a_file_with_a_typed_join_opens_with_live_columns() {
    let mut form = Form::new();
    let [orders, customers] = form.choices(TABLES);
    let config = join(
        vec![pair(&orders[0], &customers[0], LOOSE)],
        Some(vec![customers[1].clone()]),
    );
    form.put(TABLES, form.end(), RESULTS, config.clone())
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("join.lwflow");
    std::fs::write(&path, form.bytes()).unwrap();
    let OpenedWorkflow::Editable(open) = open_for_authoring(&path).unwrap() else {
        panic!("a typed join opens")
    };
    assert_eq!(open.to_bytes().unwrap(), form.bytes());
}

#[test]
fn a_refused_join_changes_nothing() {
    use TypedJoinIssue as E;

    let mut form = Form::new();
    let [orders, customers] = form.choices(TABLES);
    let foreign = Form::new().choices(TABLES)[1][0].clone();
    let before = form.bytes();
    let by_name = || pair(&orders[0], &customers[0], LOOSE);
    let number = JoinCompare::Number {
        left: NumberFormat::PLAIN,
        right: NumberFormat::PLAIN,
    };
    let unsupported = ColumnIdentityError::UnsupportedColumn;
    let cases = [
        (RESULTS, vec![], Some(vec![]), E::Count, None),
        (
            RESULTS,
            vec![by_name(); MAX_JOIN_PAIRS + 1],
            Some(vec![]),
            E::Count,
            None,
        ),
        (
            RESULTS,
            vec![by_name(), by_name()],
            Some(vec![]),
            E::Repeated,
            Some(1),
        ),
        (
            RESULTS,
            vec![by_name(), pair(&orders[2], &customers[0], LOOSE)],
            Some(vec![]),
            E::Repeated,
            Some(1),
        ),
        // Both tables have a City.
        (RESULTS, vec![by_name()], None, E::SameName, None),
        (
            RESULTS,
            vec![by_name()],
            Some(vec![customers[1].clone(), customers[2].clone()]),
            E::SameName,
            Some(1),
        ),
        (
            RESULTS,
            vec![by_name()],
            Some(vec![customers[1].clone(), customers[1].clone()]),
            E::Repeated,
            Some(1),
        ),
        // Yes and no can only be added.
        (
            RESULTS,
            vec![pair(&orders[0], &customers[4], LOOSE)],
            Some(vec![]),
            E::Right(unsupported),
            None,
        ),
        (
            ["joined", "joined"],
            vec![by_name()],
            Some(vec![]),
            E::Destination,
            None,
        ),
        (
            ["orders", "rest"],
            vec![by_name()],
            Some(vec![]),
            E::Destination,
            None,
        ),
        (
            ["joined", "name"],
            vec![by_name()],
            Some(vec![]),
            E::Destination,
            None,
        ),
    ];
    for (results, pairs, columns, issue, at) in cases {
        let end = form.end();
        let refused = form.put(TABLES, end, results, join(pairs, columns));
        let error = TypedJoinError { issue, at };
        assert_eq!(refused, Err(TypedJoinApplyIssue::Config(error)));
    }
    // A column of another table, or of a table that was defined apart.
    for (left, right, added) in [
        (&customers[0], &customers[0], &customers[1]),
        (&orders[0], &orders[0], &orders[1]),
        (&orders[0], &foreign, &customers[1]),
        (&orders[0], &customers[0], &orders[1]),
        (&orders[0], &customers[0], &foreign),
    ] {
        let end = form.end();
        let config = join(vec![pair(left, right, LOOSE)], Some(vec![added.clone()]));
        assert!(form.put(TABLES, end, RESULTS, config).is_err());
    }
    assert_eq!(form.bytes(), before);
    assert_eq!(form.draft.editor().undo_depth(), 0);
    let end = form.end();
    let added = Some(vec![customers[4].clone()]);
    let config = join(vec![pair(&orders[0], &customers[3], number)], added);
    form.put(TABLES, end, RESULTS, config).unwrap();

    // A stage of a form that was closed since.
    let [left, right] = TABLES.map(id);
    let (columns, session) = (&mut form.columns, &form.session);
    let visit = columns
        .begin_join_visit(&form.draft, session, [&left, &right])
        .unwrap();
    let lease = columns
        .join_source_lease(&form.draft, session, &visit)
        .unwrap();
    assert!(columns.revoke_join_visit(&visit));
    assert!(matches!(
        columns.join_schemas(&form.draft, session, &visit, &lease),
        Err(MetadataError::ForeignSession)
    ));
}

/// Nothing is guessed from a file with an unknown or a half setting.
#[test]
fn a_file_with_another_shape_of_options_is_not_understood() {
    let mut form = Form::new();
    let [orders, customers] = form.choices(TABLES);
    let config = join(vec![pair(&orders[0], &customers[0], LOOSE)], Some(vec![]));
    form.put(TABLES, form.end(), RESULTS, config).unwrap();
    let wire: Value = serde_json::from_slice(&form.bytes()).unwrap();
    let understood = |change: &dyn Fn(&mut Value)| {
        let mut wire = wire.clone();
        change(&mut wire["body"][0]["inputs"]["options"]["value"]["value"]);
        let opened = decode_for_run(&serde_json::to_vec(&wire).unwrap());
        matches!(opened, Ok(OpenedWorkflow::Editable(_)))
    };
    assert!(understood(&|_| {}));
    assert!(understood(&|options| options["several"] = json!("first")));
    assert!(understood(&|options| options["columns"] = json!("all")));
    let changes: [&dyn Fn(&mut Value); 10] = [
        &|options| options["several"] = json!("last"),
        &|options| options["alone"] = json!(true),
        &|options| options["columns"] = json!("none"),
        &|options| options["columns"] = json!([{}]),
        &|options| options["pairs"] = json!([]),
        &|options| options["more"] = json!(1),
        &|options| options["pairs"][0]["more"] = json!(1),
        &|options| options["pairs"][0]["compare"]["left"]["ignore_case"] = json!(false),
        &|options| {
            let plain = json!({"kind":"number","decimal":".","group":""});
            // Extra spaces are only for texts.
            options["pairs"][0]["compare"] =
                json!({"left":plain,"right":plain,"ignore_spaces":true});
        },
        &|options| {
            options.as_object_mut().unwrap().remove("several");
        },
    ];
    for (at, change) in changes.into_iter().enumerate() {
        assert!(!understood(change), "{at}");
    }
}

#[test]
fn a_join_declares_both_results_in_the_same_edit_and_undo() {
    let mut form = Form::new();
    let empty = form.bytes();
    let [orders, customers] = form.choices(TABLES);
    let config = || {
        join(
            vec![pair(&orders[0], &customers[0], LOOSE)],
            Some(vec![customers[3].clone()]),
        )
    };
    let both = vec![new_table("paid"), new_table("unpaid")];
    for (destinations, declare) in [
        (["paid", "unpaid"], vec![new_table("paid")]),
        (["joined", "rest"], both.clone()),
        (["paid", "paid"], vec![new_table("paid")]),
    ] {
        form.put_new(TABLES, form.end(), destinations, declare, config())
            .unwrap_err();
        assert_eq!(form.bytes(), empty);
        assert_eq!(form.draft.editor().undo_depth(), 0);
    }
    form.put_new(TABLES, form.end(), ["paid", "unpaid"], both, config())
        .unwrap();
    assert_eq!(form.draft.editor().undo_depth(), 1);
    // The next step can use the columns of both.
    let [_, unpaid] = form.choices(["paid", "unpaid"]);
    assert_eq!(unpaid.len(), 3);
    form.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(graph(&form.bytes()), graph(&empty));
    // One new result beside one that was there.
    let mut form = Form::new();
    let [orders, customers] = form.choices(TABLES);
    let config = join(
        vec![pair(&orders[0], &customers[0], LOOSE)],
        Some(vec![customers[3].clone()]),
    );
    let one = vec![new_table("unpaid")];
    form.put_new(TABLES, form.end(), ["joined", "unpaid"], one, config)
        .unwrap();
}
