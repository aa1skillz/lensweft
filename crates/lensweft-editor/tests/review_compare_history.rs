//! Independent review of Compare tables (`data.join` version 3) in the editor:
//! random edits, Undo and Redo against a plain list of states, and every state
//! saved and opened again. All data is synthetic.
//!
//! One case can be repeated with `COMPARE_SEED=<seed>`; the failure names it.
use lensweft_editor::{
    workflow::{
        column_identity::{authoring_provider::*, saved::decode_for_run, ColumnRef},
        typed_join::*,
        typed_table::{DatePattern, NumberFormat, Separator},
        OpenedWorkflow, WorkflowDraft,
    },
    Action, Command, EditorSession, Id, InsertionSlot, Node, Scalar, Scope, Variable,
    WorkflowDocument,
};
use serde_json::{json, Value};
use std::rc::Rc;

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

/// SplitMix64: every seed gives an unrelated case.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        usize::try_from((z ^ (z >> 31)) % limit as u64).unwrap()
    }
}

const TABLES: [&str; 3] = ["a", "b", "c"];

struct Form {
    /// In a box: the live columns belong to a draft that stays in its place.
    draft: Box<WorkflowDraft>,
    session: Rc<()>,
    columns: Option<NativeSortSchemaAttachment>,
    names: Vec<String>,
}

fn specs(names: &[String]) -> Vec<ColumnSpec> {
    let spec = |name: &String| ColumnSpec {
        caption: name.clone(),
        kind: Scalar::Text,
        nullable: false,
        available: true,
    };
    names.iter().map(spec).collect()
}

impl Form {
    fn new(names: &[&str]) -> Self {
        let table = |name: &str, scope| Variable {
            id: id(name),
            name: name.into(),
            ty: Scalar::DataTable,
            scope,
        };
        let mut variables: Vec<_> = TABLES.map(|name| table(name, Scope::Input)).into();
        variables.push(table("out", Scope::Output));
        let doc = WorkflowDocument::with_variables(id("flow"), 0, vec![], variables).unwrap();
        let mut form = Self {
            draft: Box::new(WorkflowDraft::new("Compare", EditorSession::new(doc))),
            session: Rc::new(()),
            columns: None,
            names: names.iter().map(|name| (*name).into()).collect(),
        };
        form.follow();
        form
    }

    /// What the host does after Undo, Redo and any other edit.
    fn follow(&mut self) {
        self.columns = None;
        let specs = specs(&self.names);
        let tables = TABLES.map(id);
        let given = tables.iter().map(|table| (table, &specs[..]));
        self.columns = self.draft.define_columns_again(&self.session, given);
        assert!(self.columns.is_some());
    }

    fn revision(&self) -> u64 {
        self.draft.editor().document().revision()
    }

    fn steps(&self) -> Vec<Id> {
        let body = self.draft.editor().document().body();
        body.iter().map(|node| node.id().clone()).collect()
    }

    fn slot(&self, left: Option<Id>, right: Option<Id>) -> InsertionSlot {
        InsertionSlot {
            workflow: id("flow"),
            revision: self.revision(),
            scope: vec![],
            left,
            right,
        }
    }

    fn apply(
        &mut self,
        target: TypedTableTarget,
        sources: [&str; 2],
        destination: &str,
        declare: Vec<Variable>,
        config: impl FnOnce([Vec<ColumnRef>; 2]) -> CompareTables,
    ) -> Result<(), TypedJoinApplyIssue> {
        let columns = self.columns.as_mut().unwrap();
        let visit = columns
            .begin_join_visit(&self.draft, &self.session, sources.map(id).each_ref())
            .unwrap();
        let lease = columns
            .join_source_lease(&self.draft, &self.session, &visit)
            .unwrap();
        let live = columns
            .join_schemas(&self.draft, &self.session, &visit, &lease)
            .unwrap()
            .map(|schema| {
                let choices = schema.listed_column_choices().unwrap();
                choices.iter().map(|c| c.reference().clone()).collect()
            });
        let request = CompareStage {
            target: target.clone(),
            destination: id(destination),
            declare,
            compare: config(live),
        };
        let staged = columns.stage_compare(&self.draft, &self.session, &visit, &lease, request)?;
        columns.apply_compare(
            &mut self.draft,
            &self.session,
            &visit,
            &lease,
            &target,
            staged,
        )
    }

    /// The saved bytes without the revision, which every edit raises.
    fn state(&self) -> Value {
        let bytes = self.draft.to_bytes().unwrap();
        let mut wire: Value = serde_json::from_slice(&bytes).unwrap();
        wire["revision"] = json!(0);
        wire
    }

    /// Saving and opening gives the same workflow, still one that can be edited,
    /// and the steps alone tell the columns of each result.
    fn survives_reopening(&self) {
        let bytes = self.draft.to_bytes().unwrap();
        let OpenedWorkflow::Editable(open) = decode_for_run(&bytes).unwrap() else {
            panic!("a saved workflow can no longer be edited")
        };
        assert_eq!(open.to_bytes().unwrap(), bytes);
        assert_eq!(open.editor().document(), self.draft.editor().document());
        let mut open = Box::new(open);
        let session = Rc::new(());
        let recalled = open.recall_saved_columns(&session);
        for node in open.editor().document().body() {
            let Node::Action {
                action: Action::Catalog(step),
                ..
            } = node
            else {
                panic!()
            };
            let step = saved_compare(step).unwrap();
            let recalled = recalled.as_ref().unwrap();
            let wire: Value = serde_json::from_slice(&bytes).unwrap();
            let body = wire["body"].as_array().unwrap();
            let saved = body.iter().find(|n| n["id"] == node.id().as_str()).unwrap();
            let table = id(saved["outputs"]["table"].as_str().unwrap());
            let keys = step.pairs.iter().map(|p| p.left.saved_name().unwrap());
            let wanted: Vec<_> = step.result_names(keys).collect();
            let schema = recalled
                .describe_schema(open.editor().document(), &session, &table)
                .unwrap();
            let found: Vec<_> = schema
                .columns()
                .iter()
                .map(|c| c.spec().caption.as_str())
                .collect();
            assert_eq!(found, wanted);
        }
    }
}

fn text() -> JoinCompare {
    JoinCompare::Text {
        ignore_case: true,
        ignore_spaces: true,
        normalize_nfc: false,
        ignore_leading_zeros: false,
    }
}

fn config(r: &mut Random, [left, right]: [Vec<ColumnRef>; 2]) -> CompareTables {
    let rule = |r: &mut Random| match r.below(3) {
        0 => text(),
        1 => JoinCompare::Number {
            left: NumberFormat::PLAIN,
            right: NumberFormat::new(Separator::Comma, Some(Separator::Dot)).unwrap(),
        },
        _ => JoinCompare::Date {
            left: DatePattern::new("dd/MM/yyyy").unwrap(),
            right: DatePattern::new("MM/dd/yyyy").unwrap(),
        },
    };
    let keys = 1 + r.below(2);
    let turn = r.below(right.len());
    CompareTables {
        pairs: (0..keys)
            .map(|i| JoinPair {
                left: left[i].clone(),
                right: right[(i + turn) % right.len()].clone(),
                compare: rule(r),
            })
            .collect(),
        values: (0..r.below(4))
            .map(|i| CompareValue {
                left: left[r.below(left.len())].clone(),
                right: right[r.below(right.len())].clone(),
                compare: rule(r),
                label: format!("Khác {i}"),
                left_name: format!("Trái {i}"),
                right_name: format!("Phải {i}"),
            })
            .collect(),
        rows: [CompareRows::Different, CompareRows::All][r.below(2)],
        status: CompareStatus {
            name: ["Kết quả", "state"][r.below(2)].into(),
            only_left: "Chỉ trái".into(),
            only_right: "Chỉ phải".into(),
            same: "Giống".into(),
        },
    }
}

fn history(seed: u64) -> [usize; 3] {
    let r = &mut Random(seed);
    let mut form = Form::new(&["Số hóa đơn", "Ngày", "Tiền"]);
    // Every state so far, where we are, and which edits were a Compare.
    let mut states = vec![(form.state(), false)];
    let (mut at, mut serial, mut done) = (0, 0, [0; 3]);
    for turn in 0..40 {
        let note = format!("seed {seed}, turn {turn}");
        let steps = form.steps();
        let first = r.below(3);
        let sources = [TABLES[first], TABLES[(first + 1 + r.below(2)) % 3]];
        let mut compare = false;
        let edited = match r.below(9) {
            0 | 1 if steps.len() < 4 => {
                serial += 1;
                compare = true;
                let left = steps.last().cloned();
                let target = TypedTableTarget::Insert {
                    slot: form.slot(left, None),
                    node_id: id(&format!("step{serial}")),
                };
                let table = format!("table{serial}");
                let declare = vec![Variable {
                    id: id(&table),
                    name: table.clone(),
                    ty: Scalar::DataTable,
                    scope: Scope::Local,
                }];
                form.apply(target, sources, &table, declare, |c| config(r, c))
                    .unwrap();
                true
            }
            2 if !steps.is_empty() => {
                compare = true;
                let node_id = steps[r.below(steps.len())].clone();
                let target = TypedTableTarget::Saved(SavedTableTarget {
                    workflow: id("flow"),
                    revision: form.revision(),
                    node_id: node_id.clone(),
                });
                let wire = form.state();
                let body = wire["body"].as_array().unwrap();
                let step = body.iter().find(|n| n["id"] == node_id.as_str()).unwrap();
                let table = step["outputs"]["table"].as_str().unwrap().to_owned();
                form.apply(target, sources, &table, vec![], |c| config(r, c))
                    .unwrap();
                true
            }
            3 => {
                let variable = id(TABLES[r.below(3)]);
                let name = format!("Bảng {}", r.below(1000));
                let (workflow, revision) = (id("flow"), form.revision());
                let command = Command::RenameVariable {
                    workflow,
                    revision,
                    variable,
                    name,
                };
                form.draft.dispatch(command).unwrap();
                true
            }
            4 if !steps.is_empty() => {
                let command = Command::RenameStep {
                    workflow: id("flow"),
                    revision: form.revision(),
                    node_id: steps[r.below(steps.len())].clone(),
                    label: Some(format!("Đối soát {}", r.below(1000))),
                };
                form.draft.dispatch(command).unwrap();
                true
            }
            5 if !steps.is_empty() => {
                let command = Command::DeleteAction {
                    workflow: id("flow"),
                    revision: form.revision(),
                    scope: vec![],
                    node_id: steps[r.below(steps.len())].clone(),
                };
                form.draft.dispatch(command).unwrap();
                true
            }
            6 | 7 => {
                for _ in 0..=r.below(3) {
                    if at == 0 {
                        break;
                    }
                    form.draft.dispatch(Command::Undo).unwrap();
                    at -= 1;
                    done[1] += 1;
                    assert_eq!(form.state(), states[at].0, "undo, {note}");
                    if states[at + 1].1 {
                        assert!(form.draft.can_redo(), "{note}");
                    }
                }
                false
            }
            _ => {
                while form.draft.can_redo() && r.below(4) > 0 {
                    form.draft
                        .redo()
                        .unwrap_or_else(|e| panic!("redo, {note}: {e:?}"));
                    at += 1;
                    done[2] += usize::from(states[at].1);
                    assert_eq!(form.state(), states[at].0, "redo, {note}");
                }
                false
            }
        };
        let now = form.state();
        if edited && now != states[at].0 {
            states.truncate(at + 1);
            states.push((now, compare));
            at += 1;
            done[0] += usize::from(compare);
            assert!(!form.draft.can_redo(), "{note}");
        }
        form.follow();
        form.survives_reopening();
    }
    done
}

#[test]
fn random_edits_undo_and_redo_give_back_every_state() {
    if let Ok(seed) = std::env::var("COMPARE_SEED") {
        history(seed.parse().unwrap());
        return;
    }
    let mut total = [0; 3];
    for seed in 0..80 {
        for (total, n) in total.iter_mut().zip(history(seed)) {
            *total += n;
        }
    }
    println!("compare edits, undos, redos of a compare: {total:?}");
    assert!(total.iter().all(|n| *n > 100), "{total:?}");
}

fn insert(form: &Form) -> TypedTableTarget {
    TypedTableTarget::Insert {
        slot: form.slot(None, None),
        node_id: id("check"),
    }
}

fn key_only([left, right]: [Vec<ColumnRef>; 2]) -> CompareTables {
    CompareTables {
        pairs: vec![JoinPair {
            left: left[0].clone(),
            right: right[0].clone(),
            compare: text(),
        }],
        values: vec![],
        rows: CompareRows::All,
        status: CompareStatus {
            name: "state".into(),
            only_left: "left".into(),
            only_right: "right".into(),
            same: "same".into(),
        },
    }
}

/// A key without room for its name is saved without one and stays editable.
#[test]
fn a_key_with_a_longer_name_than_can_be_saved_still_opens() {
    let name = "K".repeat(100);
    let mut form = Form::new(&[&name]);
    let target = insert(&form);
    form.apply(target, ["a", "b"], "out", vec![], key_only)
        .unwrap();
    let bytes = form.draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(open) = decode_for_run(&bytes).unwrap() else {
        panic!()
    };
    assert_eq!(open.to_bytes().unwrap(), bytes);
    form.draft.dispatch(Command::Undo).unwrap();
    form.draft.redo().unwrap();
    assert_eq!(
        form.state()["body"],
        serde_json::from_slice::<Value>(&bytes).unwrap()["body"]
    );
}
