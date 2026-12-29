//! Exact Runtime V1 authoring choices, not execution or a new BindingForm mode.
use super::*;
use lensweft_editor::PriorTextTarget;
use std::collections::HashSet;
pub(super) const RESULT: Msg = Msg::Source("Earlier step result", "Kết quả bước trước");
pub(super) const CHANGED: Msg = Msg::Source(
    "Choose an earlier Text result that is different from the destination.",
    "Chọn kết quả Text của bước trước khác với mục dữ liệu đích.",
);
pub(super) fn action(entry: &Entry) -> bool {
    matches!((entry.id, entry.version), ("text.trim" | "text.replace", 1))
}
pub(super) fn source(entry: &Entry, field: &Field) -> bool {
    field.key == "text" && operand(entry, field)
}

pub(super) fn operand(entry: &Entry, field: &Field) -> bool {
    action(entry)
        && field.role == FieldRole::Input
        && field.ty == FieldType::Text
        && (field.key == "text" || entry.id == "text.replace" && matches!(field.key, "from" | "to"))
        && entry
            .fields()
            .any(|canonical| std::ptr::eq(canonical, field))
}

/// A saved reference must be valid at every target, even when the
/// ordinary choice list offers only workflow Inputs.
pub(super) fn saved_incumbents<'a>(
    draft: &'a Draft,
    entry: &Entry,
    field: &Field,
    ids: &std::collections::HashSet<&Id>,
    batch: bool,
) -> impl Iterator<Item = &'a Variable> {
    let common = if ids.is_empty() {
        Vec::new()
    } else {
        common_saved_sources(draft, entry, field, batch, |id| ids.contains(id)).unwrap_or_default()
    };
    let variables = draft.document().variables();
    common
        .into_iter()
        .filter_map(|id| variables.iter().find(|variable| &variable.id == id))
}

pub(super) fn staged_destination(form: &BindingForm) -> Option<&Id> {
    form.rows
        .iter()
        .find(|row| row.field.role == FieldRole::Output && row.field.key == "text")
        .and_then(Row::selected)
        .map(|(id, _)| id)
}
pub(super) fn outputs<'a>(
    draft: &'a Draft,
    target: &Target,
    entry: &Entry,
    field: &Field,
    destination: Option<&Id>,
) -> Result<Vec<&'a Id>, EditError> {
    if !source(entry, field) {
        return Err(EditError::InvalidBinding);
    }
    let mut sources = draft.editor().prior_produced_text_sources(
        PriorTextTarget::Insert(&target.slot),
        entry.id,
        entry.version,
        field,
        destination,
    )?;
    // The first native journey offers only explicitly declared earlier Text outputs.
    sources.retain(|id| {
        draft
            .document()
            .variables()
            .iter()
            .any(|variable| &variable.id == *id && variable.scope == Scope::Output)
            || loop_item(draft, id)
    });
    Ok(sources)
}

/// Text outputs proven at every target of the saved form.
pub(super) fn saved_outputs<'a>(
    draft: &'a Draft,
    entry: &Entry,
    field: &Field,
    batch: bool,
) -> Result<Vec<&'a Id>, EditError> {
    if !source(entry, field) {
        return Err(EditError::InvalidBinding);
    }
    common_saved_sources(draft, entry, field, batch, |id| {
        draft
            .document()
            .variables()
            .iter()
            .any(|variable| &variable.id == id && variable.scope == Scope::Output)
    })
}

fn common_saved_sources<'a>(
    draft: &'a Draft,
    entry: &Entry,
    field: &Field,
    batch: bool,
    consider: impl Fn(&Id) -> bool,
) -> Result<Vec<&'a Id>, EditError> {
    let document = draft.document();
    let node = draft.selected.as_ref().ok_or(EditError::InvalidScope)?;
    let at_step = |node| {
        draft.editor().prior_produced_text_sources(
            PriorTextTarget::Saved {
                workflow: document.id(),
                revision: document.revision(),
                node,
            },
            entry.id,
            entry.version,
            field,
            None,
        )
    };
    let mut sources = at_step(node)?;
    sources.retain(|id| consider(id));
    if batch {
        for node in &draft.additional_steps {
            if sources.is_empty() {
                break;
            }
            let available: std::collections::HashSet<_> = at_step(node)?.into_iter().collect();
            sources.retain(|id| available.contains(id));
        }
    }
    Ok(sources)
}

/// The path of a read step, which computed Text can also fill. A run then asks
/// for a folder and refuses every path outside it.
fn is_read_path(entry: &Entry, Field { key, role, .. }: &Field) -> bool {
    *role == FieldRole::Input
        && matches!(
            (entry.id, entry.version, *key),
            (
                "csv.read" | "excel.read_file" | "file.read_text" | "file.exists" | "file.info",
                1,
                "path"
            )
        )
}

pub(super) fn read_text(entry: &Entry) -> bool {
    (entry.id, entry.version) == ("file.read_text", 1)
}

pub(super) fn read_text_path(entry: &Entry, field: &Field) -> bool {
    read_text(entry) && is_read_path(entry, field)
}

pub(super) fn exists_or_info_path(entry: &Entry, field: &Field) -> bool {
    matches!((entry.id, entry.version), ("file.exists" | "file.info", 1))
        && is_read_path(entry, field)
}

pub(super) fn excel_read_path(entry: &Entry, field: &Field) -> bool {
    (entry.id, entry.version) == (lensweft_editor::EXCEL_READ_FILE_ID, 1)
        && lensweft_editor::excel_read_file_v1_fields()
            .is_some_and(|[path, ..]| std::ptr::eq(path, field))
}

pub(super) fn saved_excel_read_path(draft: &Draft, entry: &Entry, field: &Field, id: &Id) -> bool {
    excel_read_path(entry, field)
        && common_saved_sources(draft, entry, field, false, |candidate| candidate == id)
            .is_ok_and(|sources| !sources.is_empty())
}

impl Row {
    /// Offer paths at the authored coordinate. Edit All uses the gap just
    /// before the saved step so the original destination can become eligible
    /// when a different destination is staged.
    pub(super) fn offer_computed_paths(
        &mut self,
        draft: &Draft,
        slot: &lensweft_editor::InsertionSlot,
        entry: &Entry,
        current: Option<&Bindings>,
        mode: FormMode,
        locale: Locale,
    ) {
        if !is_read_path(entry, self.field) {
            return;
        }
        let document = draft.document();
        let read_text = read_text(entry);
        let excel_read = excel_read_path(entry, self.field);
        let exists_or_info = exists_or_info_path(entry, self.field);
        let earlier: HashSet<_> = match (current, draft.selected.as_ref()) {
            (None, _) => draft
                .editor()
                .prior_produced_text_sources(
                    PriorTextTarget::Insert(slot),
                    entry.id,
                    entry.version,
                    self.field,
                    None,
                )
                .unwrap_or_default(),
            (Some(_), Some(node)) if read_text && matches!(mode, FormMode::All) => {
                let Some((sequence, index)) = draft.root().locate(node) else {
                    return;
                };
                draft
                    .editor()
                    .prior_produced_text_sources(
                        PriorTextTarget::Insert(&sequence.target(index).slot),
                        entry.id,
                        entry.version,
                        self.field,
                        None,
                    )
                    .unwrap_or_default()
            }
            (Some(_), Some(_)) => common_saved_sources(
                draft,
                entry,
                self.field,
                (read_text || exists_or_info) && matches!(mode, FormMode::Single(_)),
                |_| true,
            )
            .unwrap_or_default(),
            (Some(_), None) => return,
        }
        .into_iter()
        .collect();
        let names = name_counts(document.variables());
        if read_text {
            self.choices.clear();
        }
        for variable in document.variables() {
            let origin = if read_text && variable.validate_reference(self.field).is_ok() {
                Msg::Source("Workflow input", "Đầu vào quy trình")
            } else if !earlier.contains(&variable.id) {
                continue;
            } else if loop_item(draft, &variable.id) {
                LOOP_ITEM
            } else if read_text || excel_read || exists_or_info || variable.scope == Scope::Output {
                RESULT
            } else {
                continue;
            };
            let caption = format!(
                "{} · {}",
                variable_label(variable, &names),
                locale.label(origin),
            );
            self.choices.push((variable.id.clone(), caption));
        }
        if read_text || exists_or_info {
            ordinary_choice_labels::distinguish(&mut self.choices, Id::as_str);
        }
        if let Some(Input::Variable(chosen)) =
            current.and_then(|bindings| bindings.inputs.get("path"))
            && let Some(at) = self.choices.iter().position(|(id, _)| id == chosen)
        {
            self.index = self.options.len() + at + 1;
        }
    }
}

/// Editor offers a loop's item only inside that loop's body.
pub(super) fn loop_item(draft: &Draft, id: &Id) -> bool {
    fn declares(nodes: &[Node], id: &Id) -> bool {
        nodes.iter().any(|node| {
            node.loop_locals().any(|local| local == id)
                || node.arms().any(|(_, nodes)| declares(nodes, id))
        })
    }
    declares(draft.document().body(), id)
}

/// Exact current authored source choices for the existing Insert-only
/// Trim/Replace path. Use the same provider for presentation and staging;
/// no inference about unassigned Local/Output declarations.
pub(super) fn eligible_indices(
    draft: &Draft,
    target: &Target,
    form: &BindingForm,
    index: usize,
) -> Result<Vec<usize>, EditError> {
    let row = form.rows.get(index).ok_or(EditError::InvalidBinding)?;
    let destination = staged_destination(form);
    let eligible = outputs(draft, target, form.entry, row.field, destination)?;
    let variables = draft.document().variables();
    Ok(row
        .choices
        .iter()
        .enumerate()
        .filter_map(|(index, (id, _))| {
            (eligible.contains(&id)
                || variables.iter().any(|variable| {
                    &variable.id == id
                        && variable.scope == Scope::Input
                        && variable.validate_reference(row.field).is_ok()
                }))
            .then_some(index)
        })
        .collect())
}

// Match Steps preorder without allocating its slots or branch headings.
pub(super) fn position(draft: &Draft, id: &Id) -> Option<usize> {
    fn visit(nodes: &[Node], id: &Id, row: &mut usize) -> Option<usize> {
        for node in nodes {
            *row += 1;
            if node.id() == id {
                return Some(*row);
            }
            if let Some(found) = node.arms().find_map(|(_, nodes)| visit(nodes, id, row)) {
                return Some(found);
            }
        }
        None
    }
    visit(draft.document().body(), id, &mut 0)
}

/// Text items proven available at this exact saved field, in declaration order.
pub(super) fn saved_loop_items<'a>(
    draft: &'a Draft,
    entry: &Entry,
    field: &Field,
) -> impl Iterator<Item = &'a Variable> {
    let document = draft.document();
    let eligible = draft
        .selected
        .as_ref()
        .filter(|_| source(entry, field))
        .and_then(|node| {
            draft
                .editor()
                .prior_produced_text_sources(
                    PriorTextTarget::Saved {
                        workflow: document.id(),
                        revision: document.revision(),
                        node,
                    },
                    entry.id,
                    entry.version,
                    field,
                    None,
                )
                .ok()
        });
    document.variables().iter().filter(move |variable| {
        eligible
            .as_ref()
            .is_some_and(|ids| ids.contains(&&variable.id))
            && loop_item(draft, &variable.id)
    })
}

pub(super) const LOOP_ITEM: Msg = Msg::Source("Loop item", "Mục của vòng lặp");

/// Availability is already proven by Editor. Name a step only if it is the
/// sole writer on the way to this consumer, including earlier control blocks.
fn prior_writer<'a>(draft: &'a Draft, consumer: &Id, variable: &Id) -> Option<&'a Id> {
    fn writes(node: &Node, variable: &Id) -> bool {
        match node {
            Node::Action {
                action: Action::Catalog(action),
                ..
            } => action.bindings().outputs.values().any(|id| id == variable),
            Node::Call { outputs, .. } => outputs.values().any(|id| id == variable),
            _ => node
                .arms()
                .any(|(_, arm)| arm.iter().any(|n| writes(n, variable))),
        }
    }

    let (sequence, _) = draft.root().locate(consumer)?;
    let path = sequence
        .scope
        .iter()
        .map(|step| (&step.parent, Some(step.branch)));
    let mut nodes = draft.document().body();
    let mut writer = None;
    for (stop, branch) in path.chain([(consumer, None)]) {
        let at = nodes.iter().position(|n| n.id() == stop)?;
        for node in &nodes[..at] {
            if writes(node, variable) {
                if writer.is_some() || !matches!(node, Node::Action { .. } | Node::Call { .. }) {
                    return None;
                }
                writer = Some(node.id());
            }
        }
        if let Some(branch) = branch {
            // Even a write after the consumer can reach it on the next round.
            if branch == Branch::Body && writer.is_some() && writes(&nodes[at], variable) {
                return None;
            }
            nodes = nodes[at].branch(branch)?;
        }
    }
    writer
}

pub(super) fn saved_source(
    draft: &Draft,
    entry: &Entry,
    field: &Field,
    variable: &Variable,
    locale: Locale,
) -> Option<String> {
    let computed_path = read_text_path(entry, field)
        || excel_read_path(entry, field)
        || exists_or_info_path(entry, field);
    if !matches!(field.role, FieldRole::Input | FieldRole::VariableInput)
        || !(computed_path || source(entry, field) || entry.typed_pure_form())
    {
        return None;
    }
    let document = draft.document();
    let node = draft.selected.as_ref()?;
    let target = PriorTextTarget::Saved {
        workflow: document.id(),
        revision: document.revision(),
        node,
    };
    let eligible = if computed_path {
        draft
            .editor()
            .prior_produced_text_sources(target, entry.id, entry.version, field, None)
            .ok()?
    } else {
        pure::prior(draft, target, entry, field)
    };
    if !eligible.contains(&&variable.id) {
        return None;
    }
    let scope = field_anatomy::scope_label(variable.scope, locale)?;
    let origin = if loop_item(draft, &variable.id) {
        locale.label(LOOP_ITEM).to_owned()
    } else if let Some(writer) = prior_writer(draft, node, &variable.id)
        && let Some(row) = position(draft, writer)
    {
        locale.format(Pattern::StepPosition { row })
    } else {
        locale.label(RESULT).to_owned()
    };
    if computed_path || field.ty == FieldType::Any {
        Some(format!("{:?} · {scope} · {origin}", variable.ty))
    } else {
        Some(format!("{:?} · {scope} · {origin}", field.ty))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use serde_json::{Value, json};

    fn write(id: &str, to: &str) -> Value {
        json!({"id":id,"kind":"action","action":"text.trim","version":1,
            "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":" a "}}},
            "outputs":{"text":to}})
    }

    fn read() -> Value {
        json!({"id":"read","kind":"action","action":"text.trim","version":1,
            "inputs":{"text":{"kind":"variable","id":"prior"}},"outputs":{"text":"result"}})
    }

    fn branch(id: &str, yes: Value, no: Value) -> Value {
        json!({"id":id,"kind":"if","version":2,"condition":{"kind":"variable","id":"flag"},
            "then":yes,"else":no})
    }

    fn check(body: Value, row: Option<usize>) {
        let wire = json!({
            "schema_version":1,"workflow_id":"main","name":"Main","revision":1,
            "resources":[],"layout":{"positions":{}},"body":body,
            "variables":[
                {"id":"flag","name":"Flag","type":"Boolean","scope":"input"},
                {"id":"prior","name":"Prior","type":"Text","scope":"local"},
                {"id":"result","name":"Result","type":"Text","scope":"output"},
                {"id":"names","name":"Names","type":"List","scope":"local"},
                {"id":"item","name":"Item","type":"Text","scope":"local"}],
            "subflows":[{"id":"sub","name":"Sub","layout":{"positions":{}},
                "variables":[{"id":"made","name":"Made","type":"Text","scope":"output"}],
                "body":[write("inside","made")]}]
        });
        let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("editable source fixture");
        };
        let mut draft = Draft::new(flow);
        draft.selected = Some(Id::new("read").unwrap());
        let Some(Node::Action { action, .. }) = draft.selected_node() else {
            panic!()
        };
        let entry = crate::catalog::binding_entry(action).unwrap();
        let field = entry.fields().find(|f| source(entry, f)).unwrap();
        let variable = |id: &str| {
            draft
                .document()
                .variables()
                .iter()
                .find(|v| v.id.as_str() == id)
                .unwrap()
        };
        for locale in [Locale::En, Locale::Vi] {
            let origin = row.map_or_else(
                || locale.label(RESULT).to_owned(),
                |row| locale.format(Pattern::StepPosition { row }),
            );
            let scope = field_anatomy::scope_label(Scope::Local, locale).unwrap();
            assert_eq!(
                saved_source(&draft, entry, field, variable("prior"), locale),
                Some(format!("Text · {scope} · {origin}"))
            );
            assert!(saved_source(&draft, entry, field, variable("result"), locale).is_none());
        }
    }

    #[test]
    fn nested_consumer_never_names_a_later_writer() {
        let nested = branch(
            "branch",
            json!([write("first", "prior"), read()]),
            json!([]),
        );
        check(json!([nested, write("later", "prior")]), Some(2));
        let joined = branch(
            "branch",
            json!([write("left", "prior")]),
            json!([write("right", "prior")]),
        );
        let nested = branch("outer", json!([joined, read()]), json!([]));
        check(json!([nested, write("later", "prior")]), None);
    }

    #[test]
    fn earlier_control_and_call_writes_prevent_unique_attribution() {
        let first = write("first", "prior");
        let second = write("second", "prior");
        check(json!([first, read(), second]), Some(1));
        for step in [
            branch("branch", json!([second]), json!([])),
            json!({"id":"attempt","kind":"try","version":1,"attempts":1,"wait_seconds":0,
                "body":[],"catch":[second]}),
            json!({"id":"call","kind":"call","version":1,"subflow":"sub",
                "inputs":{},"outputs":{"made":"prior"}}),
        ] {
            check(json!([first, step, read()]), None);
        }
    }

    #[test]
    fn loop_writes_can_reach_a_consumer_on_the_next_iteration() {
        let list: Value =
            serde_json::from_str(include_str!("../../samples/start-list.lwflow")).unwrap();
        let split = &list["body"][0];
        let mut each = list["body"][1].clone();
        each["item"] = json!("item");
        let first = write("first", "prior");
        each["body"] = json!([read(), write("later", "prior")]);
        check(json!([split, first, each]), None);
        each["body"] = json!([write("second", "prior")]);
        check(json!([split, first, each, read()]), None);
    }
}
