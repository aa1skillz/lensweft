//! The table that is open when a run has ended: the one that was made last.
use super::*;
use lensweft_editor::{Scope, WorkflowDocument};

/// Its place among the outputs. The last writer counts, even if an earlier step
/// wrote a named Output. Within a step a declared Output goes first, then its
/// first table. A card that runs a subflow gives its tables in the order in
/// which the steps inside wrote them, so there the steps inside count: what
/// opens is the same as when they stood in the workflow themselves.
pub(super) fn table(draft: &Draft, report: &RunReport) -> Option<usize> {
    let document = draft.document();
    let explicit: HashSet<_> = document
        .variables()
        .iter()
        .filter(|variable| variable.scope == Scope::Output)
        .map(|variable| &variable.id)
        .collect();
    let mut steps = HashMap::new();
    let mut writers = HashMap::new();
    let mut before: Option<(&Id, Vec<&Id>, usize)> = None;
    for (at, table) in report.tables.iter().enumerate() {
        if table.overwritten_in_loop {
            continue;
        }
        let inside = writer_inside(document, document, &table.node, &table.output);
        let group = match before {
            Some((node, last, group)) if *node == table.node => group + usize::from(last != inside),
            _ => 0,
        };
        steps.insert(&table.node, at);
        writers.insert(&table.output, (&table.node, group));
        before = Some((&table.node, inside, group));
    }
    let tables = { report.outputs.iter().enumerate() }
        .filter(|(_, (_, value))| matches!(value, Value::Table(_)));
    tables
        .max_by_key(|(at, (id, _))| {
            let step = { writers.get(id) }.map(|(node, group)| (steps[node], *group));
            // Fall back to output order when there is no table provenance.
            let order = match step {
                Some(_) => report.outputs.len() - at,
                None => *at,
            };
            (step, explicit.contains(id), order)
        })
        .map(|(at, _)| at)
}

/// The step that writes this result last in what `step` runs, and in what that
/// one runs. Empty for a step that runs no subflow.
fn writer_inside<'a>(
    root: &'a WorkflowDocument,
    document: &'a WorkflowDocument,
    step: &Id,
    result: &Id,
) -> Vec<&'a Id> {
    let steps = subflow_steps::all(document.body());
    let call = steps.into_iter().find(|node| node.id() == step);
    let Some(Node::Call {
        subflow, outputs, ..
    }) = call
    else {
        return Vec::new();
    };
    let port = outputs.iter().find(|(_, given)| *given == result);
    let (Some((port, _)), Some(called)) = (port, root.subflow(subflow)) else {
        return Vec::new();
    };
    let uses = data_page::uses(&called.document);
    let Some(writer) = { uses.get(port) }.and_then(|uses| uses.writers.last().copied()) else {
        return Vec::new();
    };
    let mut path = vec![writer.id()];
    path.extend(writer_inside(root, &called.document, writer.id(), port));
    path
}
