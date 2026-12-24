//! The rules of an If as edits: one Undo, the same file again, and never a
//! variable that is not there.
use lensweft_editor::{
    workflow::{
        decode,
        if_rules::{IfRule, IfRules},
        typed_table::{CellCompare, RuleMatch, RuleOperator, RuleValue},
        OpenedWorkflow, WorkflowDraft,
    },
    Action, Binding, Bindings, Branch, BranchStep, Command, EditorSession, Id, IfV2Condition,
    IfV2Target, Input, InsertionSlot, Node, Scalar, Scope, Variable, WorkflowDocument,
};
use serde_json::Value;

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn variable(name: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(name),
        name: name.into(),
        ty,
        scope,
    }
}

fn trim(node: &str, to: &str) -> Node {
    let inputs = [("text".into(), Input::Text(" x ".into()))];
    let outputs = [("text".into(), id(to))];
    Node::Action {
        id: id(node),
        action: Action::catalog(
            "text.trim",
            1,
            Bindings {
                inputs: inputs.into(),
                outputs: outputs.into(),
            },
        )
        .unwrap(),
    }
}

fn rules(source: &str, value: &str) -> IfV2Condition {
    let text = CellCompare::Text { ignore_case: true };
    IfV2Condition::Rules(IfRules {
        rule_match: RuleMatch::All,
        rules: vec![
            IfRule {
                source: id(source),
                compare: text,
                operator: RuleOperator::IsNotEmpty,
                values: vec![],
            },
            IfRule {
                source: id("given"),
                compare: text,
                operator: RuleOperator::OneOf,
                values: vec![
                    RuleValue::Literal("a".into()),
                    RuleValue::Variable(id(value)),
                ],
            },
        ],
    })
}

/// A step that makes `made`, then the place for the If.
fn draft() -> WorkflowDraft {
    let variables = vec![
        variable("given", Scalar::Text, Scope::Input),
        variable("count", Scalar::Integer, Scope::Input),
        variable("flag", Scalar::Boolean, Scope::Input),
        variable("made", Scalar::Text, Scope::Local),
        variable("later", Scalar::Text, Scope::Local),
    ];
    let body = vec![trim("first", "made"), trim("last", "later")];
    let document = WorkflowDocument::with_variables(id("flow"), 0, body, variables).unwrap();
    WorkflowDraft::new("Rules", EditorSession::new(document))
}

fn slot(draft: &WorkflowDraft, left: &str, right: Option<&str>) -> InsertionSlot {
    InsertionSlot {
        workflow: id("flow"),
        revision: draft.editor().document().revision(),
        scope: vec![],
        left: Some(id(left)),
        right: right.map(id),
    }
}

fn insert(draft: &mut WorkflowDraft, condition: IfV2Condition) -> bool {
    let slot = slot(draft, "first", Some("last"));
    let node_id = id("if");
    let command = Command::InsertIfV2 {
        slot,
        node_id,
        condition,
    };
    draft.dispatch(command).is_ok()
}

fn wire(draft: &WorkflowDraft) -> Value {
    let mut wire: Value = serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap();
    wire.as_object_mut().unwrap().remove("revision");
    wire
}

#[test]
fn rules_are_one_edit_and_the_same_file_again() {
    let mut draft = draft();
    let before = wire(&draft);
    let place = slot(&draft, "first", Some("last"));
    let sources = draft.editor().if_rule_sources(IfV2Target::Insert(&place));
    assert_eq!(sources.unwrap(), [&id("given"), &id("count"), &id("made")]);

    assert!(insert(&mut draft, rules("made", "made")));
    let saved = draft.to_bytes().unwrap();
    let condition = &wire(&draft)["body"][1]["condition"];
    assert_eq!(condition["kind"], "rules");
    assert_eq!(condition["rules"][1]["values"][1]["id"], "made");
    let OpenedWorkflow::Editable(open) = decode(&saved).unwrap() else {
        panic!("rules open for editing")
    };
    assert_eq!(open.to_bytes().unwrap(), saved);

    // Another condition is one more edit.
    let with_rules = wire(&draft);
    let revision = draft.editor().document().revision();
    let change = |draft: &mut WorkflowDraft, revision, condition| {
        let command = Command::SetBinding {
            workflow: id("flow"),
            revision,
            node_id: id("if"),
            binding: Binding::ConditionV2(condition),
        };
        draft.dispatch(command).is_ok()
    };
    assert!(!change(&mut draft, revision, rules("later", "made")));
    assert_eq!(wire(&draft), with_rules);
    assert!(change(&mut draft, revision, IfV2Condition::Literal(true)));
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(wire(&draft), with_rules);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(wire(&draft), before);
}

#[test]
fn rules_cannot_lose_what_they_read() {
    let mut fresh = draft();
    let before = wire(&fresh);
    for condition in [
        rules("later", "made"),
        rules("made", "later"),
        rules("flag", "made"),
        rules("count", "made"),
        rules("made", "count"),
        rules("gone", "made"),
        IfV2Condition::Rules(IfRules {
            rule_match: RuleMatch::Any,
            rules: vec![],
        }),
    ] {
        assert!(!insert(&mut fresh, condition));
        assert_eq!(wire(&fresh), before);
    }

    assert!(insert(&mut fresh, rules("made", "given")));
    let after = wire(&fresh);
    let remove = Command::DeleteAction {
        workflow: id("flow"),
        revision: fresh.editor().document().revision(),
        scope: vec![],
        node_id: id("first"),
    };
    assert!(fresh.dispatch(remove).is_err());
    assert_eq!(wire(&fresh), after);
}

/// The copy of a loop has its own item, and its rules read that one.
#[test]
fn the_rules_in_a_copied_loop_read_its_own_item() {
    let split = Node::Action {
        id: id("split"),
        action: Action::catalog(
            "text.split",
            1,
            Bindings {
                inputs: [
                    ("text".into(), Input::Text("a,b".into())),
                    ("delimiter".into(), Input::Text(",".into())),
                ]
                .into(),
                outputs: [("parts".into(), id("parts"))].into(),
            },
        )
        .unwrap(),
    };
    let every = Node::ForEach {
        id: id("every"),
        items: id("parts"),
        item: id("part"),
        cells: vec![],
        body: vec![Node::IfV2 {
            id: id("if"),
            condition: rules("part", "part"),
            then_body: vec![],
            else_body: vec![],
        }],
    };
    let variables = vec![
        variable("given", Scalar::Text, Scope::Input),
        variable("parts", Scalar::List, Scope::Local),
        variable("part", Scalar::Text, Scope::Local),
    ];
    let document =
        WorkflowDocument::with_variables(id("flow"), 0, vec![split, every], variables).unwrap();
    let mut draft = WorkflowDraft::new("Copy", EditorSession::new(document));
    let copy = Command::DuplicateForEach {
        slot: slot(&draft, "every", None),
        node_id: id("every"),
        nodes: vec![(id("every"), id("every2")), (id("if"), id("if2"))],
        items: vec![(id("part"), variable("part2", Scalar::Text, Scope::Local))],
    };
    draft.dispatch(copy).unwrap();
    let condition = &wire(&draft)["body"][2]["body"][0]["condition"];
    assert_eq!(condition["rules"][0]["source"], "part2");
    assert_eq!(condition["rules"][1]["source"], "given");
    assert_eq!(condition["rules"][1]["values"][1]["id"], "part2");

    // Inside the loop its item can be chosen, outside it cannot.
    let inside = InsertionSlot {
        scope: vec![BranchStep {
            parent: id("every"),
            branch: Branch::Body,
        }],
        ..slot(&draft, "if", None)
    };
    let sources = draft.editor().if_rule_sources(IfV2Target::Insert(&inside));
    assert_eq!(sources.unwrap(), [&id("given"), &id("part")]);
}
