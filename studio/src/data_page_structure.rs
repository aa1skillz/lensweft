use super::*;
/// Rebuilt only on document or run changes. An item is the loop's row number,
/// not a Record. Its cells are separate stable Text variables.
#[derive(Default)]
pub(super) struct Structure {
    pub(super) loops: HashMap<Id, LoopRow>,
    pub(super) parents: HashMap<Id, Id>,
    pub(super) columns: HashMap<Id, Vec<String>>,
    pub(super) order: Vec<(Part, usize)>,
}

pub(super) struct LoopRow {
    pub(super) source: String,
    inside: HashSet<Id>,
    pub(super) fields: Vec<Id>,
    pub(super) masked: HashSet<Id>,
    pub(super) samples: HashMap<Id, String>,
}

impl Structure {
    pub(super) fn new(draft: &Draft, report: Option<&RunReport>, locale: Locale) -> Self {
        let document = draft.document();
        let vars = document.variables();
        let by_id: HashMap<_, _> = vars.iter().enumerate().map(|(i, v)| (&v.id, i)).collect();
        let mut shape = Self::default();
        if let Some(report) = report {
            for var in vars.iter().filter(|v| v.ty == Scalar::DataTable) {
                let names = if let Some(names) = results::all_column_names(report, &var.id) {
                    names.into_iter().map(str::to_lowercase).collect()
                } else if let Some((_, Value::Table(table))) =
                    report.outputs.iter().find(|(id, _)| id == &var.id)
                {
                    table.columns().map(|c| c.name.to_lowercase()).collect()
                } else if let Some(Cells::Few { names, .. }) = results::first_cells(report, &var.id)
                {
                    names.iter().map(|s| s.to_lowercase()).collect()
                } else {
                    continue;
                };
                shape.columns.insert(var.id.clone(), names);
            }
        }
        let mut stack: Vec<_> = document.body().iter().collect();
        while let Some(node) = stack.pop() {
            stack.extend(node.arms().flat_map(|(_, arm)| arm));
            let Node::ForEach {
                item,
                items,
                cells,
                body,
                ..
            } = node
            else {
                continue;
            };
            if cells.is_empty() {
                continue;
            }
            let mut inside = HashSet::new();
            let mut nested: Vec<_> = body.iter().collect();
            while let Some(child) = nested.pop() {
                inside.insert(child.id().clone());
                nested.extend(child.arms().flat_map(|(_, arm)| arm));
            }
            let mut samples = HashMap::new();
            let first = report.and_then(|r| results::first_cells(r, items));
            for cell in cells {
                shape.parents.insert(cell.item.clone(), item.clone());
                if let Some(Cells::Few { names, rows }) = &first
                    && let Some(name) = cell.column.saved_name()
                    && !sensitive(name)
                    && !sensitive(&vars[by_id[items]].name)
                    && !sensitive(&vars[by_id[&cell.item]].name)
                    && let Some(at) = names.iter().position(|n| n == name)
                    && names.iter().filter(|n| *n == name).count() == 1
                    && let Some(value) = rows.first().and_then(|r| r.get(at))
                {
                    samples.insert(cell.item.clone(), safe_excerpt(value, locale));
                }
            }
            shape.loops.insert(
                item.clone(),
                LoopRow {
                    inside,
                    fields: cells.iter().map(|c| c.item.clone()).collect(),
                    masked: cells
                        .iter()
                        .filter(|c| {
                            sensitive(&vars[by_id[items]].name)
                                || sensitive(&vars[by_id[&c.item]].name)
                                || c.column.saved_name().is_some_and(sensitive)
                        })
                        .map(|c| c.item.clone())
                        .collect(),
                    samples,
                    source: vars[by_id[items]].name.clone(),
                },
            );
        }
        for (part, var) in listed(draft) {
            if shape.parents.contains_key(&var.id) {
                continue;
            }
            shape.order.push((part, by_id[&var.id]));
            if let Some(row) = shape.loops.get(&var.id) {
                for field in &row.fields {
                    shape.order.push((part, by_id[field]));
                }
            }
        }
        shape
    }
}

impl Page {
    pub(super) fn column_hit(&self, id: &Id, query: &str) -> bool {
        !query.is_empty()
            && self
                .structure
                .columns
                .get(id)
                .is_some_and(|cols| cols.iter().any(|c| c.contains(query)))
    }

    pub(super) fn loop_open(&self, id: &Id, draft: &Draft) -> bool {
        let Some(row) = self.structure.loops.get(id) else {
            return false;
        };
        if let Some((step, open)) = self.folds.get(id)
            && *step == draft.selected
        {
            return *open;
        }
        draft
            .selected
            .as_ref()
            .is_some_and(|step| row.inside.contains(step))
    }
}
