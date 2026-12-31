//! Real scoped draft authoring through the Steps/Canvas keyboard and palette.
use super::*;
use gpui::TestAppContext;
use lensweft_editor::workflow::WorkflowDraft;
use lensweft_editor::{
    Bindings, Date, EditorSession, Id, Input, Scalar, Scope, Variable, WorkflowDocument,
};

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn action(node: &str, kind: &str, bindings: Bindings) -> Node {
    Node::Action {
        id: id(node),
        action: Action::catalog(kind, 1, bindings).unwrap(),
    }
}

fn fixture(which: &str) -> WorkflowDraft {
    let variables = [
        ("read_7", Scalar::Text, Scope::Local),
        ("month", Scalar::Date, Scope::Local),
        ("table", Scalar::DataTable, Scope::Input),
        ("key", Scalar::Record, Scope::Input),
        ("found", Scalar::Record, Scope::Output),
        ("json", Scalar::Json, Scope::Local),
    ]
    .map(|(key, ty, scope)| Variable {
        id: id(key),
        name: key.into(),
        ty,
        scope,
    });
    let body = vec![Node::If {
        id: id("route"),
        condition: true,
        then_body: vec![Node::Action {
            id: id("read_7_1"),
            action: Action::Log {
                message: "Other arm".into(),
            },
        }],
        else_body: vec![
            action(
                "date",
                "date.boundary",
                Bindings {
                    inputs: [
                        (
                            "value".into(),
                            Input::Date(Date::from_wire("2000-02-20").unwrap()),
                        ),
                        ("which".into(), Input::Text(which.into())),
                    ]
                    .into(),
                    outputs: [("date".into(), id("month"))].into(),
                },
            ),
            action(
                "lookup",
                "data.lookup",
                Bindings {
                    inputs: [
                        ("table".into(), Input::Variable(id("table"))),
                        ("key".into(), Input::Variable(id("key"))),
                    ]
                    .into(),
                    outputs: [("record".into(), id("found"))].into(),
                },
            ),
            action(
                "parse",
                "data.parse_json",
                Bindings {
                    inputs: [("text".into(), Input::Text(r#"{"example":true}"#.into()))].into(),
                    outputs: [("value".into(), id("json"))].into(),
                },
            ),
        ],
    }];
    WorkflowDraft::new(
        "Branch authoring",
        EditorSession::new(
            WorkflowDocument::with_variables(id("designer"), 7, body, variables.into()).unwrap(),
        ),
    )
}

#[gpui::test]
fn duplicate_inactive_typed_step_keyboard_one_undo_and_reopen(cx: &mut TestAppContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let work = tempfile::tempdir().unwrap();
    let source = work.path().join("source.lwflow");
    let saved = work.path().join("duplicated.lwflow");
    let restored = work.path().join("undone.lwflow");
    let fixture = fixture("end_of_month");
    let original = fixture.editor().document().clone();
    let bytes = fixture.to_bytes().unwrap();
    std::fs::write(&source, &bytes).unwrap();
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(911.), px(512.)));
    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![source.clone()]));
    cx.run_until_parked();
    cx.simulate_keystrokes("alt-3 home ctrl-d");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.selected.as_ref(), Some(&id("route")));
        assert_eq!(draft.document(), &original); // a Condition is not an Action
        assert_eq!(draft.editor().undo_depth(), 0);
    });
    cx.simulate_keystrokes("down down ctrl-d");
    cx.run_until_parked();

    let copied = cx.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        let [
            Node::If {
                then_body,
                else_body,
                condition: true,
                ..
            },
        ] = draft.document().body()
        else {
            panic!("untouched root condition");
        };
        let [first, copy, lookup, json] = else_body.as_slice() else {
            panic!("copy belongs immediately after its source in the inactive Else arm");
        };
        let [
            Node::If {
                then_body: before_then,
                else_body: before_else,
                ..
            },
        ] = original.body()
        else {
            unreachable!();
        };
        assert_eq!(then_body, before_then);
        assert_eq!(first, &before_else[0]);
        assert_eq!(lookup, &before_else[1]);
        assert_eq!(json, &before_else[2]);
        let (Node::Action { action, .. }, Node::Action { action: copied, id }) = (first, copy)
        else {
            unreachable!()
        };
        assert_eq!(action, copied, "all typed binding identities retained");
        // A declaration and a node in the other arm both reserve IDs.
        assert_eq!(id.as_str(), "read_7_2");
        assert_eq!(draft.selected.as_ref(), Some(id));
        assert_eq!(draft.document().variables(), original.variables());
        assert_eq!(draft.editor().undo_depth(), 1);
        let focused = &s.canvas_controls.borrow()[&format!("node-{}", id.as_str())];
        assert!(focused.focus.is_focused(w));
        assert!(s.scroll.bounds().contains(&focused.bounds.get().center()));
        draft.document().clone()
    });

    cx.simulate_keystrokes("alt-2 ctrl-shift-s");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(saved.clone()));
    cx.run_until_parked();
    let saved_bytes = std::fs::read(&saved).unwrap();
    assert_eq!(std::fs::read(&source).unwrap(), bytes);
    cx.simulate_keystrokes("ctrl-z");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.document().body(), original.body());
        assert_eq!(draft.document().variables(), original.variables());
        assert_eq!(draft.editor().undo_depth(), 0);
        assert!(draft.is_dirty());
    });
    cx.simulate_keystrokes("ctrl-shift-s");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(restored.clone()));
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![saved.clone()]));
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.document().body(), copied.body());
        assert_eq!(draft.document().variables(), copied.variables());
        assert_eq!(draft.path(), Some(saved.canonicalize().unwrap().as_path()));
        assert_eq!(draft.editor().undo_depth(), 0);
        assert!(!draft.is_dirty());
    });
    assert_eq!(std::fs::read(&saved).unwrap(), saved_bytes);
}

#[gpui::test]
fn duplicate_palette_refuses_reopened_same_revision_and_duplicates_current_json(
    cx: &mut TestAppContext,
) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let work = tempfile::tempdir().unwrap();
    let first = work.path().join("first.lwflow");
    let replacement = work.path().join("replacement.lwflow");
    std::fs::write(&first, fixture("start_of_month").to_bytes().unwrap()).unwrap();
    let original = fixture("end_of_month");
    let wire = original.to_bytes().unwrap();
    std::fs::write(&replacement, &wire).unwrap();
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(800.), px(460.)));
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::Vi;
        s.load_fixture(first.clone(), w, c);
    });
    // Navigate the real Steps list and open the localized Duplicate command.
    cx.simulate_keystrokes("alt-3 end ctrl-k");
    cx.simulate_input("nhan ban buoc");
    studio.update_in(cx, |s, w, c| {
        let focus = w.focused(c).unwrap();
        assert!(s.palette.is_some());
        s.load_fixture(replacement.clone(), w, c);
        let d = s.document.editable_mut().unwrap();
        d.selected = Some(id("parse"));
        d.select_view(View::Steps);
        w.focus(&focus, c);
        c.notify();
    });
    cx.simulate_keystrokes("enter");
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert!(s.palette.is_none() && s.error);
        assert_eq!(d.document(), original.editor().document());
        assert_eq!(d.editor().undo_depth(), 0);
    });
    cx.simulate_keystrokes("end ctrl-k");
    cx.simulate_input("nhan ban buoc");
    cx.simulate_keystrokes("enter");
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert!(s.palette.is_none() && !s.error);
        let [Node::If { else_body, .. }] = d.document().body() else {
            unreachable!()
        };
        let [
            _,
            _,
            Node::Action { action: source, .. },
            Node::Action { id, action: copy },
        ] = else_body.as_slice()
        else {
            panic!("JSON copy in Else")
        };
        assert_eq!(source.id(), "data.parse_json");
        assert_eq!(source, copy);
        assert_eq!(d.selected.as_ref(), Some(id));
        assert_eq!(
            d.document().variables(),
            original.editor().document().variables()
        );
        assert_eq!(d.editor().undo_depth(), 1);
    });
    assert_eq!(std::fs::read(&replacement).unwrap(), wire);
}
