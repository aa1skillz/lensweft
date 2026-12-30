use super::*;
use inspect::{Source, Table};
use lensweft_editor::{
    Bindings, Command, EditorSession, Input, InsertionSlot, Scalar, Scope, Variable,
    WorkflowDocument,
    workflow::{
        WorkflowDraft,
        column_identity::authoring_provider::{ColumnSpec, CompareStage, TypedTableTarget},
        typed_join::{
            CompareRows, CompareStatus, CompareTables, CompareValue, JoinPair, MAX_COMPARE_VALUES,
        },
    },
};
use lensweft_runtime::{runtime_v1::suggest::ColumnMatches, table_intake::Format};
use std::collections::HashSet;
use table_form::matching::Choice;

pub(super) fn value_plan(
    tables: [&Table; 2],
    key: &[Choice],
    suggested: &[Choice],
) -> (Vec<Choice>, [Vec<String>; 2]) {
    let mut used = [0, 1].map(|side| {
        key.iter()
            .map(|(names, _)| names[side].as_str())
            .collect::<HashSet<_>>()
    });
    let columns = tables.map(|table| table.columns.iter().map(String::as_str).collect::<Vec<_>>());
    let matching = ColumnMatches::new(columns.each_ref().map(Vec::as_slice));
    let proposed: Vec<_> = suggested
        .iter()
        .filter_map(|(names, how)| {
            let [l, r] = [0, 1].map(|side| {
                let mut matches = columns[side]
                    .iter()
                    .enumerate()
                    .filter(|(_, col)| **col == names[side]);
                let (at, _) = matches.next()?;
                matches.next().is_none().then_some(at)
            });
            Some(([l?, r?], *how))
        })
        .collect();
    let named = matching.named_pairs().map(|pair| {
        let rule = proposed
            .iter()
            .find(|(columns, _)| *columns == pair)
            .map_or(inspect::EXACT, |(_, rule)| *rule);
        (pair, rule)
    });
    let renamed = proposed
        .iter()
        .copied()
        .filter(|(pair, _)| matching.allows_rename(*pair));
    let mut values = Vec::new();
    for ([l, r], how) in named.chain(renamed) {
        let [left, right] = [columns[0][l], columns[1][r]];
        if used[0].contains(left) || used[1].contains(right) {
            continue;
        }
        used[0].insert(left);
        used[1].insert(right);
        values.push(([left.to_owned(), right.to_owned()], how));
        if values.len() == MAX_COMPARE_VALUES {
            break;
        }
    }
    let omitted = [0, 1].map(|side| {
        tables[side]
            .columns
            .iter()
            .filter(|name| !used[side].contains(name.as_str()))
            .cloned()
            .collect()
    });
    (values, omitted)
}

pub(super) fn author(
    target: &mut Draft,
    slot: InsertionSlot,
    sources: &[Source],
    tables: &[Table],
    key: &[Choice],
    values: &[Choice],
    locale: Locale,
) -> Result<Vec<Id>, Msg> {
    // Use the normal read and Compare authoring contracts in a sealed draft.
    // Its selected steps are published through the editor's atomic paste.
    let workflow = WorkflowDocument::new(target.document().id().clone(), 0, vec![])
        .map_err(|_| INSERT_FAILED)?;
    let mut staged = Draft::new(WorkflowDraft::new(
        "File intake",
        EditorSession::new(workflow),
    ));
    let mut nodes = Vec::new();
    let mut locals = Vec::new();
    let mut names = Vec::new();
    for (i, (source, table)) in sources.iter().zip(tables).enumerate() {
        let (action, inputs) = match &table.format {
            Format::Csv {
                delimiter,
                encoding,
            } => (
                "csv.read",
                vec![("delimiter", delimiter.id()), ("encoding", encoding.id())],
            ),
            Format::Excel { sheet } => ("excel.read_file", vec![("sheet", sheet.as_str())]),
        };
        let name = if source.name.is_empty() {
            locale.label(Msg::Source("Table", "Bảng"))
        } else {
            &source.name
        };
        let name = target.free_name(name, &names);
        names.push(name.clone());
        let local = variable(target, &slot, i, name);
        let node = node_id(target, &slot, i);
        let action = Action::catalog(
            action,
            1,
            Bindings {
                inputs: std::iter::once(("path".into(), Input::FilePath(source.path.clone())))
                    .chain(
                        inputs
                            .into_iter()
                            .map(|(field, value)| (field.into(), Input::Text(value.into()))),
                    )
                    .collect(),
                outputs: [("table".into(), local.id.clone())].into(),
            },
        )
        .map_err(|_| INSERT_FAILED)?;
        staged
            .edit_steps(Command::AddVariable {
                workflow: staged.document().id().clone(),
                revision: staged.document().revision(),
                variable: local.clone(),
            })
            .map_err(|_| INSERT_FAILED)?;
        let gap = staged.root().target(i).slot;
        staged
            .edit_steps(Command::InsertAction {
                slot: gap,
                node_id: node.clone(),
                action,
            })
            .map_err(|_| INSERT_FAILED)?;
        nodes.push(node);
        locals.push(local);
    }
    if let [left, right] = tables {
        let (values, _) = value_plan([left, right], key, values);
        let name = target.free_name(
            locale.label(Msg::Source("Differences", "Khác biệt")),
            &names,
        );
        let local = variable(target, &slot, 2, name);
        let node = node_id(target, &slot, 2);
        let sources = [&locals[0].id, &locals[1].id];
        compare(
            &mut staged,
            node.clone(),
            local.clone(),
            sources,
            [left, right],
            key,
            &values,
            locale,
        )
        .ok_or(INSERT_FAILED)?;
        nodes.push(node);
        locals.push(local);
    }
    let steps = staged
        .workflow_draft()
        .copy_staged_table_steps(&nodes)
        .map_err(|_| INSERT_FAILED)?;
    target
        .edit_steps(Command::InsertSteps {
            slot,
            steps: Box::new(steps),
            nodes: nodes.iter().map(|id| (id.clone(), id.clone())).collect(),
            locals: locals.into_iter().map(|v| (v.id.clone(), v)).collect(),
        })
        .map_err(crate::model::bounded_authoring_error)?;
    target.selected = nodes.last().cloned();
    target.additional_steps.clear();
    Ok(nodes)
}

fn node_id(draft: &Draft, slot: &InsertionSlot, at: usize) -> Id {
    draft.fresh_authored_id(&format!("file_step{at}"), slot.revision)
}

fn variable(draft: &Draft, slot: &InsertionSlot, at: usize, name: String) -> Variable {
    Variable {
        id: draft.fresh_authored_id(&format!("file_table{at}"), slot.revision),
        name,
        ty: Scalar::DataTable,
        scope: Scope::Local,
    }
}

#[allow(clippy::too_many_arguments)]
fn compare(
    draft: &mut Draft,
    node: Id,
    local: Variable,
    sources: [&Id; 2],
    tables: [&Table; 2],
    key: &[Choice],
    values: &[Choice],
    locale: Locale,
) -> Option<()> {
    let specs = tables.map(|table| {
        table
            .columns
            .iter()
            .map(|name| ColumnSpec {
                caption: name.clone(),
                kind: Scalar::Text,
                nullable: false,
                available: true,
            })
            .collect::<Vec<_>>()
    });
    let session = Rc::new(());
    let slot = draft.root().target(2).slot;
    let workflow = draft.workflow_draft_mut();
    let mut attachment = workflow.define_columns_again(
        &session,
        sources.into_iter().zip(specs.iter().map(Vec::as_slice)),
    )?;
    let visit = attachment
        .begin_join_visit(workflow, &session, sources)
        .ok()?;
    let lease = attachment
        .join_source_lease(workflow, &session, &visit)
        .ok()?;
    let schemas = attachment
        .join_schemas(workflow, &session, &visit, &lease)
        .ok()?;
    let [a, b] = schemas.each_ref().map(|s| s.typed_column_choices().ok());
    let columns = [a?, b?];
    let pair = |(names, how): &Choice| {
        let get = |at: usize| {
            columns[at]
                .iter()
                .find(|c| c.caption() == names[at])
                .map(|c| c.reference().clone())
        };
        Some(JoinPair {
            left: get(0)?,
            right: get(1)?,
            compare: *how,
        })
    };
    let pairs: Vec<_> = key.iter().map(pair).collect::<Option<_>>()?;
    let status_label = locale.label(Msg::Source("Status", "Trạng thái"));
    let mut reserved: Vec<_> = key.iter().map(|(names, _)| names[0].clone()).collect();
    let status_name = unique(status_label, &mut reserved);
    let [only_left, only_right, same] = [
        Msg::Source("Only in first file", "Chỉ có trong tệp đầu"),
        Msg::Source("Only in second file", "Chỉ có trong tệp thứ hai"),
        Msg::Source("Same", "Giống nhau"),
    ]
    .map(|msg| locale.label(msg).to_owned());
    let values = values
        .iter()
        .enumerate()
        .map(|(at, choice)| {
            let pair = pair(choice)?;
            let [left, right] = &choice.0;
            let left_name = unique(
                &format!(
                    "{} ({})",
                    short(left),
                    locale.label(Msg::Source("first", "đầu"))
                ),
                &mut reserved,
            );
            let right_name = unique(
                &format!(
                    "{} ({})",
                    short(right),
                    locale.label(Msg::Source("second", "thứ hai"))
                ),
                &mut reserved,
            );
            let label = format!("{} {}", locale.label(Msg::Source("Column", "Cột")), at + 1);
            Some(CompareValue {
                left: pair.left,
                right: pair.right,
                compare: pair.compare,
                label,
                left_name,
                right_name,
            })
        })
        .collect::<Option<_>>()?;
    let target = TypedTableTarget::Insert {
        slot,
        node_id: node,
    };
    let stage = attachment
        .stage_compare(
            workflow,
            &session,
            &visit,
            &lease,
            CompareStage {
                target: target.clone(),
                destination: local.id.clone(),
                declare: vec![local],
                compare: CompareTables {
                    pairs,
                    values,
                    rows: CompareRows::Different,
                    status: CompareStatus {
                        name: status_name,
                        only_left,
                        only_right,
                        same,
                    },
                },
            },
        )
        .ok()?;
    attachment
        .apply_compare(workflow, &session, &visit, &lease, &target, stage)
        .ok()
}

fn short(name: &str) -> &str {
    &name[..name.floor_char_boundary(80)]
}

fn unique(name: &str, used: &mut Vec<String>) -> String {
    let mut candidate = name.to_owned();
    for n in 2.. {
        if !used.contains(&candidate) {
            break;
        }
        candidate = format!("{name} {n}");
    }
    used.push(candidate.clone());
    candidate
}
