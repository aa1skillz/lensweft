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

#[allow(dead_code, reason = "shared runtime test fixtures")]
mod tables {
    include!("../../../crates/lensweft-runtime/tests/support/tables.rs");
}
#[allow(dead_code, reason = "shared runtime test fixtures")]
mod typed {
    include!("../../../crates/lensweft-runtime/tests/support/typed.rs");
}

fn table_consumer(action: &str, version: u32) -> Value {
    use tables::*;
    use typed::*;

    let node = "consumer";
    let left = "source";
    let right = "other";
    let caption = "Key";
    let exact = text(false);
    let rule = rule(left, caption, &exact, "eq", &[typed("A")]);
    match (action, version) {
        ("data.filter", 1) => filter(node, left, &[(caption, "eq", "A")], "out"),
        ("data.filter", 2) => typed_filter(node, left, ["all", "keep"], &[rule], "out"),
        ("data.validate", 1) => step(
            node,
            action,
            json!({"table":from(left),"schema":rules(left,&[(caption,"eq","A")])}),
            json!({"valid":"out","errors":"extra"}),
        ),
        ("data.sort", 1) => sort(node, left, &[(caption, "asc")], "out"),
        ("data.sort", 2) => typed_sort(node, left, &[(caption, "asc", exact)], "out"),
        ("data.group", 1) => group(node, left, &[caption], "Count", "out"),
        ("data.group", 2) => typed_group(
            node,
            left,
            &[(caption, false, false)],
            ["share", "refuse"],
            &[work(left, "Count", "count_rows", None)],
            "out",
        ),
        ("data.map_columns", 2) => typed_columns(
            node,
            left,
            ["keep", "empty"],
            &[("Copy", cell(left, caption))],
            "out",
        ),
        ("data.lookup", 2) => typed_lookup(
            node,
            left,
            "all",
            &[rule],
            (caption, None, "refuse"),
            "text",
        ),
        ("data.deduplicate", 1) => step(
            node,
            action,
            json!({"table":from(left),"keys":keys(left,&[caption]),
                   "policy":literal("Text",json!("keep_first"))}),
            json!({"table":"out","duplicates":"extra"}),
        ),
        ("data.join", 1) => step(
            node,
            action,
            json!({"left":from(left),"right":from(right),"keys":pairs(left,right,&[(caption,caption)]),
                   "mode":literal("Text",json!("inner")),
                   "cardinality":literal("Text",json!("one_to_one"))}),
            json!({"table":"out","unmatched":"extra"}),
        ),
        ("data.join", 2) => typed_join(
            node,
            [left, right],
            &[([caption, caption], [exact.clone(), exact], false)],
            ["keep", "refuse"],
            None,
            ["out", "extra"],
        ),
        ("data.join", 3) => {
            let column = |table| {
                json!({"table_id":table,"provider_id":"p","schema_id":"s",
                "schema_revision":"r","column_id":token(caption)})
            };
            let pair = json!({"left":column(left),"right":column(right),
                "compare":{"left":exact,"right":exact,"ignore_spaces":false}});
            let mut compare = step(
                node,
                action,
                json!({"left":from(left),"right":from(right),"options":literal("JSON",json!({
                    "pairs":[pair],"values":[],"rows":"all",
                    "status":{"name":"Status","only_left":"Left","only_right":"Right","same":"Same"}
                }))}),
                json!({"table":"out"}),
            );
            compare["version"] = json!(version);
            compare
        }
        _ => panic!("missing a structured input fixture for {action}@{version}"),
    }
}

#[test]
fn structured_workflow_inputs_agree_with_preflight_across_the_catalog() {
    use lensweft_catalog::{ENTRIES, FieldType, Kind, Role, resolve};
    use lensweft_editor::{
        EditError, Scalar, Scope, Variable, WorkflowDocument,
        workflow::column_identity::saved::decode_for_run,
    };
    use runtime_v1::{Failure, Finding};
    use tables::*;

    // No runnable action can get these two kinds from a top-level Input.
    for ty in [Scalar::Json, Scalar::List] {
        let declaration = Variable {
            id: id("source"),
            name: "Input".into(),
            ty,
            scope: Scope::Input,
        };
        assert_eq!(
            WorkflowDocument::with_variables(id("demo"), 7, vec![], vec![declaration]),
            Err(EditError::InvalidScope)
        );
    }

    let columns = [
        (column("source", "Key"), "Key".into()),
        (column("other", "Key"), "Key".into()),
    ];
    let open = |bytes: &[u8]| match decode_for_run(bytes) {
        Ok(OpenedWorkflow::Editable(draft)) => draft,
        Ok(OpenedWorkflow::ReadOnly(_)) => panic!("expected an editable fixture"),
        Err(error) => panic!("expected an editable fixture: {error:?}"),
    };
    let check = |document: &WorkflowDocument, source: Option<&str>| {
        let findings = runtime_v1::check(document, &columns, false);
        let expected = source.map(|source| Finding {
            node: Some(id("consumer")),
            failure: Failure::InvalidBinding,
            variable: Some(id(source)),
        });
        let node = document.body().last().unwrap();
        let support = RunSupport::of_node(document, node);
        assert_eq!(findings.as_slice(), expected.as_slice(), "{node:?}");
        assert_eq!(support.runs(), findings.is_empty(), "{node:?}");
        if source.is_some() {
            assert_eq!(support, RunSupport::ValueRefused, "{node:?}");
        }
    };

    for (action, version) in ENTRIES
        .iter()
        .flat_map(|entry| (1..=9).map(|v| (entry.id, v)))
    {
        let Ok(entry) = resolve(action, Some(version)) else {
            continue;
        };
        let Kind::Action(descriptor) = &entry.kind else {
            continue;
        };
        if !runtime_v1::is_supported(action, version) && !runtime_v1::needs_python(action, version)
        {
            continue;
        }

        let (candidate, sources): (Value, Vec<&str>) = match (action, version) {
            ("system.log", 1) => (
                step(
                    "consumer",
                    action,
                    json!({"message":{"kind":"text_parts",
                    "parts":[{"kind":"row_count","id":"source"}]}}),
                    json!({}),
                ),
                vec!["source"],
            ),
            ("script.javascript" | "script.python", 2) => {
                let mut node = step(
                    "consumer",
                    action,
                    json!({"script":literal("JSON",json!({
                        "code": if action == "script.python" { "output['value'] = 'done'" }
                                else { "return {value: 'done'};" },
                        "seconds":5, "inputs":[{"name":"table","id":"source","type":"DataTable"}],
                        "results":[{"name":"value","type":"Text"}]
                    }))}),
                    json!({"value":"text"}),
                );
                node["version"] = json!(version);
                (node, vec!["source"])
            }
            ("text.format", 1) => (
                step(
                    "consumer",
                    action,
                    json!({"template":literal("Text",json!("{name}")),
                    "values":from("record")}),
                    json!({"text":"text"}),
                ),
                vec!["record"],
            ),
            _ => {
                let fields = descriptor.fields.iter().filter(|field| {
                    field.role != Role::Output
                        && matches!(field.ty, FieldType::DataTable | FieldType::Record)
                });
                let mut fields = fields.peekable();
                if fields.peek().is_none() {
                    continue;
                }
                let candidate = table_consumer(action, version);
                let sources = fields
                    .map(
                        |field| match candidate["inputs"][field.key]["id"].as_str() {
                            Some("source") => "source",
                            Some("other") => "other",
                            _ => panic!("missing fixture for {action}@{version} {}", field.key),
                        },
                    )
                    .collect();
                (candidate, sources)
            }
        };

        let make = |input: Option<&str>| {
            let mut variables = vec![
                ("out", "DataTable", "output"),
                ("extra", "DataTable", "output"),
                ("text", "Text", "output"),
            ];
            let mut body = Vec::new();
            for source in &sources {
                let (kind, producer) = if *source == "record" {
                    (
                        "Record",
                        read_from(
                            "file_info",
                            "file.info",
                            literal("FilePath", json!("demo.csv")),
                            source,
                        ),
                    )
                } else {
                    (
                        "DataTable",
                        read(&format!("read_{source}"), "demo.csv", source),
                    )
                };
                let scope = if input == Some(*source) {
                    "input"
                } else {
                    body.push(producer);
                    "local"
                };
                variables.push((source, kind, scope));
            }
            body.push(candidate.clone());
            wire(&variables, body)
        };
        if runtime_v1::needs_python(action, version) {
            check_python_input(&make(Some("source")));
            continue;
        }
        check(open(&make(None)).editor().document(), None);
        for source in &sources {
            check(open(&make(Some(source))).editor().document(), Some(source));
        }
    }

    // A caller can give a table to a subflow without involving the host.
    let mut parent: Value = serde_json::from_slice(&wire(
        &[("source", "DataTable", "local")],
        vec![
            read("read_source", "demo.csv", "source"),
            json!({"id":"call_child","kind":"call","version":1,"subflow":"child",
                    "inputs":{"given":from("source")},"outputs":{}}),
        ],
    ))
    .unwrap();
    parent["subflows"] = json!([{"id":"child","name":"Child","layout":{"positions":{}},
        "variables":[{"id":"given","name":"Given","type":"DataTable","scope":"input"}],
        "body":[step("consumer","system.log",json!({"message":{"kind":"text_parts",
            "parts":[{"kind":"row_count","id":"given"}]}}),json!({}))]}]);
    let draft = open(&serde_json::to_vec(&parent).unwrap());
    assert!(runtime_v1::check(draft.editor().document(), &[], false).is_empty());
    let subflow = draft.open_subflow(&id("child")).unwrap();
    let document = subflow.editor().document();
    assert_eq!(
        RunSupport::of_node(document, &document.body()[0]),
        RunSupport::Runs
    );
}

/// The ordinary Check excludes Python. Exercise its consented planner without
/// launching an interpreter, and prove the refusal is before dispatch.
fn check_python_input(wire: &[u8]) {
    use lensweft_runtime::runtime_v1::*;
    use lensweft_wait::{Deadline, StopSignal};
    use std::time::Duration;

    struct NoDispatch(PythonInterpreter);

    impl PythonHost for NoDispatch {
        fn interpreter(&self) -> &PythonInterpreter {
            &self.0
        }
        fn execute(
            &self,
            _: PythonDispatch<'_>,
            _: &dyn Fn() -> bool,
        ) -> Result<lensweft_script::Report, PythonFailure> {
            panic!("a structured host input must be refused before dispatch");
        }
    }

    let host = NoDispatch(PythonInterpreter {
        path: std::env::current_exe()
            .unwrap()
            .with_file_name("python.exe"),
        version: [3, 12, 3],
        file_id: [1; 24],
    });
    let OpenedWorkflow::Editable(draft) = decode(wire).unwrap() else {
        panic!("expected an editable Python fixture");
    };
    let document = draft.editor().document();
    let key = tables::run_key(wire);
    let consent = ConfirmedPython::after_consent(
        key.clone(),
        python_needs(document, host.interpreter()).unwrap(),
    );
    let report = run_with_python(
        Request {
            workflow: wire,
            workflow_id: &key.workflow_id,
            revision: key.revision,
            revision_hash: key.revision_hash,
            generation: key.generation,
            inputs: &Default::default(),
            control: &StopSignal::default().control(),
            deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
        },
        Host::default(),
        consent,
        &host,
        &|_| {},
    )
    .report;
    assert_eq!(report.terminal, Terminal::Rejected(Failure::InvalidBinding));
    assert_eq!(report.rejected_node, Some(tables::id("consumer")));
    assert_eq!(
        RunSupport::of_node(document, &document.body()[0]),
        RunSupport::ValueRefused
    );
}
