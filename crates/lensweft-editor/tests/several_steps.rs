//! Several steps at once: removed, moved and copied in one edit with one Undo.
use lensweft_editor::{
    workflow::{decode, DraftEditError, OpenedWorkflow, WorkflowDraft},
    BranchStep, Command, CopiedSteps, EditError, Id, InsertionSlot, Variable,
};
use serde_json::{json, Value};

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn trim(name: &str, from: &str, to: &str) -> Value {
    json!({
        "kind": "action", "id": name, "action": "text.trim", "version": 1,
        "inputs": {"text": {"kind": "variable", "id": from}}, "outputs": {"text": to}
    })
}

/// first -> second -> third, each reading what the one before it gives.
fn draft() -> WorkflowDraft {
    let local =
        |id: &str, name: &str| json!({"id": id, "name": name, "type": "Text", "scope": "local"});
    let mut named = trim("second", "a", "b");
    named["label"] = json!("My second step");
    let wire = json!({
        "schema_version": 1, "workflow_id": "wf", "name": "Several steps", "revision": 1,
        "resources": [], "subflows": [],
        "layout": {"positions": {"second": {"x": 1, "y": 2}}},
        "variables": [
            {"id": "start", "name": "Start", "type": "Text", "scope": "input"},
            local("a", "A"), local("b", "B"), local("c", "C")
        ],
        "body": [trim("first", "start", "a"), named, trim("third", "b", "c"), trim("free", "start", "c")]
    });
    let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("editable")
    };
    draft
}

/// What the draft says. Its bytes open again as the same document.
fn wire(draft: &WorkflowDraft) -> Value {
    let OpenedWorkflow::Editable(again) = decode(&draft.to_bytes().unwrap()).unwrap() else {
        panic!("it opens for editing");
    };
    assert_eq!(again.editor().document(), draft.editor().document());
    serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap()
}

fn order(draft: &WorkflowDraft) -> Vec<String> {
    let body = draft.editor().document().body();
    body.iter().map(|node| node.id().as_str().into()).collect()
}

fn slot(draft: &WorkflowDraft, left: Option<&str>, right: Option<&str>) -> InsertionSlot {
    let document = draft.editor().document();
    InsertionSlot {
        workflow: document.id().clone(),
        revision: document.revision(),
        scope: Vec::new(),
        left: left.map(id),
        right: right.map(id),
    }
}

fn delete(draft: &mut WorkflowDraft, nodes: &[&str]) -> Result<(), DraftEditError> {
    let document = draft.editor().document();
    let command = Command::DeleteSteps {
        workflow: document.id().clone(),
        revision: document.revision(),
        scope: Vec::new(),
        nodes: nodes.iter().copied().map(id).collect(),
    };
    draft.dispatch_step_edit(command)
}

fn paste(
    draft: &mut WorkflowDraft,
    steps: &CopiedSteps,
    slot: InsertionSlot,
    tag: &str,
) -> Result<(), DraftEditError> {
    let fresh = |old: &Id| id(&format!("{tag}_{}", old.as_str()));
    let document = draft.editor().document();
    let locals = steps.declares(document).into_iter().map(|old| {
        let new = Variable {
            id: fresh(&old.id),
            name: format!("{} {tag}", old.name),
            ..old.clone()
        };
        (old.id.clone(), new)
    });
    let command = Command::InsertSteps {
        slot,
        steps: Box::new(steps.clone()),
        nodes: steps.ids().map(|old| (old.clone(), fresh(old))).collect(),
        locals: locals.collect(),
    };
    draft.dispatch_step_edit(command)
}

#[test]
fn several_steps_go_and_come_back_as_one_edit() {
    let mut draft = draft();
    let before = wire(&draft);
    delete(&mut draft, &["third", "second"]).unwrap();
    assert_eq!(order(&draft), ["first", "free"]);
    assert_eq!(wire(&draft)["layout"]["positions"], json!({}));

    draft.dispatch(Command::Undo).unwrap();
    let mut back = wire(&draft);
    back["revision"] = before["revision"].clone();
    assert_eq!(back, before, "names and places come back too");
    assert!(!draft.editor().can_undo());

    draft.redo().unwrap();
    assert_eq!(order(&draft), ["first", "free"]);
}

#[test]
fn a_step_that_still_needs_a_result_keeps_the_whole_group() {
    let mut draft = draft();
    let before = draft.to_bytes().unwrap();
    let refused = delete(&mut draft, &["first", "free"]).unwrap_err();
    assert_eq!(
        refused,
        DraftEditError::Edit(EditError::UnavailableBinding {
            node: id("second"),
            variable: id("a")
        })
    );
    let gap = slot(&draft, None, Some("first"));
    let nodes = vec![id("second"), id("third")];
    assert!(draft
        .dispatch(Command::MoveSteps { slot: gap, nodes })
        .is_err());
    assert_eq!(draft.to_bytes().unwrap(), before, "nothing is half done");
    assert!(!draft.editor().can_undo());
}

#[test]
fn steps_that_are_apart_come_together_in_their_order() {
    let mut draft = draft();
    let gap = slot(&draft, Some("second"), Some("third"));
    let nodes = vec![id("free"), id("first")];
    // The first step may not go behind the one that reads it.
    assert!(draft
        .dispatch(Command::MoveSteps { slot: gap, nodes })
        .is_err());
    let gap = slot(&draft, None, Some("first"));
    let nodes = vec![id("free"), id("first")];
    draft
        .dispatch(Command::MoveSteps { slot: gap, nodes })
        .unwrap();
    assert_eq!(order(&draft), ["first", "free", "second", "third"]);
    wire(&draft);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(order(&draft), ["first", "second", "third", "free"]);
    // A gap beside them all changes nothing and needs no Undo.
    let gap = slot(&draft, Some("second"), Some("third"));
    let nodes = vec![id("first"), id("second")];
    draft
        .dispatch(Command::MoveSteps { slot: gap, nodes })
        .unwrap();
    assert!(!draft.editor().can_undo());
}

#[test]
fn copies_have_their_own_results_and_keep_their_names() {
    let mut draft = draft();
    let steps = draft.copy_steps(&[], &[id("second"), id("first")]).unwrap();
    assert_eq!(steps.len(), 2);
    let gap = slot(&draft, Some("free"), None);
    paste(&mut draft, &steps, gap, "new").unwrap();
    assert_eq!(
        order(&draft),
        [
            "first",
            "second",
            "third",
            "free",
            "new_first",
            "new_second"
        ]
    );
    let now = wire(&draft);
    // Only the group works with A. B is read outside, so it stays the same one.
    assert_eq!(now["body"][4]["outputs"]["text"], "new_a");
    assert_eq!(now["body"][5]["inputs"]["text"]["id"], "new_a");
    assert_eq!(now["body"][5]["outputs"]["text"], "b");
    assert_eq!(now["body"][5]["label"], "My second step");

    for _ in 0..2 {
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(order(&draft).len(), 4);
        assert_eq!(wire(&draft)["variables"].as_array().unwrap().len(), 4);
        draft.redo().unwrap();
        let restored = wire(&draft);
        assert_eq!(restored["body"], now["body"]);
        assert_eq!(restored["variables"], now["variables"]);
    }
}

#[test]
fn what_is_cut_is_put_back_with_its_results_and_its_name() {
    let mut draft = draft();
    let nodes = [id("second"), id("third")];
    let steps = draft.copy_steps(&[], &nodes).unwrap();
    delete(&mut draft, &["second", "third"]).unwrap();
    let gap = slot(&draft, Some("first"), Some("free"));
    paste(&mut draft, &steps, gap, "back").unwrap();
    let now = wire(&draft);
    assert_eq!(now["body"][1]["outputs"]["text"], "b");
    assert_eq!(now["body"][1]["label"], "My second step");
    assert_eq!(now["variables"].as_array().unwrap().len(), 4);
}

#[test]
fn copies_are_refused_where_they_mean_nothing() {
    let mut draft = draft();
    let steps = draft.copy_steps(&[], &[id("third")]).unwrap();
    let before = draft.to_bytes().unwrap();
    // Nothing has made B at the start.
    let gap = slot(&draft, None, Some("first"));
    assert!(paste(&mut draft, &steps, gap, "early").is_err());
    // A copy needs an ID of its own.
    let command = Command::InsertSteps {
        slot: slot(&draft, Some("free"), None),
        steps: Box::new(steps.clone()),
        nodes: vec![(id("third"), id("first"))],
        locals: Vec::new(),
    };
    assert!(draft.dispatch(command).is_err());
    assert_eq!(draft.to_bytes().unwrap(), before);

    let nowhere = [BranchStep {
        parent: id("first"),
        branch: lensweft_editor::Branch::Then,
    }];
    assert!(draft.copy_steps(&nowhere, &[id("third")]).is_err());
    assert!(draft.copy_steps(&[], &[id("missing")]).is_err());
    assert!(draft.copy_steps(&[], &[]).is_err());
}

#[test]
fn a_step_gets_a_name_of_its_own_with_one_undo() {
    let mut draft = draft();
    let rename = |draft: &mut WorkflowDraft, step: &str, label: Option<&str>| {
        let document = draft.editor().document();
        let command = Command::RenameStep {
            workflow: document.id().clone(),
            revision: document.revision(),
            node_id: id(step),
            label: label.map(str::to_owned),
        };
        draft.dispatch_step_edit(command)
    };
    let before = wire(&draft);
    rename(&mut draft, "first", Some("  Clean the names ")).unwrap();
    assert_eq!(draft.node_label(&id("first")), Some("Clean the names"));
    rename(&mut draft, "second", None).unwrap();
    assert_eq!(draft.node_label(&id("second")), None);
    // The same name again is no edit.
    let depth = draft.editor().undo_depth();
    rename(&mut draft, "first", Some("Clean the names")).unwrap();
    assert_eq!(draft.editor().undo_depth(), depth);

    let slot = draft.editor().document().revision();
    draft
        .dispatch_step_edit(Command::DeleteSteps {
            workflow: id("wf"),
            revision: slot,
            scope: Vec::new(),
            nodes: vec![id("free")],
        })
        .unwrap();
    for _ in 0..2 {
        draft.dispatch(Command::Undo).unwrap();
    }
    assert_eq!(draft.node_label(&id("second")), Some("My second step"));
    draft.redo().unwrap();
    assert_eq!(draft.node_label(&id("second")), None);
    for _ in 0..2 {
        draft.dispatch(Command::Undo).unwrap();
    }
    let mut after = wire(&draft);
    after["revision"] = before["revision"].clone();
    assert_eq!(after, before);
    assert!(rename(&mut draft, "nobody", Some("x")).is_err());
}

#[test]
fn a_name_and_a_path_that_are_too_long_for_the_file_change_nothing() {
    use lensweft_editor::{workflow::MAX_WORKFLOW_BYTES, Action, Binding, Bindings, Input};
    let mut seed = json!({
        "schema_version":1,"workflow_id":"wf","name":"","revision":7,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[{"id":"rows","name":"Rows","type":"DataTable","scope":"local"}],
        "body":[{"id":"read","kind":"action","action":"csv.read","version":1,
            "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":"a.csv"}}},
            "outputs":{"table":"rows"}}]
    });
    let open = |seed: &Value| {
        let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(seed).unwrap()).unwrap()
        else {
            panic!("it opens for editing");
        };
        draft
    };
    let compact = serde_json::to_vec(&wire(&open(&seed))).unwrap().len();
    seed["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - compact - 2));
    let mut draft = open(&seed);
    let (before, history) = (draft.to_bytes().unwrap(), draft.editor().history_state());
    let long = "x".repeat(100);
    let bindings = Bindings {
        inputs: [("path".into(), Input::FilePath(long.as_str().into()))].into(),
        outputs: [("table".into(), id("rows"))].into(),
    };
    let Ok(Action::Catalog(node)) = Action::catalog("csv.read", 1, bindings) else {
        panic!("a step of the catalog");
    };
    for command in [
        Command::RenameStep {
            workflow: id("wf"),
            revision: 7,
            node_id: id("read"),
            label: Some(long.clone()),
        },
        Command::SetBinding {
            workflow: id("wf"),
            revision: 7,
            node_id: id("read"),
            binding: Binding::Catalog(node),
        },
    ] {
        let refused = draft.dispatch_step_edit(command).unwrap_err();
        assert_eq!(refused, DraftEditError::WireTooLarge);
        assert_eq!(draft.to_bytes().unwrap(), before);
        assert_eq!(draft.editor().history_state(), history);
    }
}

/// head -> gate { yes: [one -> two], no: [other] } -> tail. Every step reads the
/// input, except for `two`, which reads what `one` gives.
fn branches() -> WorkflowDraft {
    let local =
        |id: &str| json!({"id": id, "name": id.to_uppercase(), "type": "Text", "scope": "local"});
    let gate = json!({
        "kind": "if", "version": 2, "id": "gate",
        "condition": {"kind": "literal", "value": {"type": "Boolean", "value": true}},
        "then": [trim("one", "start", "a"), trim("two", "a", "b")],
        "else": [trim("other", "start", "c")]
    });
    let wire = json!({
        "schema_version": 1, "workflow_id": "wf", "name": "Branches", "revision": 1,
        "resources": [], "subflows": [], "layout": {"positions": {}},
        "variables": [
            {"id": "start", "name": "Start", "type": "Text", "scope": "input"},
            local("a"), local("b"), local("c"), local("d"), local("e")
        ],
        "body": [trim("head", "start", "d"), gate, trim("tail", "start", "e")]
    });
    let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("editable")
    };
    draft
}

/// The steps of the workflow, of Then and of Else.
fn arms(draft: &WorkflowDraft) -> [Vec<String>; 3] {
    let now = wire(draft);
    let names = |steps: &Value| {
        let steps = steps.as_array().unwrap().iter();
        steps
            .map(|one| one["id"].as_str().unwrap().into())
            .collect()
    };
    let gate = now["body"].as_array().unwrap().iter();
    let gate = gate.clone().find(|one| one["id"] == "gate").unwrap();
    [
        names(&now["body"]),
        names(&gate["then"]),
        names(&gate["else"]),
    ]
}

fn inside(
    draft: &WorkflowDraft,
    branch: lensweft_editor::Branch,
    left: Option<&str>,
    right: Option<&str>,
) -> InsertionSlot {
    InsertionSlot {
        scope: vec![BranchStep {
            parent: id("gate"),
            branch,
        }],
        ..slot(draft, left, right)
    }
}

#[test]
fn steps_move_to_another_branch_and_out_of_it_with_one_undo() {
    use lensweft_editor::Branch::{Else, Then};
    let mut draft = branches();
    let before = arms(&draft);
    let mut go = |to: &dyn Fn(&WorkflowDraft) -> InsertionSlot, nodes: &[&str]| {
        let slot = to(&draft);
        let nodes = nodes.iter().copied().map(id).collect();
        draft
            .dispatch_step_edit(Command::MoveSteps { slot, nodes })
            .unwrap();
        let after = arms(&draft);
        assert_eq!(draft.editor().undo_depth(), 1);
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(arms(&draft), before);
        after.map(|steps| steps.join(" "))
    };
    assert_eq!(
        go(&|d| inside(d, Else, Some("other"), None), &["two", "one"]),
        ["head gate tail", "", "other one two"]
    );
    assert_eq!(
        go(&|d| slot(d, Some("gate"), Some("tail")), &["one", "two"]),
        ["head gate one two tail", "", "other"]
    );
    // From everywhere into one place, also beside a step that goes too.
    assert_eq!(
        go(
            &|d| inside(d, Then, Some("one"), Some("two")),
            &["tail", "head", "other", "one"]
        ),
        ["gate", "head one other tail two", ""]
    );
    assert_eq!(
        go(&|d| slot(d, Some("head"), Some("gate")), &["head", "other"]),
        ["head other gate tail", "one two", ""]
    );
}

#[test]
fn a_step_does_not_go_into_itself_and_a_refusal_changes_nothing() {
    use lensweft_editor::Branch::{Else, Then};
    let mut draft = branches();
    let before = draft.to_bytes().unwrap();
    for nodes in [vec!["gate"], vec!["tail", "gate", "one"]] {
        let slot = inside(&draft, Else, None, Some("other"));
        let nodes = nodes.into_iter().map(id).collect();
        let refused = draft.dispatch_step_edit(Command::MoveSteps { slot, nodes });
        assert_eq!(refused, Err(DraftEditError::Edit(EditError::InvalidScope)));
    }
    // What `two` reads is made in the other branch only.
    let slot = inside(&draft, Else, Some("other"), None);
    let nodes = vec![id("two")];
    assert_eq!(
        draft.dispatch_step_edit(Command::MoveSteps { slot, nodes }),
        Err(DraftEditError::Edit(EditError::UnavailableBinding {
            node: id("two"),
            variable: id("a")
        }))
    );
    let slot = inside(&draft, Then, Some("two"), Some("one"));
    let nodes = vec![id("other")];
    assert!(draft.dispatch(Command::MoveSteps { slot, nodes }).is_err());
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert!(!draft.editor().can_undo());
}

#[test]
fn steps_of_several_branches_are_copied_and_removed_together() {
    use lensweft_editor::Branch::Else;
    let mut draft = branches();
    let before = arms(&draft);
    // What is chosen inside a chosen step goes with it and not twice.
    let all = draft.copy_steps(&[], &[id("one"), id("gate")]).unwrap();
    assert_eq!((all.len(), all.ids().count()), (1, 4));

    let steps = draft
        .copy_steps(&[], &[id("tail"), id("two"), id("one")])
        .unwrap();
    let gap = inside(&draft, Else, Some("other"), None);
    paste(&mut draft, &steps, gap, "new").unwrap();
    let after = arms(&draft);
    assert_eq!(after[2], ["other", "new_one", "new_two", "new_tail"]);
    assert_eq!(after[..2], before[..2]);
    let now = wire(&draft);
    let copies = &now["body"][1]["else"];
    assert_eq!(
        copies[2]["inputs"]["text"]["id"],
        copies[1]["outputs"]["text"]
    );
    assert_eq!(copies[1]["outputs"]["text"], "new_a");
    draft.dispatch(Command::Undo).unwrap();

    delete(&mut draft, &["two", "other", "head"]).unwrap();
    assert_eq!(
        arms(&draft).map(|steps| steps.join(" ")),
        ["gate tail", "one", ""]
    );
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(arms(&draft), before);
    // An empty branch takes steps too.
    delete(&mut draft, &["other"]).unwrap();
    let gap = inside(&draft, Else, None, None);
    paste(&mut draft, &steps, gap, "more").unwrap();
    assert_eq!(arms(&draft)[2].len(), 3);
}

#[test]
fn copies_can_read_another_value_than_the_steps_did() {
    use lensweft_editor::Branch::Else;
    let mut draft = branches();
    let steps = draft.copy_steps(&[], &[id("two")]).unwrap();
    let gap = inside(&draft, Else, Some("other"), None);
    assert!(paste(&mut draft, &steps, gap.clone(), "new").is_err());
    assert!(steps.reading(&id("b"), &id("c")).is_err(), "it makes B");
    let steps = steps.reading(&id("a"), &id("c")).unwrap();
    paste(&mut draft, &steps, gap, "new").unwrap();
    let copy = wire(&draft)["body"][1]["else"][1].clone();
    assert_eq!(copy["inputs"]["text"]["id"], "c");
}

#[test]
fn a_tried_edit_answers_like_the_edit_and_changes_nothing() {
    use lensweft_editor::Branch::{Else, Then};
    let mut draft = branches();
    let mut answers = [0, 0];
    for name in arms(&draft).concat() {
        for (arm, left) in [(Then, "two"), (Else, "other")] {
            let slot = inside(&draft, arm, Some(left), None);
            let nodes = vec![id(&name)];
            let edit = Command::MoveSteps { slot, nodes };
            let before = draft.to_bytes().unwrap();
            let depth = draft.editor().undo_depth();
            let tried = draft.would_take(edit.clone());
            assert_eq!(draft.to_bytes().unwrap(), before);
            assert_eq!(draft.editor().undo_depth(), depth);
            let done = draft.dispatch_step_edit(edit);
            assert_eq!(tried, done, "{name}");
            answers[usize::from(tried.is_ok())] += 1;
            if draft.editor().undo_depth() > depth {
                draft.dispatch(Command::Undo).unwrap();
            }
        }
    }
    assert!(answers.iter().all(|count| *count > 0), "{answers:?}");
}
