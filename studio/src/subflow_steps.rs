//! A run names the steps inside a subflow. The user sees the step that calls it,
//! so what is said about such a step leads there.
use super::*;
use lensweft_editor::{Branch, WorkflowDocument};
use lensweft_runtime::runtime_v1::{Phase, RunReport};
use std::collections::{HashMap, HashSet, VecDeque};

/// The steps with everything inside their branches, in the order that they run.
pub(super) fn all(body: &[Node]) -> Vec<&Node> {
    let mut all = Vec::new();
    let mut pending: Vec<_> = body.iter().rev().collect();
    while let Some(node) = pending.pop() {
        all.push(node);
        let arms: Vec<_> = node.arms().map(|(_, nodes)| nodes).collect();
        pending.extend(arms.into_iter().rev().flat_map(|nodes| nodes.iter().rev()));
    }
    all
}

/// The steps of the workflow itself that call the subflow with this step, in
/// their order. Empty for a step of the workflow itself.
pub(super) fn calls_of(draft: &Draft, wanted: &Id) -> Vec<Id> {
    let document = draft.document();
    if document.subflows().is_empty() || draft.node(wanted).is_some() {
        return Vec::new();
    }
    let leads = leads(document, wanted);
    let own = all(document.body()).into_iter();
    let own = own.filter(|node| calls(node, &leads));
    own.map(|node| node.id().clone()).collect()
}

fn calls(node: &Node, leads: &HashSet<Id>) -> bool {
    matches!(node, Node::Call { subflow, .. } if leads.contains(subflow))
}

/// The subflows that hold this step, themselves or by a call.
fn leads(document: &WorkflowDocument, wanted: &Id) -> HashSet<Id> {
    // A subflow calls only those before it, so one look at each is enough,
    // however often they call each other.
    let mut leads = HashSet::new();
    for subflow in document.subflows() {
        let mut inside = all(subflow.document.body()).into_iter();
        if inside.any(|node| node.id() == wanted || calls(node, &leads)) {
            leads.insert(subflow.document.id().clone());
        }
    }
    leads
}

/// The place, from 1, of the step in this subflow that is this one or calls it.
pub(super) fn place_inside(
    document: &WorkflowDocument,
    subflow: &WorkflowDocument,
    wanted: &Id,
) -> Option<usize> {
    let leads = leads(document, wanted);
    let mut inside = all(subflow.body()).into_iter();
    let at = inside.position(|node| node.id() == wanted || calls(node, &leads))?;
    Some(at + 1)
}

/// The step of a subflow in which a run ended badly, before `seen` puts the
/// step that called it in its place.
pub(super) fn ended_inside(draft: &Draft, report: &RunReport) -> Option<Id> {
    use lensweft_runtime::runtime_v1::Terminal;
    if matches!(
        report.terminal,
        Terminal::Succeeded | Terminal::WorkflowStopped
    ) {
        return None;
    }
    let last = report.events.last().map(|event| &event.node);
    let step = report.rejected_node.as_ref().or(last)?;
    draft.node(step).is_none().then(|| step.clone())
}

/// Every step that a run can come to, those of the subflows that it calls
/// included.
pub(super) fn reached(draft: &Draft) -> Vec<&Node> {
    let document = draft.document();
    let mut steps = all(document.body());
    let mut at = 0;
    let mut seen = HashSet::new();
    while let Some(node) = steps.get(at) {
        at += 1;
        let Node::Call { subflow, .. } = node else {
            continue;
        };
        let mut known = document.subflows().iter();
        let called = known.find(|one| one.document.id() == subflow);
        if let Some(called) = called.filter(|_| seen.insert(subflow)) {
            steps.extend(all(called.document.body()));
        }
    }
    steps
}

/// The report in the steps that the user sees. What a subflow did inside is the
/// work of the step that called it.
pub(super) fn seen(draft: &Draft, mut report: RunReport) -> RunReport {
    if draft.document().subflows().is_empty() {
        return report;
    }
    // Several steps can call one subflow. The events say which call a step
    // inside belongs to: the one that began and has not come to its end.
    let mut calling: Option<Id> = None;
    // Of each Try the call in its last failure, and of each step the call for
    // every time that it was done, for the entries of the log.
    let mut failed: HashMap<Id, Option<Id>> = HashMap::new();
    let mut done: HashMap<Id, VecDeque<Id>> = HashMap::new();
    let mut own = Vec::with_capacity(report.events.len());
    for event in std::mem::take(&mut report.events) {
        let went_on = matches!(event.phase, Phase::Selected(Branch::Catch))
            || matches!(event.phase, Phase::Attempt { number, .. } if number > 1);
        if went_on {
            failed.insert(event.node.clone(), calling.clone());
        }
        let Some(node) = draft.node(&event.node) else {
            if let Some(call) = calling.as_ref().filter(|_| event.phase == Phase::Completed) {
                let times = done.entry(event.node).or_default();
                times.push_back(call.clone());
            }
            continue;
        };
        // A step of the workflow itself is the end of a call that failed.
        let begins = matches!(node, Node::Call { .. }) && event.phase == Phase::Started;
        calling = begins.then(|| event.node.clone());
        own.push(event);
    }
    report.events = own;
    let first = |node: &Id| calls_of(draft, node).into_iter().next();
    if let Some(node) = &report.rejected_node
        && let calls = calls_of(draft, node)
        && let Some(only) = calls.first()
    {
        // A limit of the whole run names a loop, which can be in an earlier call.
        let mut began = report.events.iter().rev().map(|event| &event.node);
        let call = began.find(|node| calls.contains(node)).unwrap_or(only);
        report.rejected_node = Some(call.clone());
        // It is a name inside the subflow.
        report.refused_variable = None;
    }
    for caught in &mut report.caught {
        let call = failed.remove(&caught.node).flatten().or(calling.clone());
        if let Some(only) = first(&caught.step) {
            caught.step = call.clone().unwrap_or(only);
            caught.refused_variable = None;
        }
        if let Some(only) = first(&caught.node) {
            caught.node = call.unwrap_or(only);
        }
    }
    for entry in &mut report.log.entries {
        if let Some(only) = first(&entry.node) {
            let call = done.get_mut(&entry.node).and_then(VecDeque::pop_front);
            entry.node = call.or(calling.clone()).unwrap_or(only);
        }
    }
    report
}

#[cfg(test)]
#[path = "subflow_steps_test.rs"]
mod tests;
