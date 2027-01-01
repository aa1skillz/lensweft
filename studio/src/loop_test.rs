//! Mounted authoring of loops, by keyboard only.
use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use lensweft_editor::{Id, Scalar, Scope};
use serde_json::{Value, json};

const SIZES: [(f32, f32); 3] = [(1440., 900.), (1024., 768.), (640., 430.)];

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.simulate_next_frame(c);
            w.refresh();
            w.draw(c).clear(c);
        });
    }
}

fn keys(cx: &mut VisualTestContext, strokes: &'static str) {
    for stroke in strokes.split(' ') {
        cx.simulate_keystrokes(stroke);
        // Cards and + slots act when the key is let go, as on a real keyboard.
        let keystroke = gpui::Keystroke::parse(stroke).unwrap();
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        draw(cx);
    }
}

fn wire(variables: Value, body: Value) -> Vec<u8> {
    serde_json::to_vec(
        &json!({"schema_version":1,"workflow_id":"loops","name":"Loops",
        "revision":0,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":variables,"body":body}),
    )
    .unwrap()
}

fn mount<'a>(
    app: &'a mut TestAppContext,
    raw: &[u8],
    locale: Locale,
    (width, height): (f32, f32),
    view: View,
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let OpenedWorkflow::Editable(workflow) = decode(raw).unwrap() else {
        panic!("editable fixture")
    };
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(width), px(height)));
    cx.simulate_accessibility_activation();
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.apply_theme(locale == Locale::Vi, c);
        let mut draft = Draft::new(workflow);
        draft.view = view;
        s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
        w.activate_window();
        w.focus(&s.focus, c);
        c.notify();
    });
    draw(cx);
    (studio, cx)
}

fn body(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Value {
    studio.read_with(cx, |s, _| {
        let bytes = s.document.editable().unwrap().workflow_bytes();
        serde_json::from_slice::<Value>(&bytes).unwrap()["body"].clone()
    })
}

fn bytes(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<u8> {
    studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
}

fn undo_depth(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> usize {
    studio.read_with(cx, |s, _| {
        s.document.editable().unwrap().editor().undo_depth()
    })
}

fn names(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<String> {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        draft
            .document()
            .variables()
            .iter()
            .map(|v| v.name.clone())
            .collect()
    })
}

/// Press Tab until the wanted control has focus.
fn tab_to(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    what: &str,
    wanted: impl Fn(&Studio, &App) -> Option<FocusHandle>,
) {
    for _ in 0..160 {
        if cx.update(|w, c| wanted(studio.read(c), c).is_some_and(|f| f.is_focused(w))) {
            return;
        }
        cx.simulate_keystrokes("tab");
        draw(cx);
    }
    panic!("Tab never reached {what}");
}

fn tab_to_canvas(studio: &Entity<Studio>, cx: &mut VisualTestContext, key: &str) {
    tab_to(studio, cx, key, |s, _| {
        let controls = s.canvas_controls.borrow();
        controls.get(key).map(|control| control.focus.clone())
    });
}

fn select(studio: &Entity<Studio>, cx: &mut VisualTestContext, node: &str) {
    tab_to_canvas(studio, cx, &format!("node-{node}"));
    keys(cx, "enter");
    if cx.update(|w, c| Studio::compact(w) && studio.read(c).workbench.drawer.is_some()) {
        keys(cx, "escape");
    }
}

fn tree(cx: &mut VisualTestContext) -> String {
    cx.update(|w, _| w.debug_a11y_tree_json().unwrap())
}

fn selected(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> String {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        draft.selected.as_ref().unwrap().as_str().to_owned()
    })
}

fn add_split(cx: &mut VisualTestContext, text: &str, list: &str) {
    keys(cx, "a");
    cx.simulate_input("text.split");
    keys(cx, "enter");
    cx.simulate_input(text);
    keys(cx, "tab");
    cx.simulate_input(",");
    // The list has a ready name, which the keyboard comes to next.
    keys(cx, "tab ctrl-a");
    cx.simulate_input(list);
    keys(cx, "enter");
}

fn add_loop(cx: &mut VisualTestContext, locale: Locale, name: &str) {
    cx.simulate_input(match locale {
        Locale::En => "for each item",
        Locale::Vi => "lặp từng phần tử",
    });
    keys(cx, "enter");
    assert!(cx.debug_bounds("loop-list-0").is_some(), "loop form");
    keys(cx, "ctrl-a");
    cx.simulate_input(name);
    keys(cx, "enter");
}

/// Trim inside the current picker target, reading the named variable.
fn add_trim(studio: &Entity<Studio>, cx: &mut VisualTestContext, source: &str, output: &str) {
    // The guide that repairs a step asks for the place of the result.
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_input("text.trim");
    keys(cx, "enter");
    let choice = |s: &Studio, row: usize, variable: bool| {
        let Phase::Bindings(form) = &s.picker.as_ref()?.phase else {
            return None;
        };
        form.test_row_focus(row, variable)
    };
    tab_to(studio, cx, "source mode", |s, _| choice(s, 0, false));
    keys(cx, "space");
    for _ in 0..8 {
        tab_to(studio, cx, "source data item", |s, _| choice(s, 0, true));
        let chosen = studio.read_with(cx, |s, _| match &s.picker.as_ref().unwrap().phase {
            Phase::Bindings(form) => form.test_choice(0),
            _ => None,
        });
        if chosen.is_some_and(|label| label.starts_with(source)) {
            break;
        }
        keys(cx, "space");
    }
    tab_to(studio, cx, "destination", |s, _| choice(s, 1, false));
    for _ in 0..8 {
        let chosen = studio.read_with(cx, |s, _| match &s.picker.as_ref().unwrap().phase {
            Phase::Bindings(form) => form.test_choice(1),
            _ => None,
        });
        if chosen.is_some_and(|label| label.starts_with(output)) {
            break;
        }
        keys(cx, "space");
    }
    tab_to(studio, cx, "Add", |s, _| {
        s.picker.as_ref().map(|picker| picker.submit.clone())
    });
    keys(cx, "enter");
    studio.read_with(cx, |s, _| {
        assert!(
            s.no_open_form(),
            "Trim refused: {:?}",
            s.picker.as_ref().unwrap().error
        )
    });
    crate::studio::step_shown::one_field_at_a_time::turn_off();
}

fn run(cx: &mut VisualTestContext) {
    keys(cx, "ctrl-f5");
    // The Run button has initial focus when no input is needed.
    keys(cx, "enter");
    for _ in 0..30 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        draw(cx);
        if cx.debug_bounds("run-results-status").is_some() {
            return;
        }
    }
    panic!("no run results");
}

fn output() -> Value {
    json!([{"id":"last","name":"Last","type":"Text","scope":"output"}])
}

#[gpui::test]
fn loop_keyboard_author_save_reopen_run(app: &mut TestAppContext) {
    for (locale, extent) in [
        (Locale::En, SIZES[0]),
        (Locale::Vi, SIZES[1]),
        (Locale::En, SIZES[2]),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("loop.lwflow");
        let (studio, cx) = mount(app, &wire(output(), json!([])), locale, extent, View::Steps);
        add_split(cx, "a , b, c ", "Parts");
        assert_eq!(undo_depth(&studio, cx), 1);
        keys(cx, "a");
        add_loop(cx, locale, "Part");
        assert_eq!(undo_depth(&studio, cx), 2, "one undo for the loop");
        let authored = body(&studio, cx);
        assert_eq!(authored[1]["kind"], "for_each");
        assert_eq!(authored[1]["items"], authored[0]["outputs"]["parts"]);
        let loop_id = selected(&studio, cx);
        assert_eq!(authored[1]["id"], loop_id.as_str());

        // The empty body shows its own + slot, reached by Tab.
        let slot = format!("insert/{loop_id}/body/~");
        tab_to_canvas(&studio, cx, &slot);
        keys(cx, "enter");
        add_trim(&studio, cx, "Part", "Last");
        assert_eq!(undo_depth(&studio, cx), 3);
        let authored = body(&studio, cx);
        let trim = &authored[1]["body"][0];
        assert_eq!(trim["inputs"]["text"]["id"], authored[1]["item"]);
        assert_eq!(trim["outputs"]["text"], "last");
        let trim = trim["id"].as_str().unwrap().to_owned();

        // Every view shows the loop with the same body.
        let caption = locale.label(Msg::Source("Part in Parts", "Part trong Parts"));
        assert!(tree(cx).contains(caption));
        for view in ["alt-1", "alt-2", "alt-3"] {
            keys(cx, view);
            studio.read_with(cx, |s, _| {
                let controls = s.canvas_controls.borrow();
                for key in [format!("node-{loop_id}"), format!("node-{trim}")] {
                    assert!(controls.contains_key(&key), "{view} {key}");
                }
            });
        }

        cx.simulate_keystrokes("ctrl-shift-s");
        cx.simulate_new_path_selection(|_| Some(path.clone()));
        draw(cx);
        let saved = std::fs::read(&path).unwrap();
        let reopened = Document::open(path.clone()).unwrap();
        let reopened = reopened.editable().unwrap();
        assert_eq!(reopened.workflow_bytes(), saved, "identical bytes");
        assert_eq!(bytes(&studio, cx), saved);

        run(cx);
        // A low window shows the results in place of the steps.
        if cx.debug_bounds("results-sheet").is_some() {
            cx.simulate_keystrokes("escape");
            draw(cx);
        }
        let summary = tree(cx);
        let progress = locale.label(Msg::Source("item 3 of 3", "phần tử 3/3"));
        assert!(summary.contains(progress), "{progress} missing");
        // The final value is an Output. The other items stay withheld.
        assert!(!summary.contains("a ,"));
    }
}

#[gpui::test]
fn loop_form_without_a_list_names_a_step_that_makes_one(app: &mut TestAppContext) {
    for (locale, extent) in [(Locale::En, SIZES[1]), (Locale::Vi, SIZES[2])] {
        let (studio, cx) = mount(
            app,
            &wire(json!([]), json!([])),
            locale,
            extent,
            View::Steps,
        );
        let before = bytes(&studio, cx);
        keys(cx, "a");
        cx.simulate_input("control.for_each");
        keys(cx, "enter");
        assert!(cx.debug_bounds("loop-no-list").is_some());
        assert!(tree(cx).contains(locale.label(Msg::Source("Split text", "Tách văn bản"))));
        assert!(cx.debug_bounds("commit-insert").is_none(), "nothing to add");
        // Back to results keeps the search, and nothing was edited.
        tab_to(&studio, cx, "Back to results", |s, _| {
            let picker = s.picker.as_ref()?;
            Some(picker.cancel.clone())
        });
        keys(cx, "enter");
        assert!(studio.read_with(cx, |s, _| s.no_open_form()));
        assert_eq!(bytes(&studio, cx), before);
    }
}

fn list(id: &str, name: &str) -> Value {
    json!({"id":id,"name":name,"type":"List","scope":"local"})
}
fn text(id: &str, name: &str) -> Value {
    json!({"id":id,"name":name,"type":"Text","scope":"local"})
}
fn split(id: &str, output: &str, value: &str) -> Value {
    json!({"kind":"action","id":id,"action":"text.split","version":1,
        "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":value}},
                  "delimiter":{"kind":"literal","value":{"type":"Text","value":","}}},
        "outputs":{"parts":output}})
}
fn trim(id: &str, source: &str, output: &str) -> Value {
    json!({"kind":"action","id":id,"action":"text.trim","version":1,
        "inputs":{"text":{"kind":"variable","id":source}},"outputs":{"text":output}})
}
fn each(id: &str, items: &str, item: &str, body: Value) -> Value {
    json!({"kind":"for_each","id":id,"items":items,"item":item,"body":body})
}

/// Two lists, one loop holding a Trim and a nested loop, then a last Trim.
fn nested() -> Vec<u8> {
    wire(
        json!([
            list("files", "Files"),
            list("lines", "Lines"),
            text("file", "File"),
            text("line", "Line"),
            text("one", "One"),
            text("two", "Two"),
            text("end", "End")
        ]),
        json!([
            split("make_files", "files", "a,b"),
            split("make_lines", "lines", "x,y,z"),
            each(
                "outer",
                "files",
                "file",
                json!([
                    trim("trim_file", "file", "one"),
                    each(
                        "inner",
                        "lines",
                        "line",
                        json!([trim("trim_line", "line", "two")])
                    )
                ])
            ),
            split("tail", "lines", "q")
        ]),
    )
}

#[test]
fn every_line_of_a_loop_names_the_step_it_leaves() {
    let OpenedWorkflow::Editable(workflow) = decode(&nested()).unwrap() else {
        panic!("editable")
    };
    let draft = Draft::new(workflow);
    let graph = Graph::new(draft.root(), draft.editor().orientation());
    let names = |arrows: &[crate::graph::Arrow]| {
        let name = |source: crate::graph::Source| {
            source.map_or("start".to_owned(), |node| node.id().as_str().to_owned())
        };
        arrows
            .iter()
            .map(|arrow| name(arrow.source))
            .collect::<Vec<_>>()
    };
    // Into each card in reading order, then into End.
    assert_eq!(
        names(&graph.arrows),
        [
            "start",
            "make_files",
            "make_lines",
            "outer",
            "trim_file",
            "inner",
            "outer",
            "tail"
        ]
    );
    // The way back up belongs to the loop itself.
    assert_eq!(names(&graph.returns), ["inner", "outer"]);
}

fn part_count(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> usize {
    studio.read_with(cx, |s, c| match &s.picker.as_ref().unwrap().phase {
        Phase::Loop(form) => form.controls(c).len(),
        _ => 0,
    })
}

#[gpui::test]
fn loop_properties_change_list_and_rename_item(app: &mut TestAppContext) {
    for (locale, extent) in [(Locale::En, SIZES[0]), (Locale::Vi, SIZES[2])] {
        let (studio, cx) = mount(app, &nested(), locale, extent, View::Steps);
        tab_to_canvas(&studio, cx, "node-outer");
        keys(cx, "enter");
        let saved = bytes(&studio, cx);
        // The lists that can be gone through, then the name of the item.
        let part = |at: usize| {
            move |s: &Studio, c: &App| match &s.picker.as_ref()?.phase {
                Phase::Loop(form) => form.controls(c).get(at).cloned(),
                _ => None,
            }
        };
        tab_to(&studio, cx, "the other list", part(1));
        assert!(
            part_count(&studio, cx) == 3,
            "both lists offered, and a name"
        );
        // Choosing is no edit yet, and Escape drops it.
        keys(cx, "enter");
        assert_eq!(undo_depth(&studio, cx), 0);
        assert!(studio.read_with(cx, |s, c| s.step_form_changed(c)));
        keys(cx, "escape");
        assert!(studio.read_with(cx, |s, c| !s.step_form_changed(c)));
        assert_eq!(bytes(&studio, cx), saved);

        tab_to(&studio, cx, "the other list", part(1));
        keys(cx, "enter");
        tab_to(&studio, cx, "Item name", part(2));
        // A name in use is refused in place, and the draft is unchanged.
        keys(cx, "ctrl-a");
        cx.simulate_input("line");
        keys(cx, "enter");
        assert!(studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error.is_some()));
        assert_eq!(undo_depth(&studio, cx), 0);
        keys(cx, "ctrl-a");
        cx.simulate_input("Document");
        keys(cx, "enter");
        // Both go in together, so one undo takes both back.
        assert!(names(&studio, cx).contains(&"Document".to_owned()));
        assert_eq!(body(&studio, cx)[2]["items"], "lines");
        assert_eq!(undo_depth(&studio, cx), 1);
        assert_eq!(
            body(&studio, cx)[2]["body"][0]["inputs"]["text"]["id"],
            "file"
        );

        studio.update_in(cx, |s, w, c| w.focus(&s.focus, c));
        keys(cx, "ctrl-z");
        assert!(names(&studio, cx).contains(&"File".to_owned()));
        let strip = |raw: &[u8]| {
            let mut value: Value = serde_json::from_slice(raw).unwrap();
            value["revision"] = json!(0);
            value
        };
        assert_eq!(strip(&bytes(&studio, cx)), strip(&saved));
    }
}

#[gpui::test]
fn loop_moves_duplicates_and_deletes_with_its_body(app: &mut TestAppContext) {
    for (locale, extent, view) in [
        (Locale::En, SIZES[0], View::Steps),
        (Locale::Vi, SIZES[1], View::Flowchart),
        (Locale::En, SIZES[2], View::Steps),
    ] {
        let (studio, cx) = mount(app, &nested(), locale, extent, view);
        let original = body(&studio, cx);
        select(&studio, cx, "outer");
        keys(cx, "alt-down");
        assert_eq!(body(&studio, cx)[3], original[2], "moved with its body");
        keys(cx, "ctrl-z");
        assert_eq!(body(&studio, cx), original);

        select(&studio, cx, "outer");
        tab_to_canvas(&studio, cx, "node-outer");
        keys(cx, "ctrl-d");
        let copied = body(&studio, cx);
        assert_eq!(copied[2], original[2]);
        let copy = &copied[3];
        assert_eq!(copy["kind"], "for_each");
        assert_eq!(selected(&studio, cx), copy["id"].as_str().unwrap());
        assert_eq!(copy["items"], "files");
        assert_ne!(copy["item"], "file");
        // Steps in the copy read the copied item, not the original one.
        assert_eq!(copy["body"][0]["inputs"]["text"]["id"], copy["item"]);
        let inner = &copy["body"][1];
        assert_eq!(inner["body"][0]["inputs"]["text"]["id"], inner["item"]);
        let after = names(&studio, cx);
        assert!(after.contains(&"File 2".into()) && after.contains(&"Line 2".into()));
        assert_eq!(undo_depth(&studio, cx), 1);
        keys(cx, "ctrl-z");
        assert_eq!(body(&studio, cx), original);
        assert!(!names(&studio, cx).contains(&"File 2".into()));

        select(&studio, cx, "outer");
        tab_to_canvas(&studio, cx, "node-outer");
        keys(cx, "delete");
        assert_eq!(body(&studio, cx).as_array().unwrap().len(), 3);
        assert_eq!(undo_depth(&studio, cx), 1);
        keys(cx, "ctrl-z");
        assert_eq!(body(&studio, cx), original);
    }
}

#[gpui::test]
fn loop_item_is_a_source_inside_its_body_only(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, &nested(), Locale::En, SIZES[0], View::Steps);
    let sources = |cx: &mut VisualTestContext, after: &str, action: &str| {
        select(&studio, cx, after);
        keys(cx, "a");
        cx.simulate_input(action);
        keys(cx, "enter");
        let offered = studio.read_with(cx, |s, _| {
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!("form")
            };
            (form.test_choices(0), form.test_choices(1))
        });
        keys(cx, "escape");
        if studio.read_with(cx, |s, _| s.picker.is_some()) {
            keys(cx, "escape");
        }
        offered
    };
    for action in ["text.trim", "text.length"] {
        // A name stands alone in the menu; where a list adds its origin, it follows the name.
        let has = |rows: &[String], name: &str| {
            rows.iter().any(|row| row.split(" · ").next() == Some(name))
        };
        let (inner, output) = sources(cx, "trim_line", action);
        assert!(
            has(&inner, "Line") && has(&inner, "File"),
            "{action}: {inner:?}"
        );
        // The loop alone writes its item.
        assert!(!has(&output, "Line") && !has(&output, "File"), "{output:?}");
        let (outer, _) = sources(cx, "trim_file", action);
        assert!(has(&outer, "File") && !has(&outer, "Line"), "{outer:?}");
        let (outside, _) = sources(cx, "tail", action);
        assert!(
            !has(&outside, "File") && !has(&outside, "Line"),
            "{outside:?}"
        );
    }
}

/// Cycle a choice of the open form until it names the wanted variable.
fn choose_row(studio: &Entity<Studio>, cx: &mut VisualTestContext, row: usize, wanted: &str) {
    for _ in 0..12 {
        tab_to(studio, cx, "choice", |s, _| {
            match &s.picker.as_ref()?.phase {
                Phase::Bindings(form) => form.test_row_focus(row, false),
                _ => None,
            }
        });
        let chosen = studio.read_with(cx, |s, _| match &s.picker.as_ref().unwrap().phase {
            Phase::Bindings(form) => form.test_choice(row),
            _ => None,
        });
        if chosen.is_some_and(|label| label.starts_with(wanted)) {
            return;
        }
        keys(cx, "space");
    }
    panic!("row {row} never offers {wanted}");
}

#[gpui::test]
fn loop_item_can_be_chosen_and_changed_as_the_file_to_read(app: &mut TestAppContext) {
    for (locale, extent) in [
        (Locale::En, SIZES[0]),
        (Locale::Vi, SIZES[1]),
        (Locale::En, SIZES[2]),
    ] {
        let (studio, cx) = mount(app, &nested(), locale, extent, View::Steps);
        // The guide that repairs a step asks for the place of the result.
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        let submit = |cx: &mut VisualTestContext| {
            tab_to(&studio, cx, "Apply", |s, _| {
                s.picker.as_ref().map(|picker| picker.submit.clone())
            });
            keys(cx, "enter");
            studio.read_with(cx, |s, _| {
                let refused = s.picker.as_ref().map(|picker| &picker.error);
                assert!(refused.is_none(), "{refused:?}");
            });
        };
        let source = |cx: &mut VisualTestContext| {
            let body = body(&studio, cx);
            let step = &body[2]["body"][1]["body"][1];
            assert_eq!(step["action"], "file.read_text");
            step["inputs"]["path"].clone()
        };
        select(&studio, cx, "trim_line");
        keys(cx, "a");
        cx.simulate_input("file.read_text");
        keys(cx, "enter");
        choose_row(&studio, cx, 0, "Line ");
        choose_row(&studio, cx, 2, "End");
        submit(cx);
        assert_eq!(source(cx), json!({"kind":"variable","id":"line"}));
        assert_eq!(undo_depth(&studio, cx), 1);

        // Enter on the saved step goes into its form, with its own choice. It
        // takes the outer item, which is kept when the field is left.
        crate::studio::step_shown::one_field_at_a_time::turn_off();
        draw(cx);
        let step = selected(&studio, cx);
        tab_to_canvas(&studio, cx, &format!("node-{step}"));
        keys(cx, "enter");
        let opened = studio.read_with(cx, |s, _| match &s.picker.as_ref().unwrap().phase {
            Phase::Bindings(form) => form.test_choice(0),
            _ => None,
        });
        assert!(opened.is_some_and(|label| label.split(" · ").next() == Some("Line")));
        tab_to(&studio, cx, "file data picker", |s, _| {
            match &s.picker.as_ref()?.phase {
                Phase::Bindings(form) => form.test_row_focus(0, false),
                _ => None,
            }
        });
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert!(studio.read_with(cx, |s, _| {
            matches!(&s.picker.as_ref().unwrap().phase, Phase::Bindings(form) if form.list_open())
        }));
        cx.simulate_keystrokes("f enter");
        draw(cx);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        draw(cx);
        keys(cx, "tab");
        assert_eq!(source(cx), json!({"kind":"variable","id":"file"}));
        assert_eq!(undo_depth(&studio, cx), 2);
        keys(cx, "ctrl-z");
        assert_eq!(source(cx), json!({"kind":"variable","id":"line"}));
    }
}

#[gpui::test]
fn a_loop_is_entered_and_folded_in_steps(app: &mut TestAppContext) {
    for locale in [Locale::En, Locale::Vi] {
        let (studio, cx) = mount(app, &nested(), locale, SIZES[0], View::Steps);
        keys(cx, "home down down");
        assert_eq!(selected(&studio, cx), "outer");
        assert!(tree(cx).contains(locale.label(Msg::Source("Loop body", "Thân vòng lặp"))));
        keys(cx, "right");
        assert_eq!(selected(&studio, cx), "trim_file");
        keys(cx, "left");
        assert_eq!(selected(&studio, cx), "outer");
        assert!(cx.debug_bounds("steps-title-trim_file").is_some());
        keys(cx, "left");
        assert!(cx.debug_bounds("steps-title-trim_file").is_none());
        keys(cx, "right");
        assert!(cx.debug_bounds("steps-title-trim_file").is_some());
    }
}

#[gpui::test]
fn loop_flowchart_draws_its_body_between_card_and_return(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, &nested(), Locale::En, SIZES[0], View::Flowchart);
    for view in ["alt-1", "alt-4"] {
        keys(cx, view);
        assert!(cx.debug_bounds("flowchart-loop-body").is_some());
        studio.read_with(cx, |s, _| {
            let controls = s.canvas_controls.borrow();
            let at = |key: &str| controls[&format!("node-{key}")].bounds.get();
            let along = |key: &str| {
                let bounds = at(key);
                if view == "alt-1" {
                    bounds.top()
                } else {
                    bounds.left()
                }
            };
            let order = ["outer", "trim_file", "inner", "trim_line", "tail"].map(along);
            assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{order:?}");
        });
    }
}

#[gpui::test]
fn loop_variables_tab_and_lens_name_the_loop(app: &mut TestAppContext) {
    for (locale, variable, expected) in [
        (Locale::En, "file", "Each item of a loop"),
        (Locale::Vi, "file", "Từng phần tử của vòng lặp"),
        (Locale::En, "files", "#3 · For each item: uses it"),
        (
            Locale::Vi,
            "files",
            "#3 · Lặp từng phần tử: dùng mục dữ liệu này",
        ),
    ] {
        let (studio, cx) = mount(app, &nested(), locale, SIZES[0], View::Steps);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let id = Id::new(variable).unwrap();
            let declared = draft.document().variables();
            let found = declared.iter().find(|v| v.id == id).unwrap();
            assert_eq!(found.scope, Scope::Local);
            let lens = super::binding_lens_query::inspect_declaration(draft, &id).unwrap();
            assert_eq!(lens.loops, 1);
            if variable == "files" {
                let step = lens.steps.iter().find(|step| step.node.as_str() == "outer").unwrap();
                assert_eq!(step.ordinal, 3);
                assert!(step.reads && !step.writes);
                assert!(matches!(draft.node(&step.node), Some(Node::ForEach { items, .. }) if items == &id));
            }
        });
        studio.update_in(cx, |s, w, c| {
            let draft = s.document.editable().unwrap();
            let id = Id::new(variable).unwrap();
            let lens = super::binding_lens_query::inspect_declaration(draft, &id).unwrap();
            s.show_binding_lens(lens, w, c)
        });
        draw(cx);
        assert!(tree(cx).contains(expected), "{expected}");
    }
}

#[test]
fn loop_items_are_text() {
    // The item reads as Text everywhere a variable type is shown.
    let OpenedWorkflow::Editable(workflow) = decode(&nested()).unwrap() else {
        panic!("editable")
    };
    let draft = Draft::new(workflow);
    let Some(Node::ForEach { item, .. }) = draft.document().body().get(2) else {
        panic!("loop")
    };
    let declared = draft.document().variables();
    assert_eq!(
        declared.iter().find(|v| &v.id == item).unwrap().ty,
        Scalar::Text
    );
}

#[path = "review3_loop_test.rs"]
mod review3_loop_test;

#[path = "if_editing_test.rs"]
mod if_editing_test;

#[gpui::test]
fn control_leaf_refuses_a_jump_outside_any_loop_without_an_edit(app: &mut TestAppContext) {
    for (locale, query) in [
        (Locale::En, "control.break"),
        (Locale::Vi, "control.continue"),
    ] {
        let (studio, cx) = mount(
            app,
            &wire(json!([]), json!([])),
            locale,
            SIZES[0],
            View::Steps,
        );
        let before = bytes(&studio, cx);
        keys(cx, "a");
        cx.simulate_input(query);
        draw(cx);
        assert!(tree(cx).contains(locale.label(library::LOOP_ONLY)));
        keys(cx, "enter");
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(locale.label(library::CHOOSE_LOOP))
            );
            assert!(s.last_report().is_none());
        });
        keys(cx, "escape");
        assert_eq!(bytes(&studio, cx), before);
        assert_eq!(undo_depth(&studio, cx), 0);
    }
}

#[gpui::test]
fn control_leaf_nested_slots_undo_reopen_and_run(app: &mut TestAppContext) {
    let raw = wire(
        json!([list("parts", "Parts"), text("part", "Part")]),
        json!([
            split("split", "parts", "a,b"),
            each(
                "each",
                "parts",
                "part",
                json!([
                    {"kind":"if","id":"check","version":2,
                     "condition":{"kind":"literal","value":{"type":"Boolean","value":true}},
                     "then":[{"kind":"try","id":"tried","version":1,"attempts":2,"wait_seconds":0,
                              "body":[],"catch":[]}],"else":[]}
                ])
            )
        ]),
    );
    let (studio, cx) = mount(app, &raw, Locale::En, SIZES[0], View::Steps);
    let mut ids = Vec::new();
    for (depth, (slot, query, kind)) in [
        (
            "insert/each/body/check/then/tried/catch/~",
            "control.break",
            "break",
        ),
        (
            "insert/each/body/check/then/tried/try/~",
            "control.continue",
            "continue",
        ),
        ("insert/each", "control.stop", "stop"),
    ]
    .into_iter()
    .enumerate()
    {
        tab_to_canvas(&studio, cx, slot);
        keys(cx, "enter");
        cx.simulate_input(query);
        keys(cx, "enter");
        let node = selected(&studio, cx);
        let authored = body(&studio, cx);
        let tried = &authored[1]["body"][0]["then"][0];
        let step = match kind {
            "break" => &tried["catch"][0],
            "continue" => &tried["body"][0],
            _ => &authored[2],
        };
        assert_eq!(*step, json!({"kind":kind, "id":node, "version":1}));
        ids.push(node);
        assert_eq!(undo_depth(&studio, cx), depth + 1);
        keys(cx, "ctrl-z");
        assert_eq!(undo_depth(&studio, cx), depth);
        keys(cx, "ctrl-shift-z");
        assert_eq!(body(&studio, cx), authored);
    }
    let authored = body(&studio, cx);
    for view in ["alt-1", "alt-2", "alt-3"] {
        keys(cx, view);
        studio.read_with(cx, |s, _| {
            let controls = s.canvas_controls.borrow();
            for id in &ids {
                assert!(controls.contains_key(&format!("node-{id}")), "{view} {id}");
            }
            assert!(s.last_report().is_none());
        });
    }
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("control.lwflow");
    cx.simulate_keystrokes("ctrl-shift-s");
    cx.simulate_new_path_selection(|_| Some(path.clone()));
    draw(cx);
    let reopened = Document::open(path).unwrap();
    assert_eq!(
        reopened.editable().unwrap().workflow_bytes(),
        bytes(&studio, cx)
    );
    run(cx);
    studio.read_with(cx, |s, _| {
        let report = s.last_report().unwrap();
        assert_eq!(
            report.terminal,
            lensweft_runtime::runtime_v1::Terminal::WorkflowStopped
        );
        assert!(report.caught.is_empty() && report.outputs.is_empty());
        assert_eq!(report.events.last().unwrap().node.as_str(), ids[2]);
        assert!(
            report
                .events
                .iter()
                .all(|event| event.node.as_str() != ids[0])
        );
        assert!(
            report
                .events
                .iter()
                .any(|event| event.node.as_str() == ids[1])
        );
    });
    assert_eq!(body(&studio, cx), authored);
}

#[gpui::test]
fn control_leaf_captions_in_steps_and_flowchart(app: &mut TestAppContext) {
    let raw = wire(
        json!([list("parts", "Parts"), text("part", "Part")]),
        json!([
            split("split", "parts", "a,b"),
            each("each", "parts", "part", json!([{
                "kind":"try","version":1,"id":"attempt","attempts":1,"wait_seconds":0,
                "body":[{"kind":"continue","version":1,"id":"skip"}],
                "catch":[{"kind":"break","version":1,"id":"leave"}]
            }])),
            {"kind":"stop","version":1,"id":"finish"}
        ]),
    );
    for (locale, captions) in [
        (Locale::En, ["Next iteration", "Exit loop", "End run"]),
        (
            Locale::Vi,
            ["Sang lượt tiếp theo", "Thoát vòng lặp", "Kết thúc lần chạy"],
        ),
    ] {
        let (_studio, cx) = mount(app, &raw, locale, (1920., 1080.), View::Steps);
        for view in ["alt-3", "alt-1", "alt-2"] {
            keys(cx, view);
            let accessible = tree(cx);
            for caption in captions {
                assert!(
                    accessible.contains(&format!(". {caption}. ")),
                    "{view}: {caption}"
                );
            }
        }
    }
}
