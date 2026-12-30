//! Independent review of Compare tables (`data.join` version 3) at 5bf569d9:
//! the last test states what the editor should do and FAILS there. All data is
//! synthetic.
use lensweft_editor::{
    workflow::{
        column_identity::{authoring_provider::*, ColumnRef},
        typed_join::*,
        WorkflowDraft,
    },
    EditorSession, Id, InsertionSlot, Scalar, Scope, Variable, WorkflowDocument,
};
use std::rc::Rc;

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

/// Two tables whose only column has this name, and a new step after nothing.
fn apply(name: &str, compare: bool) -> Result<(), TypedJoinApplyIssue> {
    let table = |name: &str, scope| Variable {
        id: id(name),
        name: name.into(),
        ty: Scalar::DataTable,
        scope,
    };
    let variables = vec![
        table("a", Scope::Input),
        table("b", Scope::Input),
        table("out", Scope::Output),
        table("rest", Scope::Output),
    ];
    let doc = WorkflowDocument::with_variables(id("flow"), 0, vec![], variables).unwrap();
    let mut draft = Box::new(WorkflowDraft::new("Compare", EditorSession::new(doc)));
    let session = Rc::new(());
    let specs = [ColumnSpec {
        caption: name.into(),
        kind: Scalar::Text,
        nullable: false,
        available: true,
    }];
    let tables = ["a", "b"].map(id);
    let given = tables.iter().map(|table| (table, &specs[..]));
    let mut columns = draft.define_columns_again(&session, given).unwrap();
    let visit = columns
        .begin_join_visit(&draft, &session, tables.each_ref())
        .unwrap();
    let lease = columns.join_source_lease(&draft, &session, &visit).unwrap();
    let live = columns
        .join_schemas(&draft, &session, &visit, &lease)
        .unwrap()
        .map(|schema| -> ColumnRef {
            schema.listed_column_choices().unwrap()[0]
                .reference()
                .clone()
        });
    let [left, right] = live;
    let pairs = vec![JoinPair {
        left,
        right,
        compare: JoinCompare::Text {
            ignore_case: false,
            ignore_spaces: false,
        },
    }];
    let target = TypedTableTarget::Insert {
        slot: InsertionSlot {
            workflow: id("flow"),
            revision: 0,
            scope: vec![],
            left: None,
            right: None,
        },
        node_id: id("step"),
    };
    if compare {
        let request = CompareStage {
            target,
            destination: id("out"),
            declare: vec![],
            compare: CompareTables {
                pairs,
                values: vec![],
                rows: CompareRows::All,
                status: CompareStatus {
                    name: "state".into(),
                    only_left: "left".into(),
                    only_right: "right".into(),
                    same: "same".into(),
                },
            },
        };
        let staged = columns.stage_compare(&draft, &session, &visit, &lease, request);
        return staged.map(drop);
    }
    let request = TypedJoinStage {
        target,
        destinations: ["out", "rest"].map(id),
        declare: vec![],
        join: TypedJoin {
            pairs,
            alone: RowsAlone::Keep,
            several: SeveralPartners::Refuse,
            columns: Some(vec![]),
        },
    };
    let staged = columns.stage_typed_join(&draft, &session, &visit, &lease, request);
    staged.map(drop)
}

/// 99 letters, 132 bytes: the form of a header in a Vietnamese tax report.
const LONG: &str = "Số hóa đơn điện tử hoặc số chứng từ thay thế theo mẫu của bên bán đã phát hành cho bên mua trong kỳ";

#[test]
fn both_steps_take_a_key_of_128_bytes_and_join_takes_a_longer_one() {
    assert!(LONG.len() > 128, "{}", LONG.len());
    for compare in [false, true] {
        assert!(apply(&"k".repeat(128), compare).is_ok());
    }
    assert!(apply(LONG, false).is_ok());
}

/// The table was accepted with this header, and Join version 2 takes it as a
/// key. Compare refuses it, and gives no way around it: the name of a key in
/// the result cannot be chosen.
#[test]
fn compare_takes_every_key_that_join_takes() {
    let refused = apply(LONG, true);
    assert!(refused.is_ok(), "{refused:?}");
}

#[test]
fn a_key_still_needs_a_readable_name() {
    assert!(apply("  ", true).is_err());
}
