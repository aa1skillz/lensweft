use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, MAX_WORKFLOW_BYTES},
    Binding, Command, EditorSession, Id, Node, TextField,
};
use lensweft_runtime::simulation::{Outcome, Plan, Problem, Status};
use lensweft_wait::{Deadline, StopSignal};
use serde_json::{json, Value};
use std::{io::Read, time::Duration};

pub(super) type Result<T> = std::result::Result<T, &'static str>;

// The ordinal belongs to this input only. Keep stable IDs for all edits and trace
// joins, not labels, user-supplied strings, execution order or mutable positions.
struct Entry<'a> {
    id: &'a Id,
    condition: Option<bool>,
    via: Option<(usize, bool)>,
}

fn index<'a>(
    body: &'a [Node],
    via: Option<(usize, bool)>,
    entries: &mut Vec<Entry<'a>>,
) -> Result<()> {
    for node in body {
        let parent = entries.len();
        match node {
            Node::If {
                id,
                condition,
                then_body,
                else_body,
            } => {
                entries.push(Entry {
                    id,
                    condition: Some(*condition),
                    via,
                });
                index(then_body, Some((parent, true)), entries)?;
                index(else_body, Some((parent, false)), entries)?;
            }
            Node::Action { id, .. } => entries.push(Entry {
                id,
                condition: None,
                via,
            }),
            // Even if the plan ever expands, this legacy index must not
            // register or traverse a typed condition as a Boolean toggle.
            Node::Control { .. }
            | Node::IfV2 { .. }
            | Node::ForEach { .. }
            | Node::Try { .. }
            | Node::Call { .. } => return Err("action unsupported in simulation"),
        }
    }
    Ok(())
}

fn message(problems: Vec<Problem>) -> &'static str {
    let Some(first) = problems.first() else {
        return "invalid draft";
    };
    match first {
        Problem::Empty => "empty draft",
        Problem::Blank(_) => "blank Log message",
        // Keep the first blocker in document order. Combine Source and Find
        // only on that node; never put draft strings or identifiers in stderr.
        Problem::BlankInput(node, field) => {
            let both = problems.iter().any(|problem| {
                matches!(problem, Problem::BlankInput(id, other) if id == node && other != field)
            });
            match (field, both) {
                (_, true) => "enter non-blank Source text and at least one character in Find; action unsupported in simulation",
                (TextField::Source, false) => "enter non-blank Source text; action unsupported in simulation",
                (TextField::Find, false) => "enter at least one character in Find; action unsupported in simulation",
            }
        }
        Problem::Unsupported(..) => "action unsupported in simulation",
        Problem::TooManyNodes(_) => "simulation node limit exceeded",
        Problem::TooMuchText(_) => "simulation text limit exceeded",
    }
}

fn branch(condition: bool) -> &'static str {
    if condition {
        "then"
    } else {
        "else"
    }
}

fn trace(
    plan: Plan,
    entries: &[Entry<'_>],
    stop: &StopSignal,
    deadline: Deadline,
) -> Result<Vec<(usize, &'static str)>> {
    let mut run = plan.start(stop);
    loop {
        if deadline.remaining().is_zero() {
            return Err("time limit exceeded");
        }
        match run.advance() {
            Status::Running => continue,
            Status::Complete => break,
            Status::Stopped => return Err("stopped"),
            Status::TimedOut => return Err("time limit exceeded"),
        }
    }
    run.results()
        .iter()
        .map(|step| {
            let position = entries
                .iter()
                .position(|e| *e.id == step.id)
                .ok_or("unrecognized step")?;
            let result = match step.outcome {
                Outcome::Message(_) => "masked-log",
                Outcome::Branch(condition) => branch(condition),
            };
            Ok((position + 1, result))
        })
        .collect()
}

pub(super) fn preview(input: impl Read, target: Option<usize>, stop: &StopSignal) -> Result<Value> {
    let mut bytes = Vec::new();
    input
        .take(MAX_WORKFLOW_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "cannot read input")?;
    if bytes.len() > MAX_WORKFLOW_BYTES {
        return Err("draft too large");
    }
    // Both runs share one outer budget. No counterfactual can extend it.
    let deadline = Deadline::after(Duration::from_secs(30)).map_err(|_| "invalid time limit")?;
    let OpenedWorkflow::Editable(draft) = decode(&bytes).map_err(|_| "invalid draft")? else {
        return Err("read-only draft");
    };
    let source = draft.editor().document();
    let plan = Plan::validate_all(source, &[]).map_err(message)?;
    // Index only after validation has bounded both branches and literal text.
    let mut entries = Vec::new();
    index(source.body(), None, &mut entries)?;
    let baseline = trace(plan, &entries, stop, deadline)?;
    let inactive: Vec<_> = (1..=entries.len())
        .filter(|n| !baseline.iter().any(|(i, _)| i == n))
        .collect();
    let mut report = json!({
        "mode": "simulation", "grants": false, "revision": source.revision().to_string(),
        "trace": baseline, "inactive": inactive,
    });

    if let Some(target) = target {
        let mut entry = entries
            .get(target.checked_sub(1).ok_or("target outside draft")?)
            .ok_or("target outside draft")?;
        let mut changes = Vec::new();
        while let Some((parent, required)) = entry.via {
            entry = &entries[parent];
            if entry.condition != Some(required) {
                changes.push((parent, required));
            }
        }
        // Flip only the mismatched ancestors on a disposable typed editor. The
        // target itself and conditions outside its route retain their values.
        let mut alternate = EditorSession::new(source.clone());
        let mut edits = Vec::new();
        for (parent, required) in changes.into_iter().rev() {
            alternate
                .dispatch(Command::SetBinding {
                    workflow: source.id().clone(),
                    revision: alternate.document().revision(),
                    node_id: entries[parent].id.clone(),
                    binding: Binding::Condition(required),
                })
                .map_err(|_| "counterfactual edit refused")?;
            edits.push((parent + 1, branch(required)));
        }
        let plan = Plan::validate_all(alternate.document(), &[]).map_err(message)?;
        let after = trace(plan, &entries, stop, deadline)?;
        if !after.iter().any(|&(i, _)| i == target) {
            return Err("target not reached");
        }
        let added: Vec<_> = after
            .iter()
            .filter_map(|(n, _)| inactive.contains(n).then_some(n))
            .collect();
        let removed: Vec<_> = baseline
            .iter()
            .filter_map(|(n, _)| (!after.iter().any(|(i, _)| i == n)).then_some(n))
            .collect();
        report["what_if"] = json!({
            "target": target, "set": edits, "trace": after, "added": added, "removed": removed,
        });
    }
    stop.control().check().map_err(|_| "stopped")?;
    if deadline.remaining().is_zero() {
        return Err("time limit exceeded");
    }
    Ok(report)
}
