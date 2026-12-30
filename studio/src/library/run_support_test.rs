//! Mounted proof that the Library and Properties repeat the runtime's own
//! answer about each step, and that asking for it never changes the document.
use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::{
    Id,
    workflow::{OpenedWorkflow, decode},
};
use lensweft_runtime::runtime_v1;
use serde_json::{Value, json};

const CASES: [(Locale, bool, f32, f32); 4] = [
    (Locale::En, false, 1440., 900.),
    (Locale::Vi, true, 1024., 768.),
    (Locale::En, true, 640., 430.),
    (Locale::Vi, false, 640., 430.),
];

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.simulate_next_frame(c);
            w.refresh();
            w.draw(c).clear(c);
        });
    }
    cx.run_until_parked();
}

fn mount(
    app: &mut TestAppContext,
    (locale, dark, width, height): (Locale, bool, f32, f32),
) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(width), px(height)));
    cx.simulate_accessibility_activation();
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.apply_theme(dark, c);
        w.activate_window();
        c.notify();
    });
    settle(cx);
    (studio, cx)
}

/// Every accessible node with this label.
fn named(cx: &mut VisualTestContext, label: &str) -> Vec<Value> {
    cx.update(|w, _| {
        let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
        tree["nodes"]
            .as_object()
            .unwrap()
            .values()
            .filter(|node| node["aria"]["label"] == label)
            .cloned()
            .collect()
    })
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(bounds.center(), gpui::Modifiers::none());
    settle(cx);
}

fn authored(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (Vec<u8>, usize) {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        (
            draft.portable_test_wire().unwrap(),
            draft.editor().undo_depth(),
        )
    })
}

/// The listed actions, each checked against the runtime rather than Studio.
fn listed(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (usize, usize) {
    studio.read_with(cx, |s, c| {
        let rows = s.library_results(c);
        let runs = rows
            .iter()
            .filter(|entry| {
                (runtime_v1::is_supported(entry.id, entry.version)
                    && !runtime_v1::needs_person(entry.id, entry.version)
                    && (cfg!(windows) || !runtime_v1::needs_web(entry.id, entry.version)))
                    || (cfg!(windows) && runtime_v1::needs_python(entry.id, entry.version))
                    || runtime_v1::is_supported_control(entry.id)
                    || entry.id == crate::catalog::TRY_ID
            })
            .count();
        (rows.len(), runs)
    })
}

#[gpui::test]
fn u1_runs_filter_lists_exactly_what_the_runtime_admits(app: &mut TestAppContext) {
    for case in CASES {
        let (locale, _, width, height) = case;
        let (studio, cx) = mount(app, case);
        if !cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.actions");
            cx.simulate_keystrokes("enter");
            settle(cx);
        }
        let before = authored(&studio, cx);
        let initial = listed(&studio, cx);
        assert_eq!(initial.0, initial.1);
        toggle_every_action(&studio, cx);
        let (all, runnable) = listed(&studio, cx);
        assert_eq!(initial, (runnable, runnable));
        assert!(runnable > 0 && runnable < all, "both kinds are listed");

        let filter = cx.debug_bounds("library-filter").unwrap();
        assert!(filter.left() >= px(0.) && filter.right() <= px(width));
        assert!(filter.bottom() <= px(height));
        assert!(filter.size.width >= px(24.) && filter.size.height >= px(24.));
        // The button says what its menu has changed, and no more.
        let mark = |cx: &mut VisualTestContext, on: bool| {
            let caption = locale.label(Msg::Source("Filter actions", "Lọc hành động"));
            let every = locale.label(Msg::Source("All actions", "Mọi hành động"));
            let mut name = format!("{caption}: {every}");
            if on {
                name = format!("{name} · {}", locale.label(SHOW_ALL));
            }
            assert_eq!(named(cx, &name).len(), 1, "{name}");
        };
        mark(cx, true);
        toggle_every_action(&studio, cx);
        assert_eq!(listed(&studio, cx), (runnable, runnable));
        mark(cx, false);

        // A match this version cannot run is offered back, never lost.
        studio.update_in(cx, |s, w, c| {
            w.focus(&s.library_search.focus_handle(c), c);
        });
        cx.simulate_input("csv.write");
        settle(cx);
        assert_eq!(listed(&studio, cx).0, 0);
        click(cx, "library-show-view-only");
        assert!(!studio.read_with(cx, |s, _| s.library_runs_only()));
        assert!(listed(&studio, cx).0 > 0);
        assert_eq!(authored(&studio, cx), before, "looking changes nothing");
    }
}

#[gpui::test]
fn u1_library_rows_say_whether_they_run(app: &mut TestAppContext) {
    for case in CASES {
        let locale = case.0;
        for (query, support) in [
            ("text.trim", RunSupport::Runs),
            ("csv.read", RunSupport::Runs),
            ("csv.write", RunSupport::EditOnly),
        ] {
            let (studio, cx) = mount(app, case);
            if !cx.update(|w, c| studio.read(c).show_panel(Panel::Actions, w)) {
                cx.simulate_keystrokes("ctrl-k");
                cx.simulate_input("view.actions");
                cx.simulate_keystrokes("enter");
                settle(cx);
            }
            studio.update_in(cx, |s, w, c| {
                w.focus(&s.library_search.focus_handle(c), c);
            });
            cx.simulate_input(query);
            settle(cx);
            // Only an action that does not run says so, on its row and in the
            // tree. The others need no word for it.
            let limited = !support.runs();
            if limited {
                click(cx, "library-show-view-only");
            }
            let sentence = locale.label(RunSupport::EditOnly.sentence());
            cx.update(|w, _| {
                let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert_eq!(
                    tree["nodes"].as_object().unwrap().values().any(|node| {
                        node["aria"]["description"]
                            .as_str()
                            .is_some_and(|text| text.starts_with(sentence))
                    }),
                    limited,
                    "{query} {locale:?}"
                );
            });
        }
    }
}

#[gpui::test]
fn u1_properties_says_whether_each_kind_of_step_runs(app: &mut TestAppContext) {
    let literal = |value: &str| json!({"kind":"literal","value":{"type":"Text","value":value}});
    let step = |id: &str, action: &str, inputs: Value, outputs: Value| {
        json!({"kind":"action","id":id,"action":action,"version":1,
            "inputs":inputs,"outputs":outputs})
    };
    let split = step(
        "split",
        "text.split",
        json!({"text": literal("a,b"), "delimiter": literal(",")}),
        json!({"parts":"parts"}),
    );
    let log = step(
        "log",
        "system.log",
        json!({"message": literal("Hi")}),
        json!({}),
    );
    let wire = json!({
        "schema_version": 1, "workflow_id": "support", "name": "Support", "revision": 1,
        "resources": [], "subflows": [], "layout": {"positions": {}},
        "variables": [
            {"id":"parts","name":"Parts","scope":"local","type":"List"},
            {"id":"part","name":"Part","scope":"local","type":"Text"},
        ],
        "body": [split, log,
            {"kind":"if","id":"check",
             "condition":{"kind":"literal","value":{"type":"Boolean","value":true}},
             "then":[],"else":[]},
            {"kind":"for_each","id":"each","items":"parts","item":"part","body":[]},
        ],
    });
    for case in CASES {
        let locale = case.0;
        let (studio, cx) = mount(app, case);
        for (id, runs) in [
            ("split", runtime_v1::is_supported("text.split", 1)),
            ("log", runtime_v1::is_supported("system.log", 1)),
            ("check", runtime_v1::is_supported_control("control.if")),
            ("each", runtime_v1::is_supported_control("control.for_each")),
        ] {
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
            else {
                panic!("synthetic workflow")
            };
            studio.update_in(cx, |s, w, c| {
                let mut draft = Draft::new(workflow);
                draft.selected = Some(Id::new(id).unwrap());
                s.replace_document(Document::Editable(Box::new(draft)), "Support", w, c);
                w.focus(&s.focus, c);
                if !s.show_panel(Panel::Properties, w) {
                    s.toggle_panel(Panel::Properties, w, c);
                }
                c.notify();
            });
            settle(cx);
            // Only a step that does not run says so.
            let line = cx.debug_bounds("r4-properties-support-notice");
            assert_eq!(line.is_none(), runs, "{id}");
            let Some(line) = line else { continue };
            assert!(line.left() >= px(0.) && line.right() <= px(case.2), "{id}");
            let sentence = locale.label(RunSupport::EditOnly.sentence());
            assert!(!named(cx, sentence).is_empty(), "{id} {locale:?}");
        }
    }
}
