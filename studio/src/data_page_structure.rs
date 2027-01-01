use super::*;
/// Rebuilt only on document or run changes. An item is the loop's row number,
/// not a Record. Its cells are separate stable Text variables.
#[derive(Default)]
pub(super) struct Structure {
    pub(super) loops: HashMap<Id, LoopRow>,
    pub(super) parents: HashMap<Id, Id>,
    pub(super) order: Vec<(Part, usize)>,
}

pub(super) struct LoopRow {
    pub(super) source: String,
    inside: HashSet<Id>,
    pub(super) fields: Vec<Id>,
    pub(super) samples: HashMap<Id, String>,
}

impl Structure {
    pub(super) fn new(draft: &Draft, report: Option<&RunReport>) -> Self {
        let document = draft.document();
        let vars = document.variables();
        let by_id: HashMap<_, _> = vars.iter().enumerate().map(|(i, v)| (&v.id, i)).collect();
        let mut shape = Self::default();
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
                    && let Some(at) = names.iter().position(|n| n == name)
                    && names.iter().filter(|n| *n == name).count() == 1
                    && let Some(value) = rows.first().and_then(|r| r.get(at))
                {
                    samples.insert(cell.item.clone(), run_results::excerpt(value, false));
                }
            }
            shape.loops.insert(
                item.clone(),
                LoopRow {
                    inside,
                    fields: cells.iter().map(|c| c.item.clone()).collect(),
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
