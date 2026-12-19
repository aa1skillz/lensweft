use super::*;
use gpui::TestAppContext;
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use lensweft_editor::{Input, Scalar, Scope};
use serde_json::{Value, json};

#[gpui::test]
fn author_and_test_split_without_a_predeclared_list(cx: &mut TestAppContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(800.), px(600.)));
    let fixture = include_bytes!("../samples/test-portable-split.lwflow");
    let mut empty: Value = serde_json::from_slice(fixture).unwrap();
    empty["body"] = json!([]);
    empty["variables"] = json!([]);
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&empty).unwrap()).unwrap()
    else {
        panic!("empty workflow should be editable")
    };
    studio.update_in(cx, |s, window, app| {
        s.document = Document::Editable(Box::new(Draft::new(workflow)));
        window.focus(&s.search_trigger, app);
        app.notify();
    });

    // "split" also offers PDF Split. Type the canonical Text action identity
    // through the real Picker rather than relying on free-text result order.
    cx.simulate_keystrokes("a");
    cx.simulate_input("text.split");
    cx.run_until_parked();
    cx.update(|w, app| {
        let s = studio.read(app);
        let picker = s.picker.as_ref().unwrap();
        assert!(picker.searching() && picker.phase.focus_handle(app).is_focused(w));
        let results = picker.search_results(app);
        let mut authorable = results.iter().filter(|entry| entry.can_insert());
        let entry = authorable.next().expect("Text Split v1 is authorable");
        assert_eq!((entry.id, entry.version), ("text.split", 1));
        assert!(
            authorable.next().is_none(),
            "canonical search is unambiguous"
        );
        assert!(picker.result_focus(entry).is_rendered(w));
    });
    cx.simulate_keystrokes("enter");
    cx.update(|w, app| {
        let s = studio.read(app);
        let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
            panic!("the keyboard must enter the Text Split binding form");
        };
        assert!(!form.editing());
        let controls = form.controls(app);
        assert!(controls[0].is_rendered(w) && controls[0].is_focused(w));
    });
    assert!(cx.debug_bounds("pdf-split-list-destination").is_none());
    cx.simulate_input("Đơn/007//");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("/");
    // Submit before choosing a destination. Validation must lead to the
    // only available List choice, not leave focus on the delimiter.
    cx.simulate_keystrokes("enter");
    studio.read_with(cx, |s, _| {
        let picker = s
            .picker
            .as_ref()
            .expect("incomplete draft should retain the form");
        assert_eq!(picker.error, Some(Locale::En.label(Msg::SelectList)));
        assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
    });
    cx.simulate_keystrokes("space");
    cx.simulate_input("Segments");
    cx.simulate_keystrokes("enter");

    let encoded = studio.read_with(cx, |s, _| {
        assert!(s.picker.is_none(), "split insertion is still open");
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        let [variable] = draft.document().variables() else {
            panic!("missing typed List")
        };
        assert_eq!((variable.ty, variable.scope), (Scalar::List, Scope::Local));
        let Some(Node::Action {
            action: step @ Action::Catalog(action),
            ..
        }) = draft.selected_node()
        else {
            panic!("missing authored Split")
        };
        assert_eq!(step.id(), "text.split");
        assert_eq!(
            action.bindings().inputs["delimiter"],
            Input::Text("/".into())
        );
        assert_eq!(action.bindings().outputs["parts"], variable.id);
        draft.portable_test_wire().unwrap()
    });
    cx.simulate_keystrokes("ctrl-k p o r t a b l e enter");
    studio.update(cx, |s, app| {
        assert!(s.palette.is_none() && s.test_panel.is_none());
        assert_eq!(
            s.status_text().as_ref(),
            Locale::En.format(Pattern::PortableSplitComplete { count: 4 })
        );
        s.locale = Locale::Vi;
        assert_eq!(
            s.status_text().as_ref(),
            Locale::Vi.format(Pattern::PortableSplitComplete { count: 4 })
        );
        assert_eq!(
            s.document.editable().unwrap().portable_test_wire().unwrap(),
            encoded
        );
        app.notify();
    });
    cx.simulate_keystrokes("ctrl-z");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(draft.document().body().is_empty() && draft.document().variables().is_empty());
        assert_eq!(draft.editor().undo_depth(), 0);
    });
}
