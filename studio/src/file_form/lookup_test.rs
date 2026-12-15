//! Focused GPUI test for the underlying Lookup binding rows, not execution.
use super::*;
use gpui::TestAppContext;

#[gpui::test]
fn lookup_requires_directional_typed_references_in_both_locales(cx: &mut TestAppContext) {
    let (studio, cx) = cx.add_window_view(Studio::new);
    let vars = [
        ("table", Scalar::DataTable, Scope::Input),
        ("source_key", Scalar::Record, Scope::Input),
        ("wrong_input", Scalar::Text, Scope::Input),
        ("local_value", Scalar::Record, Scope::Local),
        ("output_value", Scalar::Record, Scope::Output),
    ]
    .map(|(name, ty, scope)| Variable {
        id: Id::new(name).unwrap(),
        name: name.into(),
        ty,
        scope,
    });
    studio.update(cx, |s, app| {
        let theme = s.theme();
        let lookup = Filter::default().results("data.lookup")[0];
        assert_eq!((lookup.id, lookup.version), ("data.lookup", 1));
        let labels = name_counts(&vars);
        for locale in [Locale::En, Locale::Vi] {
            let mut rows: Vec<_> = lookup
                .fields()
                .map(|f| Row::new(f, &vars, &labels, None, theme, locale, app))
                .collect();
            let [table, key, record] = rows.as_mut_slice() else {
                panic!("exact fields");
            };
            assert!(table.input.is_none() && key.input.is_none() && record.input.is_none());
            assert_eq!(table.choices[0].0, vars[0].id);
            assert_eq!(key.choices[0].0, vars[1].id);
            assert_eq!(record.choices[0].0, vars[3].id);
            assert_eq!(record.choices[1].0, vars[4].id);
            assert_eq!(
                [table.choices.len(), key.choices.len(), record.choices.len()],
                [1, 1, 2]
            );
            assert_eq!(
                key.change(locale, app),
                Err(locale.label(Msg::FormVariable))
            );
            table.index = 1;
            key.index = 1;
            record.index = 2;
            assert_eq!(
                table.change(locale, app),
                Ok(Change::Input {
                    key: "table".into(),
                    value: Some(Input::Variable(vars[0].id.clone()))
                })
            );
            assert_eq!(
                key.change(locale, app),
                Ok(Change::Input {
                    key: "key".into(),
                    value: Some(Input::Variable(vars[1].id.clone()))
                })
            );
            assert_eq!(
                record.change(locale, app),
                Ok(Change::Output {
                    key: "record".into(),
                    value: Some(vars[4].id.clone())
                })
            );
        }
    });
}

#[gpui::test]
fn lookup_keyboard_edit_save_reopen_and_undo(cx: &mut TestAppContext) {
    use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(800.), px(600.)));
    cx.simulate_keystrokes("a l o o k u p enter");
    studio.read_with(cx, |s, _| {
        let picker = s.picker.as_ref().unwrap();
        assert!(picker.searching());
        assert_eq!(picker.error, Some(s.locale.label(Msg::BindingUnavailable)));
    });
    cx.simulate_keystrokes("escape");

    let vars = [
        ("table", Scalar::DataTable, Scope::Input),
        ("primary", Scalar::Record, Scope::Input),
        ("alternate", Scalar::Record, Scope::Input),
        ("result", Scalar::Record, Scope::Local),
    ]
    .map(|(name, ty, scope)| Variable {
        id: Id::new(name).unwrap(),
        name: name.into(),
        ty,
        scope,
    });
    let seeded = WorkflowDraft::new(
        "Lookup source only",
        EditorSession::new(
            WorkflowDocument::with_variables(Id::new("flow").unwrap(), 0, vec![], vars.into())
                .unwrap(),
        ),
    );
    studio.update_in(cx, |s, window, app| {
        s.document = Document::Editable(Box::new(Draft::new(seeded)));
        window.focus(&s.search_trigger, app);
        app.notify();
    });
    cx.simulate_keystrokes("a l o o k u p enter space tab space tab space enter");
    studio.update_in(cx, |s, window, app| {
        let draft = s.document.editable().unwrap();
        let Some(Node::Action {
            action: step @ Action::Catalog(node),
            ..
        }) = draft.selected_node()
        else {
            panic!("exact typed Lookup");
        };
        assert_eq!(draft.editor().undo_depth(), 1);
        assert_eq!(
            node.bindings().inputs["key"],
            Input::Variable(Id::new("primary").unwrap())
        );
        let entry = binding_entry(step).unwrap();
        let key = entry.fields().find(|f| f.key == "key").unwrap();
        s.edit_fields(
            entry,
            FormMode::Single(key),
            s.file_focus[1].clone(),
            window,
            app,
        );
    });
    cx.simulate_keystrokes("space enter");
    let dir = tempfile::tempdir().unwrap();
    let saved = dir.path().join("lookup.lwflow");
    cx.simulate_keystrokes("ctrl-shift-s");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(saved.clone()));
    cx.run_until_parked();
    let read_key = |draft: &Draft| {
        let [
            Node::Action {
                action: Action::Catalog(node),
                ..
            },
        ] = draft.document().body()
        else {
            panic!("one Lookup");
        };
        node.bindings().inputs["key"].clone()
    };
    let reopened = Document::open(&saved).unwrap();
    assert_eq!(
        read_key(reopened.editable().unwrap()),
        Input::Variable(Id::new("alternate").unwrap())
    );
    let bytes = std::fs::read(&saved).unwrap();
    cx.simulate_keystrokes("ctrl-z");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            read_key(s.document.editable().unwrap()),
            Input::Variable(Id::new("primary").unwrap())
        );
    });
    assert_eq!(std::fs::read(&saved).unwrap(), bytes);
    assert_eq!(
        lensweft_catalog::availability("data.lookup", Some(1)),
        lensweft_catalog::Availability::Unsupported
    );
}
