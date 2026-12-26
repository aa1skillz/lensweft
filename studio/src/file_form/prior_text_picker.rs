//! Exact Runtime V1 authoring choices, not execution or a new BindingForm mode.
use super::*;
use lensweft_editor::PriorTextTarget;
pub(super) const RESULT: Msg = Msg::Source("Earlier step result", "Kết quả bước trước");
pub(super) const CHANGED: Msg = Msg::Source(
    "Choose an earlier Text result that is different from the destination.",
    "Chọn kết quả Text của bước trước khác với mục dữ liệu đích.",
);
pub(super) fn action(entry: &Entry) -> bool {
    matches!((entry.id, entry.version), ("text.trim" | "text.replace", 1))
}
pub(super) fn source(entry: &Entry, field: &Field) -> bool {
    action(entry)
        && field.role == FieldRole::Input
        && field.ty == FieldType::Text
        && field.key == "text"
        && entry
            .fields()
            .any(|canonical| std::ptr::eq(canonical, field))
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

impl Row {
    /// Offer loop items and earlier Text outputs as the path to read. Apply
    /// checks the choice again.
    pub(super) fn offer_computed_paths(
        &mut self,
        draft: &Draft,
        slot: &lensweft_editor::InsertionSlot,
        entry: &Entry,
        current: Option<&Bindings>,
        names: &HashMap<&str, usize>,
        locale: Locale,
    ) {
        if !is_read_path(entry, self.field) {
            return;
        }
        let document = draft.document();
        let target = match (current, draft.selected.as_ref()) {
            (None, _) => PriorTextTarget::Insert(slot),
            (Some(_), Some(node)) => PriorTextTarget::Saved {
                workflow: document.id(),
                revision: document.revision(),
                node,
            },
            (Some(_), None) => return,
        };
        let earlier = draft
            .editor()
            .prior_produced_text_sources(target, entry.id, entry.version, self.field, None)
            .unwrap_or_default();
        for variable in document.variables() {
            let item = loop_item(draft, &variable.id);
            if earlier.contains(&&variable.id) && (item || variable.scope == Scope::Output) {
                let origin = if item {
                    locale.label(LOOP_ITEM)
                } else {
                    locale.label(RESULT)
                };
                let caption = format!("{} · {origin}", variable_label(variable, names));
                self.choices.push((variable.id.clone(), caption));
            }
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
    let destination = form
        .rows
        .iter()
        .find(|row| row.field.role == FieldRole::Output && row.field.key == "text")
        .and_then(Row::selected)
        .map(|(id, _)| id);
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

pub(super) fn saved_source(
    draft: &Draft,
    entry: &Entry,
    field: &Field,
    variable: &Variable,
    locale: Locale,
) -> Option<String> {
    if !matches!(field.role, FieldRole::Input | FieldRole::VariableInput)
        || !(source(entry, field) || entry.typed_pure_form())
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
    let eligible = pure::prior(draft, target, entry, field);
    if !eligible.contains(&&variable.id) {
        return None;
    }
    let scope = field_anatomy::scope_label(variable.scope, locale)?;
    // Only attribute a unique, unconditional root writer. A join can have
    // more than one producer even when the editor proves availability.
    let mut writers = document.body().iter().take_while(|n| n.id()!=node).filter(|n| {
        matches!(n, Node::If { .. }) || matches!(n, Node::Action { action: Action::Catalog(a), .. } if a.bindings().outputs.values().any(|id| id == &variable.id))
    });
    let origin = if loop_item(draft, &variable.id) {
        locale.label(LOOP_ITEM).to_owned()
    } else if let Some(writer @ Node::Action { .. }) = writers.next()
        && writers.next().is_none()
        && let Some(row) = position(draft, writer.id())
    {
        locale.format(Pattern::StepPosition { row })
    } else {
        locale.label(RESULT).to_owned()
    };
    if field.ty == FieldType::Any {
        Some(format!("{:?} · {scope} · {origin}", variable.ty))
    } else {
        Some(format!("{:?} · {scope} · {origin}", field.ty))
    }
}
