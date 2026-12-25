//! Steps put together under a name: what an edit does to such a block, and that
//! one Undo brings everything back.
use lensweft_editor::{
    workflow::{decode, DraftEditError, OpenedWorkflow, WorkflowDraft},
    Command, Id, InsertionSlot, Variable,
};
use serde_json::{json, Value};

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

/// Steps that do not need each other, so each can go anywhere.
fn draft_with(steps: &str, groups: Option<Value>) -> WorkflowDraft {
    let variables = steps
        .chars()
        .map(|step| json!({"id": format!("v{step}"), "name": format!("V{step}"), "type": "Text", "scope": "local"}));
    let start = json!({"id": "start", "name": "Start", "type": "Text", "scope": "input"});
    let body = steps.chars().map(|step| {
        json!({
            "kind": "action", "id": step.to_string(), "action": "text.trim", "version": 1,
            "inputs": {"text": {"kind": "variable", "id": "start"}},
            "outputs": {"text": format!("v{step}")}
        })
    });
    let mut layout = json!({"positions": {}});
    if let Some(groups) = groups {
        layout["groups"] = groups;
    }
    let wire = json!({
        "schema_version": 1, "workflow_id": "wf", "name": "Blocks", "revision": 1,
        "resources": [], "subflows": [], "layout": layout,
        "variables": std::iter::once(start).chain(variables).collect::<Vec<_>>(),
        "body": body.collect::<Vec<_>>()
    });
    open(&serde_json::to_vec(&wire).unwrap())
}

fn open(bytes: &[u8]) -> WorkflowDraft {
    match decode(bytes).unwrap() {
        OpenedWorkflow::Editable(draft) => draft,
        _ => panic!("it opens for editing"),
    }
}

/// Every block as "name:steps", the same after Save and Open.
fn blocks(draft: &WorkflowDraft) -> Vec<String> {
    assert_eq!(open(&draft.to_bytes().unwrap()).blocks(), draft.blocks());
    let blocks = draft.blocks().into_iter();
    blocks
        .map(|one| {
            let steps: String = one.steps.iter().map(Id::as_str).collect();
            format!("{}:{steps}", one.name)
        })
        .collect()
}

fn target(draft: &WorkflowDraft) -> (Id, u64) {
    let document = draft.editor().document();
    (document.id().clone(), document.revision())
}

fn set(
    draft: &mut WorkflowDraft,
    block: Option<Id>,
    name: &str,
    steps: &str,
) -> Result<(), DraftEditError> {
    let (workflow, revision) = target(draft);
    draft.dispatch_step_edit(Command::SetBlock {
        workflow,
        revision,
        block,
        name: name.into(),
        steps: steps.chars().map(|step| id(&step.to_string())).collect(),
    })
}

/// The gap before this step, or the last one.
fn before(draft: &WorkflowDraft, step: Option<&str>) -> InsertionSlot {
    let (workflow, revision) = target(draft);
    let body = draft.editor().document().body();
    let at = step.map_or(body.len(), |step| {
        let found = body.iter().position(|node| node.id().as_str() == step);
        found.unwrap()
    });
    InsertionSlot {
        workflow,
        revision,
        scope: Vec::new(),
        left: at.checked_sub(1).map(|left| body[left].id().clone()),
        right: body.get(at).map(|node| node.id().clone()),
    }
}

fn shift(draft: &mut WorkflowDraft, steps: &str, to: Option<&str>) {
    let slot = before(draft, to);
    let nodes = steps.chars().map(|step| id(&step.to_string())).collect();
    draft
        .dispatch_step_edit(Command::MoveSteps { slot, nodes })
        .unwrap();
}

fn undo(draft: &mut WorkflowDraft) {
    draft.dispatch_step_edit(Command::Undo).unwrap();
}

#[test]
fn a_block_is_made_named_and_taken_apart_each_with_one_undo() {
    let mut draft = draft_with("abcd", None);
    let first = draft.to_bytes().unwrap();
    set(&mut draft, None, "  Read orders ", "cb").unwrap();
    assert_eq!(blocks(&draft), ["Read orders:bc"]);
    let block = draft.blocks()[0].id.clone();
    let depth = draft.editor().undo_depth();
    set(&mut draft, Some(block.clone()), "Read orders", "bc").unwrap();
    assert_eq!(
        draft.editor().undo_depth(),
        depth,
        "the same again is no edit"
    );
    set(&mut draft, Some(block.clone()), "Get orders", "bcd").unwrap();
    assert_eq!(blocks(&draft), ["Get orders:bcd"]);
    set(&mut draft, Some(block), "", "").unwrap();
    assert!(draft.blocks().is_empty());
    assert!(draft.layout().get("groups").is_none());
    undo(&mut draft);
    assert_eq!(blocks(&draft), ["Get orders:bcd"]);
    undo(&mut draft);
    assert_eq!(blocks(&draft), ["Read orders:bc"]);
    draft.redo().unwrap();
    assert_eq!(blocks(&draft), ["Get orders:bcd"]);
    undo(&mut draft);
    undo(&mut draft);
    let layout = |bytes: &[u8]| serde_json::from_slice::<Value>(bytes).unwrap()["layout"].clone();
    assert_eq!(layout(&draft.to_bytes().unwrap()), layout(&first));
}

#[test]
fn a_block_that_means_nothing_is_refused() {
    let mut draft = draft_with("abcde", None);
    set(&mut draft, None, "Middle", "bcd").unwrap();
    let before = draft.to_bytes().unwrap();
    for (block, name, steps) in [
        (None, "Apart", "ae"),
        (None, "Twice", "aa"),
        (None, "Gone", "xy"),
        (None, " ", "a"),
        (None, "Empty", ""),
        (Some(id("nobody")), "Other", "a"),
        // The middle one would leave two pieces of the block that has it.
        (None, "Cut", "c"),
    ] {
        assert!(set(&mut draft, block, name, steps).is_err(), "{name}");
        assert_eq!(draft.to_bytes().unwrap(), before);
    }
    set(&mut draft, None, "End", "de").unwrap();
    assert_eq!(blocks(&draft), ["Middle:bc", "End:de"]);
    set(&mut draft, None, "All", "abcde").unwrap();
    assert_eq!(blocks(&draft), ["All:abcde"]);
}

#[test]
fn a_block_follows_its_steps_when_they_move() {
    // The block, what moves, the step it goes before, and the block after that.
    for (block, steps, to, right) in [
        ("bc", "a", Some("c"), "bac"),
        ("bcd", "e", Some("a"), "bcd"),
        ("bcd", "b", Some("d"), "cbd"),
        ("bcd", "b", None, "cd"),
        ("bcd", "d", Some("a"), "bc"),
        ("bcd", "bcd", None, "bcd"),
        ("bcd", "bcd", Some("a"), "bcd"),
        ("bcd", "ae", Some("d"), "bcaed"),
    ] {
        let mut draft = draft_with("abcde", None);
        set(&mut draft, None, "One", block).unwrap();
        let before = draft.to_bytes().unwrap();
        shift(&mut draft, steps, to);
        assert_eq!(
            blocks(&draft),
            [format!("One:{right}")],
            "{steps} to {to:?}"
        );
        undo(&mut draft);
        let layout =
            |bytes: &[u8]| serde_json::from_slice::<Value>(bytes).unwrap()["layout"].clone();
        assert_eq!(layout(&draft.to_bytes().unwrap()), layout(&before));
        draft.redo().unwrap();
        assert_eq!(blocks(&draft), [format!("One:{right}")]);
    }
}

#[test]
fn a_block_gets_smaller_with_its_steps_and_goes_with_the_last() {
    let mut draft = draft_with("abcd", None);
    set(&mut draft, None, "First", "a").unwrap();
    set(&mut draft, None, "Second", "bcd").unwrap();
    let delete = |draft: &mut WorkflowDraft, steps: &str| {
        let (workflow, revision) = target(draft);
        let nodes = steps.chars().map(|step| id(&step.to_string())).collect();
        let scope = Vec::new();
        draft
            .dispatch_step_edit(Command::DeleteSteps {
                workflow,
                revision,
                scope,
                nodes,
            })
            .unwrap();
    };
    delete(&mut draft, "ac");
    assert_eq!(blocks(&draft), ["Second:bd"]);
    delete(&mut draft, "bd");
    assert!(blocks(&draft).is_empty());
    undo(&mut draft);
    assert_eq!(blocks(&draft), ["Second:bd"]);
    undo(&mut draft);
    assert_eq!(blocks(&draft), ["First:a", "Second:bcd"]);
    draft.redo().unwrap();
    draft.redo().unwrap();
    assert!(blocks(&draft).is_empty());
}

#[test]
fn a_whole_block_is_copied_with_its_name_and_a_part_is_not() {
    let mut draft = draft_with("abcd", None);
    set(&mut draft, None, "Pair", "bc").unwrap();
    let mut paste = |steps: &str, to: Option<&str>, tag: &str| {
        let nodes: Vec<_> = steps.chars().map(|step| id(&step.to_string())).collect();
        let steps = draft.copy_steps(&[], &nodes).unwrap();
        let fresh = |old: &Id| id(&format!("{tag}{}", old.as_str()));
        let locals = steps.declares(draft.editor().document()).into_iter();
        let locals = locals.map(|old| {
            let new = Variable {
                id: fresh(&old.id),
                name: format!("{} {tag}", old.name),
                ..old.clone()
            };
            (old.id.clone(), new)
        });
        let command = Command::InsertSteps {
            nodes: steps.ids().map(|old| (old.clone(), fresh(old))).collect(),
            locals: locals.collect(),
            slot: before(&draft, to),
            steps: Box::new(steps),
        };
        draft.dispatch_step_edit(command).unwrap();
        let now = blocks(&draft);
        undo(&mut draft);
        assert_eq!(blocks(&draft), ["Pair:bc"]);
        now
    };
    assert_eq!(paste("abc", None, "n"), ["Pair:bc", "Pair:nbnc"]);
    assert_eq!(paste("ab", None, "n"), ["Pair:bc"]);
    assert_eq!(paste("bc", Some("c"), "n"), ["Pair:bnbncc"]);
}

#[test]
fn groups_that_are_no_block_stay_as_the_file_has_them() {
    let odd = json!([
        {"id": "apart", "name": "Apart", "members": ["a", "c"]},
        {"id": "twice", "name": "Twice", "members": ["b", "b"]},
        {"id": "empty", "name": "Empty", "members": []}
    ]);
    let mut draft = draft_with("abcd", Some(odd.clone()));
    assert!(draft.blocks().is_empty());
    shift(&mut draft, "d", Some("a"));
    assert_eq!(draft.layout()["groups"], odd);
    set(&mut draft, None, "Mine", "ab").unwrap();
    assert_eq!(blocks(&draft), ["Mine:ab"]);
    assert_eq!(
        draft.layout()["groups"].as_array().unwrap()[..3],
        odd.as_array().unwrap()[..]
    );
}

/// A block has no block inside it, so the steps that come between join it.
/// Which of the two was made first does not matter.
#[test]
fn a_block_moved_into_another_joins_it() {
    for order in [
        [("One", "ab"), ("Two", "cde")],
        [("Two", "cde"), ("One", "ab")],
    ] {
        let mut draft = draft_with("abcde", None);
        for (name, steps) in order {
            set(&mut draft, None, name, steps).unwrap();
        }
        let before = blocks(&draft);
        shift(&mut draft, "ab", Some("d"));
        assert_eq!(blocks(&draft), ["Two:cabde"], "{order:?}");
        undo(&mut draft);
        assert_eq!(blocks(&draft), before);
        draft.redo().unwrap();
        assert_eq!(blocks(&draft), ["Two:cabde"]);
        undo(&mut draft);
        // Beside the other block both stay.
        shift(&mut draft, "ab", None);
        assert_eq!(blocks(&draft).len(), 2);
    }
}
