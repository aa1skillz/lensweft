//! A text of pieces in a step: what is saved, edited and refused.
use lensweft_editor::{
    recipe::{DateStyle, Piece, Pieces, Problem, MAX_BYTES, MAX_PIECES},
    workflow::{decode, JsonLiteral, OpenedWorkflow, WorkflowDraft},
    Action, Binding, Bindings, Change, Command, EditError, Id, Input, InsertionSlot,
    PriorTextTarget, Scalar, Scope, Variable,
};
use serde_json::{json, Value};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn all_kinds() -> Pieces {
    Pieces::new(vec![
        Piece::Typed(" {name} ".into()),
        Piece::Text(id("name")),
        Piece::Number(id("count")),
        Piece::Date(id("day"), DateStyle::DayFirst),
    ])
    .unwrap()
}

#[test]
fn pieces_come_back_from_the_setting_as_they_were() {
    let pieces = all_kinds();
    let setting = pieces.setting().unwrap();
    assert_eq!(Pieces::from_setting(&setting), Some(pieces.clone()));
    assert_eq!(
        setting.as_value(),
        &json!({"pieces": [
            {"kind": "typed", "text": " {name} "},
            {"kind": "text", "id": "name"},
            {"kind": "number", "id": "count"},
            {"kind": "date", "id": "day", "style": "day_first"}]})
    );
    let variables: Vec<_> = pieces.variables().collect();
    assert_eq!(
        variables,
        [
            (&id("name"), Scalar::Text),
            (&id("count"), Scalar::Integer),
            (&id("day"), Scalar::Date)
        ]
    );
}

#[test]
fn pieces_have_limits() {
    let typed = |text: &str| Piece::Typed(text.to_owned());
    assert_eq!(Pieces::new(vec![]), Err(Problem::Invalid));
    assert_eq!(Pieces::new(vec![typed("")]), Err(Problem::Invalid));
    assert!(Pieces::new(vec![typed("a"); MAX_PIECES]).is_ok());
    assert_eq!(
        Pieces::new(vec![typed("a"); MAX_PIECES + 1]),
        Err(Problem::Limit)
    );
    assert!(Pieces::new(vec![typed(&"a".repeat(MAX_BYTES))]).is_ok());
    let long = vec![typed(&"a".repeat(MAX_BYTES)), typed("a")];
    assert_eq!(Pieces::new(long), Err(Problem::Limit));
}

fn step(value: Input) -> Result<Action, EditError> {
    let bindings = Bindings {
        inputs: [("pieces".to_owned(), value)].into(),
        outputs: [("text".to_owned(), id("answer"))].into(),
    };
    Action::catalog("text.format", 2, bindings)
}

#[test]
fn a_step_takes_pieces_only_and_never_its_own_result() {
    assert!(step(Input::Json(all_kinds().setting().unwrap())).is_ok());
    let own = Pieces::new(vec![Piece::Text(id("answer"))]).unwrap();
    for refused in [
        Input::Text("a".into()),
        Input::Variable(id("name")),
        Input::Json(own.setting().unwrap()),
        Input::Json(JsonLiteral::parse(r#"{"pieces":[]}"#).unwrap()),
        Input::Json(JsonLiteral::parse(r#"{"pieces":[{"kind":"typed","text":""}]}"#).unwrap()),
        Input::Json(JsonLiteral::parse("[]").unwrap()),
    ] {
        assert!(step(refused).is_err());
    }
}

fn open() -> WorkflowDraft {
    let variables = [
        ("name", "Text", "input"),
        ("count", "Integer", "input"),
        ("day", "Date", "input"),
        ("answer", "Text", "output"),
    ]
    .map(|(name, ty, scope)| json!({"id": name, "name": name, "type": ty, "scope": scope}));
    let setting = all_kinds().setting().unwrap();
    let wire = json!({
        "schema_version": 1, "workflow_id": "flow", "name": "Letter", "revision": 1,
        "variables": variables, "resources": [], "subflows": [], "layout": {"positions": {}},
        "body": [{"kind": "action", "id": "work", "action": "text.format", "version": 2,
            "inputs": {"pieces": {"kind": "literal",
                "value": {"type": "JSON", "value": setting.as_value()}}},
            "outputs": {"text": "answer"}}]
    });
    match decode(&serde_json::to_vec(&wire).unwrap()).unwrap() {
        OpenedWorkflow::Editable(draft) => draft,
        _ => panic!("a step that can be edited"),
    }
}

#[test]
fn saved_pieces_are_changed_with_one_undo() {
    let mut draft = open();
    let body = |draft: &WorkflowDraft| {
        serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap()["body"].clone()
    };
    let before = body(&draft);
    let mut change = |pieces: Vec<Piece>| {
        let revision = draft.editor().document().revision();
        let setting = Pieces::new(pieces).unwrap().setting().unwrap();
        let done = draft.dispatch(Command::SetBinding {
            workflow: id("flow"),
            revision,
            node_id: id("work"),
            binding: Binding::Field {
                action: "text.format".into(),
                version: 2,
                change: Change::Input {
                    key: "pieces".into(),
                    value: Some(Input::Json(setting)),
                },
            },
        });
        (done.is_ok(), body(&draft))
    };
    // Not a text, not there, and the result of the step itself.
    for wrong in ["count", "nobody", "answer"] {
        assert_eq!(
            change(vec![Piece::Text(id(wrong))]),
            (false, before.clone())
        );
    }
    let (done, after) = change(vec![Piece::Number(id("count"))]);
    assert!(done);
    let saved = &after[0]["inputs"]["pieces"]["value"]["value"]["pieces"];
    assert_eq!(*saved, json!([{"kind": "number", "id": "count"}]));
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(body(&draft), before);
}

#[test]
fn a_new_step_can_make_the_variable_of_its_result() {
    let mut draft = open();
    let new = |ty| Variable {
        id: id("made"),
        name: "Made".into(),
        ty,
        scope: Scope::Local,
    };
    let bindings = Bindings {
        inputs: [(
            "pieces".to_owned(),
            Input::Json(all_kinds().setting().unwrap()),
        )]
        .into(),
        outputs: [("text".to_owned(), id("made"))].into(),
    };
    let action = Action::catalog("text.format", 2, bindings).unwrap();
    let slot = InsertionSlot {
        workflow: id("flow"),
        revision: draft.editor().document().revision(),
        scope: vec![],
        left: Some(id("work")),
        right: None,
    };
    let insert = |variable| Command::InsertActionWithLocals {
        slot: slot.clone(),
        node_id: id("second"),
        action: action.clone(),
        variables: vec![variable],
    };
    assert!(draft.dispatch(insert(new(Scalar::Integer))).is_err());
    draft.dispatch(insert(new(Scalar::Text))).unwrap();
    assert_eq!(draft.editor().document().body().len(), 2);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().document().body().len(), 1);
    assert_eq!(draft.editor().document().variables().len(), 4);
}

/// What can be put in a text at a place: inputs, and what steps before it make
/// on every path. Dispatch refuses the others, and names them.
#[test]
fn a_text_holds_only_what_is_there_for_certain() {
    let variables = [
        ("given", "Text", "input"),
        ("flag", "Boolean", "input"),
        ("made", "Text", "local"),
        ("maybe", "Text", "local"),
        ("later", "Text", "local"),
        ("never", "Date", "local"),
        ("answer", "Text", "output"),
    ]
    .map(|(name, ty, scope)| json!({"id": name, "name": name, "type": ty, "scope": scope}));
    let trim = |step: &str, to: &str| {
        json!({"kind": "action", "id": step, "action": "text.trim", "version": 1,
            "inputs": {"text": {"kind": "literal", "value": {"type": "Text", "value": " x "}}},
            "outputs": {"text": to}})
    };
    let wire = json!({
        "schema_version": 1, "workflow_id": "flow", "name": "Letter", "revision": 1,
        "variables": variables, "resources": [], "subflows": [], "layout": {"positions": {}},
        "body": [
            trim("first", "made"),
            {"kind": "if", "version": 2, "id": "if",
                "condition": {"kind": "variable", "id": "flag"},
                "then": [trim("one", "maybe")], "else": []},
            trim("last", "later"),
        ]
    });
    let OpenedWorkflow::Editable(mut draft) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("a workflow that can be edited")
    };
    let slot = |draft: &WorkflowDraft| InsertionSlot {
        workflow: id("flow"),
        revision: draft.editor().document().revision(),
        scope: vec![],
        left: Some(id("if")),
        right: Some(id("last")),
    };
    let certain = [&id("given"), &id("made")];
    let place = slot(&draft);
    let offered = draft
        .editor()
        .text_piece_sources(PriorTextTarget::Insert(&place));
    assert_eq!(offered.unwrap(), certain);

    let insert = |draft: &mut WorkflowDraft, piece: Piece| {
        let setting = Pieces::new(vec![piece]).unwrap().setting().unwrap();
        draft.dispatch(Command::InsertAction {
            slot: slot(draft),
            node_id: id("work"),
            action: step(Input::Json(setting)).unwrap(),
        })
    };
    for lost in [
        Piece::Text(id("maybe")),
        Piece::Text(id("later")),
        Piece::Date(id("never"), DateStyle::YearFirst),
    ] {
        assert!(insert(&mut draft, lost).is_err());
    }
    insert(&mut draft, Piece::Text(id("made"))).unwrap();

    let saved = |node: &str, revision| {
        let (workflow, node) = (id("flow"), id(node));
        let target = PriorTextTarget::Saved {
            workflow: &workflow,
            revision,
            node: &node,
        };
        let found = draft.editor().text_piece_sources(target);
        found.map(|ids| ids.into_iter().cloned().collect::<Vec<_>>())
    };
    let revision = draft.editor().document().revision();
    assert_eq!(saved("work", revision).unwrap(), [id("given"), id("made")]);
    assert!(saved("first", revision).is_err(), "another step");
    assert!(saved("work", revision - 1).is_err(), "an old workflow");
}
