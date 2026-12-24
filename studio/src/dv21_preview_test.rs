//! Real Studio presentation only. No runtime dispatch, data grant, or second workflow model.
use crate::{
    catalog::{Locale, Msg},
    model::Document,
    studio::{Studio, bind_keys},
};
use gpui::{Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext, px, size};
use lensweft_editor::{
    Action, Bindings, Date, EditorSession, Id, Input, Node, Scalar, Scope, Variable,
    WorkflowDocument, workflow::WorkflowDraft,
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
};

const AXES: [&str; 4] = [
    "ea-support-action",
    "ea-support-step",
    "ea-support-effect",
    "ea-support-run",
];

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn text(value: &str) -> Input {
    Input::Text(value.to_owned())
}

fn fixture(path: &Path) -> WorkflowDocument {
    let action = |name, catalog, inputs: &[(&str, Input)], output, destination| Node::Action {
        id: id(name),
        action: Action::catalog(
            catalog,
            1,
            Bindings {
                inputs: inputs
                    .iter()
                    .map(|(key, value)| (key.to_string(), value.clone()))
                    .collect(),
                outputs: [(String::from(output), id(destination))].into(),
            },
        )
        .unwrap(),
    };
    let document = WorkflowDocument::with_variables(
        id("dv21_preview"),
        1,
        vec![
            action(
                "trim",
                "text.trim",
                &[("text", text("  0007  "))],
                "text",
                "trimmed",
            ),
            action(
                "replace",
                "text.replace",
                &[("text", text("A/X")), ("from", text("/")), ("to", text(""))],
                "text",
                "rewritten",
            ),
            action(
                "month",
                "date.boundary",
                &[
                    ("value", Input::Date(Date::from_wire("2000-02-20").unwrap())),
                    ("which", text("start_of_month")),
                ],
                "date",
                "month_start",
            ),
        ],
        [
            ("source_a", "Same text", Scalar::Text, Scope::Input),
            ("source_b", "Same text", Scalar::Text, Scope::Input),
            ("trimmed", "Trimmed text", Scalar::Text, Scope::Output),
            ("rewritten", "Rewritten text", Scalar::Text, Scope::Output),
            ("month_start", "Month boundary", Scalar::Date, Scope::Output),
        ]
        .map(|(key, name, ty, scope)| Variable {
            id: id(key),
            name: name.to_owned(),
            ty,
            scope,
        })
        .into(),
    )
    .unwrap();
    WorkflowDraft::new(
        "DV21 Preview · Kiểm tra đơn hàng",
        EditorSession::new(document.clone()),
    )
    .save_as(path)
    .unwrap();
    document
}

fn studio(cx: &mut TestAppContext) -> &mut VisualTestContext {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (_, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1320.), px(820.)));
    cx.simulate_accessibility_activation();
    cx.update(|w, _| w.activate_window());
    cx.run_until_parked();
    cx
}

fn palette(cx: &mut VisualTestContext, command: &str) {
    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input(command);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

fn open(cx: &mut VisualTestContext, file: &Path) {
    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths(), "real Studio Open chooser");
    cx.simulate_path_prompt_response(|_| Some(vec![file.to_owned()]));
    cx.run_until_parked();
}

fn save(cx: &mut VisualTestContext, file: &Path) {
    cx.simulate_keystrokes("ctrl-shift-s");
    assert!(cx.did_prompt_for_new_path(), "real Studio Save As chooser");
    cx.simulate_new_path_selection(|_| Some(file.to_owned()));
    cx.run_until_parked();
    assert!(file.is_file(), "Save As returned a real .lwflow file");
}

fn bounds(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("missing {name}"))
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    cx.run_until_parked();
    let hit = bounds(cx, name).center();
    cx.simulate_click(hit, Modifiers::default());
    cx.run_until_parked();
}

fn a11y_has(cx: &mut VisualTestContext, wanted: &str) -> bool {
    cx.update(|w, _| {
        let tree: serde_json::Value =
            serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
        tree["nodes"].as_object().unwrap().values().any(|node| {
            node["aria"]["label"]
                .as_str()
                .is_some_and(|label| label.contains(wanted))
        })
    })
}

fn select(cx: &mut VisualTestContext, node: &'static str, index: usize) {
    // Once for the list, once more for the keyboard to be in it.
    cx.simulate_keystrokes("alt-3");
    cx.run_until_parked();
    cx.simulate_keystrokes("alt-3 home");
    for _ in 0..index {
        cx.simulate_keystrokes("down");
    }
    cx.run_until_parked();
    let visible = bounds(cx, "designer-scroll");
    let row = bounds(cx, node);
    assert!(visible.contains(&row.center()), "focused step {node}");
}

fn ensure_properties(cx: &mut VisualTestContext) {
    if cx.debug_bounds("properties-scroll").is_none() {
        palette(cx, "view.inspector");
    }
    assert!(
        cx.debug_bounds("properties-scroll").is_some(),
        "real Properties"
    );
}

fn support_wheel(cx: &mut VisualTestContext, delta: Pixels) {
    let viewport = bounds(cx, "properties-scroll");
    cx.simulate_event(gpui::ScrollEvent {
        position: viewport.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), delta)),
        ..Default::default()
    });
    cx.run_until_parked();
}

fn reveal_support_toggle(cx: &mut VisualTestContext) {
    let viewport = bounds(cx, "properties-scroll");
    let row = bounds(cx, "properties-menu");
    if row.top() < viewport.top() {
        support_wheel(cx, viewport.top() - row.top() + px(2.));
    } else if row.bottom() > viewport.bottom() {
        support_wheel(cx, viewport.bottom() - row.bottom() - px(2.));
    }
    assert!(viewport.contains(&bounds(cx, "properties-menu").center()));
}

fn open_support(cx: &mut VisualTestContext) {
    for axis in AXES {
        assert!(
            cx.debug_bounds(axis).is_none(),
            "passive details initially collapsed: {axis}"
        );
    }
    reveal_support_toggle(cx);
    click(cx, "properties-menu");
    click(cx, "step.about");
}

fn close_support(cx: &mut VisualTestContext) {
    reveal_support_toggle(cx);
    // The keyboard is back on the button of the menu, and Escape closes.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    for axis in AXES {
        assert!(
            cx.debug_bounds(axis).is_none(),
            "passive details collapse: {axis}"
        );
    }
    support_wheel(cx, px(1000.));
}

/// These gates are about the full form behind the row's own field.
fn full_form(cx: &mut VisualTestContext) {
    cx.update(|w, app| {
        let studio = w.root::<Studio>().flatten().expect("Studio window");
        studio.update(app, |s, c| s.continue_inline_in_dialog(w, c));
    });
}

#[track_caller]
fn axes(cx: &mut VisualTestContext, locale: Locale, action: &str) {
    assert!(cx.debug_bounds("properties-role-heading-0").is_some());
    open_support(cx);
    let viewport = bounds(cx, "properties-scroll");
    for axis in AXES {
        let row = bounds(cx, axis);
        assert!(row.size.height > px(0.), "{axis} laid out");
        assert!(row.left() >= viewport.left() && row.left() < viewport.right());
        eprintln!("DV21 axis {axis} bounds={row:?}");
    }
    // Exact identity stays reachable behind the plain words.
    assert!(a11y_has(
        cx,
        locale.label(Msg::Source("Workflow revision", "Bản sửa quy trình"))
    ));
    assert!(a11y_has(cx, action));
    // The mark is information, not permission.
    assert!(a11y_has(
        cx,
        locale.label(Msg::Source(
            "Runs in this version. Each run first checks the whole workflow.",
            "Chạy được ở phiên bản này. Mỗi lần chạy đều kiểm tra toàn bộ quy trình trước.",
        ))
    ));
    close_support(cx);
    // Context is only authoring: no execution detail, command, or forced floating host.
    for unavailable in [
        "studio-lab-stop",
        "execution-operation-detail",
        "floating-window",
    ] {
        assert!(cx.debug_bounds(unavailable).is_none(), "{unavailable}");
    }
}

fn export(artifact: &Path, name: &str) {
    let bytes = fs::read(artifact).unwrap();
    eprintln!(
        "DV21 fixture {name} bytes={} sha256={:x}",
        bytes.len(),
        Sha256::digest(&bytes)
    );
    if let Some(folder) = std::env::var_os("DV21_PREVIEW_FIXTURES") {
        let folder = Path::new(&folder);
        assert!(folder.is_absolute() && folder.is_dir());
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(folder.join(name))
            .unwrap()
            .write_all(&bytes)
            .unwrap();
    }
}

fn read(file: &Path) -> WorkflowDocument {
    let loaded = Document::open(file.to_owned()).unwrap();
    loaded.editable().unwrap().document().clone()
}

fn binding(document: &WorkflowDocument, index: usize) -> &Bindings {
    let Node::Action {
        action: Action::Catalog(action),
        ..
    } = &document.body()[index]
    else {
        panic!("typed catalog action")
    };
    action.bindings()
}

#[gpui::test]
fn exact_workbench_authoring_preview_keeps_execution_off(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let seed = tmp.path().join("seed.lwflow");
    let saved = tmp.path().join("preview.lwflow");
    let seed_doc = fixture(&seed);
    let original = fs::read(&seed).unwrap();
    let cx = studio(cx);
    open(cx, &seed);

    // The wide workbench can open with its Catalog already docked. Close it
    // first in that case, then use the existing open route to focus its query.
    let search = Locale::En.label(Msg::SearchActions);
    if a11y_has(cx, search) {
        palette(cx, "view.actions");
        assert!(!a11y_has(cx, search));
    }
    palette(cx, "view.actions");
    assert!(a11y_has(cx, search));
    cx.simulate_input("text.trim");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("library-text.trim").is_some(),
        "native Catalog trim result"
    );
    cx.simulate_keystrokes("escape escape");
    palette(cx, "view.flowchart");
    select(cx, "steps-title-trim", 0);
    cx.simulate_keystrokes("alt-3");
    ensure_properties(cx);
    axes(cx, Locale::En, "text.trim");

    click(cx, "file-edit-0");
    full_form(cx);
    assert!(a11y_has(cx, Locale::En.label(Msg::EaModeValue)));
    click(cx, "ea-text-mode-0");
    assert!(a11y_has(cx, Locale::En.label(Msg::EaModeVariable)));
    click(cx, "commit-insert");
    assert!(
        cx.debug_bounds("insert-picker").is_some(),
        "unselected Variable must not commit"
    );
    click(cx, "cancel-insert");

    click(cx, "file-edit-0");
    full_form(cx);
    click(cx, "ea-text-mode-0");
    click(cx, "ea-text-variable-0");
    click(cx, "ea-text-variable-0");
    click(cx, "ea-text-mode-0");
    click(cx, "ea-text-mode-0");
    click(cx, "commit-insert");
    assert!(cx.debug_bounds("insert-picker").is_none());
    assert!(
        a11y_has(cx, "source_b"),
        "rendered distinct ID of duplicate-named source"
    );

    select(cx, "steps-title-replace", 1);
    ensure_properties(cx);
    axes(cx, Locale::En, "text.replace");
    assert!(
        cx.debug_bounds("file-edit-3").is_some(),
        "Replace's distinct output row"
    );
    select(cx, "steps-title-month", 2);
    ensure_properties(cx);
    axes(cx, Locale::En, "date.boundary");
    click(cx, "file-edit-1");
    full_form(cx);
    assert!(cx.debug_bounds("date-boundary-choice").is_some());
    click(cx, "cancel-insert");

    save(cx, &saved);
    let edited = read(&saved);
    assert_eq!(
        binding(&edited, 0).inputs["text"],
        Input::Variable(id("source_b"))
    );
    assert_eq!(binding(&edited, 0).outputs["text"], id("trimmed"));
    assert_eq!(edited.body()[1..], seed_doc.body()[1..]);
    assert_eq!(edited.variables(), seed_doc.variables());
    assert_eq!(binding(&edited, 1).inputs["to"], text(""));
    assert_eq!(binding(&edited, 2).inputs["which"], text("start_of_month"));

    // Real Studio Open (away and back), not merely a test-side decode.
    open(cx, &seed);
    select(cx, "steps-title-trim", 0);
    ensure_properties(cx);
    assert!(a11y_has(cx, "0007"));
    open(cx, &saved);
    select(cx, "steps-title-trim", 0);
    ensure_properties(cx);
    assert!(a11y_has(cx, "source_b"));
    assert_eq!(fs::read(&seed).unwrap(), original);
    palette(cx, "view.live_execution");
    assert!(
        cx.debug_bounds("execution-summary").is_some(),
        "passive Summary only"
    );
    for off in [
        "studio-lab-stop",
        "execution-operation-detail",
        "floating-window",
    ] {
        assert!(cx.debug_bounds(off).is_none(), "{off}");
    }
    cx.simulate_keystrokes("escape");
    export(&seed, "DV21-Preview-Seed.lwflow");
    export(&saved, "DV21-Preview-Authoring.lwflow");
}

#[gpui::test]
fn preview_properties_support_matrix_is_localized_and_read_only(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let seed = tmp.path().join("seed.lwflow");
    fixture(&seed);
    let bytes = fs::read(&seed).unwrap();
    let cx = studio(cx);
    open(cx, &seed);
    cx.simulate_keystrokes("alt-3");

    for locale in [Locale::En, Locale::Vi] {
        for dark in [false, true] {
            cx.simulate_resize(size(px(1320.), px(820.)));
            palette(cx, "view.appearance");
            click(
                cx,
                if locale == Locale::En {
                    "appearance-control-0"
                } else {
                    "appearance-control-1"
                },
            );
            click(
                cx,
                if dark {
                    "appearance-control-3"
                } else {
                    "appearance-control-2"
                },
            );
            click(cx, "appearance-control-7");
            assert!(cx.debug_bounds("appearance-dialog").is_none());
            cx.update(|_, app| {
                assert_eq!(
                    herogpui_theme::ThemeProvider::get(app).theme().is_dark(),
                    dark
                )
            });

            for (width, height) in [(1320., 820.), (640., 430.)] {
                cx.simulate_resize(size(px(width), px(height)));
                cx.run_until_parked();
                select(cx, "steps-title-trim", 0);
                ensure_properties(cx);
                axes(cx, locale, "text.trim");
                click(cx, "file-edit-0");
                full_form(cx);
                assert!(a11y_has(cx, locale.label(Msg::EaModeValue)));
                click(cx, "ea-text-mode-0");
                assert!(a11y_has(cx, locale.label(Msg::EaModeVariable)));
                click(cx, "cancel-insert");
                eprintln!(
                    "DV21-MATRIX locale={} theme={} size={width}x{height} execution=OFF",
                    locale.code(),
                    if dark { "dark" } else { "light" }
                );
            }
        }
    }
    let readback = tmp.path().join("readback.lwflow");
    save(cx, &readback);
    assert_eq!(
        read(&readback).body(),
        read(&seed).body(),
        "Cancel keeps all bindings"
    );
    assert_eq!(read(&readback).variables(), read(&seed).variables());
    assert_eq!(fs::read(&seed).unwrap(), bytes);
}

#[gpui::test]
fn preview_compact_vi_dark_reaches_each_support_line_without_applying(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let seed = tmp.path().join("seed.lwflow");
    let readback = tmp.path().join("readback.lwflow");
    let original = fixture(&seed);
    let original_bytes = fs::read(&seed).unwrap();
    let cx = studio(cx);

    // Keep the ordinary Appearance route and editor-authored fixture. No test
    // state injection beyond TestApp viewport/input events.
    open(cx, &seed);
    palette(cx, "view.appearance");
    click(cx, "appearance-control-1");
    click(cx, "appearance-control-3");
    click(cx, "appearance-control-7");
    cx.update(|_, app| assert!(herogpui_theme::ThemeProvider::get(app).theme().is_dark()));

    cx.simulate_resize(size(px(352.), px(320.)));
    cx.run_until_parked();
    cx.simulate_keystrokes("alt-3");
    select(cx, "steps-title-trim", 0);
    ensure_properties(cx);
    let viewport = bounds(cx, "properties-scroll");
    assert!(viewport.left() >= px(0.) && viewport.right() <= px(352.));
    assert!(viewport.top() >= px(0.) && viewport.bottom() <= px(320.));
    assert!(cx.debug_bounds("properties-role-heading-0").is_some());
    open_support(cx);
    assert!(
        bounds(cx, "ea-support-run").bottom() > viewport.bottom(),
        "compact witness must actually exercise scrolling"
    );

    let wheel = |cx: &mut VisualTestContext, delta: Pixels| {
        cx.simulate_event(gpui::ScrollEvent {
            position: viewport.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), delta)),
            ..Default::default()
        });
        cx.run_until_parked();
    };
    for selector in AXES {
        let before = bounds(cx, selector);
        if before.top() < viewport.top() {
            wheel(cx, viewport.top() - before.top() + px(2.));
        } else if before.bottom() > viewport.bottom() {
            wheel(cx, viewport.bottom() - before.bottom() - px(2.));
        }
        let row = bounds(cx, selector);
        assert!(
            row.left() >= viewport.left()
                && row.right() <= viewport.right()
                && row.top() >= viewport.top()
                && row.bottom() <= viewport.bottom()
                && row.size.height > px(0.),
            "{selector} {row:?} outside Properties viewport {viewport:?}"
        );
        eprintln!(
            "DV21-COMPACT {selector} locale=vi theme=dark size=352x320 bounds={row:?} viewport={viewport:?}"
        );
    }
    close_support(cx);
    // The R4 step header is taller than this aperture leaves room for.
    let edit = bounds(cx, "file-edit-0");
    if edit.bottom() > viewport.bottom() {
        wheel(cx, viewport.bottom() - edit.bottom() - px(2.));
    }
    let edit = bounds(cx, "file-edit-0");
    assert!(viewport.contains(&edit.center()));
    click(cx, "file-edit-0");
    full_form(cx);
    assert!(a11y_has(cx, Locale::Vi.label(Msg::EaModeValue)));
    click(cx, "ea-text-mode-0");
    assert!(a11y_has(cx, Locale::Vi.label(Msg::EaModeVariable)));
    click(cx, "cancel-insert");
    assert!(cx.debug_bounds("insert-picker").is_none());
    for off in [
        "studio-lab-stop",
        "execution-operation-detail",
        "floating-window",
    ] {
        assert!(cx.debug_bounds(off).is_none(), "{off}");
    }

    save(cx, &readback);
    let unchanged = read(&readback);
    assert_eq!(unchanged.body(), original.body());
    assert_eq!(unchanged.variables(), original.variables());
    assert_eq!(fs::read(&seed).unwrap(), original_bytes);
}
