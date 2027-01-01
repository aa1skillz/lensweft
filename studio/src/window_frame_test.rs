//! The bar with the window buttons, on every system. What Windows itself does
//! with the painted areas (moving, snapping, closing) is not covered here.
use super::*;
use gpui::{TestAppContext, VisualTestContext};
use palette::Command as Cmd;

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    // The second frame knows the bar height that the first one measured.
    for _ in 0..2 {
        cx.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
    }
}

fn open(app: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_accessibility_activation();
    studio.update(cx, |s, c| {
        s.own_frame = true;
        c.notify();
    });
    (studio, cx)
}

fn show(cx: &mut VisualTestContext, width: f32, height: f32) {
    cx.simulate_resize(size(px(width), px(height)));
    draw(cx);
}

fn bounds(cx: &mut VisualTestContext, id: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}"))
}

fn button_names(cx: &mut VisualTestContext) -> Vec<String> {
    let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
    let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
    tree["nodes"]
        .as_object()
        .unwrap()
        .values()
        .filter(|node| node["aria"]["role"] == "Button")
        // A screen reader can press it.
        .filter(|node| {
            node["aria"]["on_action"]
                .as_array()
                .is_some_and(|all| all.iter().any(|action| action == "Click"))
        })
        .filter_map(|node| Some(node["aria"]["label"].as_str()?.to_owned()))
        .collect()
}

#[gpui::test]
fn one_row_holds_the_workflow_run_and_the_window_buttons(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    for locale in [Locale::En, Locale::Vi] {
        studio.update(cx, |s, c| {
            s.locale = locale;
            c.notify();
        });
        let mut shown = 0;
        for width in [640., 720., 800., 960., 1024., 1100., 1280., 1440., 1920.] {
            show(cx, width, 700.);
            let at = format!("{locale:?} {width}");
            let bar = bounds(cx, "studio-document-titlebar");
            assert_eq!(bar.top(), px(0.), "{at}");
            assert!(cx.debug_bounds("window-strip").is_none(), "{at}");
            let buttons = bounds(cx, "window-buttons");
            assert_eq!(buttons.right(), px(width), "{at}");
            assert_eq!(buttons.top(), px(0.), "{at}");
            assert_eq!(buttons.size, size(px(3. * 46.), bar.size.height), "{at}");
            for id in ["window-minimize", "window-maximize", "window-close"] {
                let one = bounds(cx, id);
                assert_eq!(one.size, size(px(46.), bar.size.height), "{at} {id}");
            }
            // The separator stands alone between Run and the window buttons.
            let run = bounds(cx, "runtime-v1-run");
            let line = bounds(cx, "window-separator");
            assert!(run.right() + px(CLEAR) <= line.left(), "{at}: {run:?}");
            assert!(line.right() + px(8.) <= buttons.left(), "{at}: {line:?}");
            assert!(
                bounds(cx, "active-document-title").size.width >= px(40.),
                "{at}: the name stays readable"
            );
            if width >= 1280. {
                let views = bounds(cx, "designer-canvas-view-tabs");
                assert!((views.center().x - bar.center().x).abs() <= px(1.), "{at}");
            }
            // Nothing on the bar lies over its neighbour.
            let order = [
                "file-trigger",
                "file.save",
                "edit.undo",
                "edit.redo-if",
                "designer-canvas-view-tabs",
                "search-commands",
                Cmd::Test.id(),
                "runtime-v1-run",
            ];
            let row: Vec<_> = order
                .into_iter()
                .filter_map(|id| Some((id, cx.debug_bounds(id)?)))
                .collect();
            for pair in row.windows(2) {
                assert!(
                    pair[0].1.right() <= pair[1].1.left(),
                    "{at}: {:?} {:?}",
                    pair[0],
                    pair[1]
                );
            }
            for id in [
                "file-trigger",
                "file.save",
                "search-commands",
                "runtime-v1-run",
            ] {
                assert!(cx.debug_bounds(id).is_some(), "{at}: {id}");
            }
            // Words go first, then Undo with Redo. Nothing returns
            // in a narrower window.
            let undo = cx.debug_bounds(Cmd::Undo.id()).is_some();
            assert_eq!(
                undo,
                cx.debug_bounds(Cmd::RedoIfEdit.id()).is_some(),
                "{at}"
            );
            assert!(row.len() >= shown, "{at}");
            shown = row.len();
        }
        assert_eq!(shown, 8, "a wide window shows everything");
        let names = button_names(cx);
        for name in [
            Msg::Source("Minimize", "Thu nhỏ"),
            Msg::Source("Maximize", "Phóng to"),
            Msg::Source("Close", "Đóng"),
        ] {
            assert!(names.iter().any(|n| n == locale.label(name)), "{names:?}");
        }
    }
}

#[gpui::test]
fn dialogs_leave_the_window_buttons_free(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    for (width, height) in [(1440., 900.), (640., 430.)] {
        for (dialog, id) in [
            (Cmd::Appearance, "appearance-dialog"),
            (Cmd::Variables, "local-variables"),
            (Cmd::Manager, "workspace-dialog"),
            (Cmd::Insert, "insert-picker"),
            (Cmd::Test, ""),
        ] {
            let at = format!("{width}x{height} {}", dialog.id());
            show(cx, width, height);
            studio.update_in(cx, |s, w, c| s.execute(dialog, w, c));
            draw(cx);
            let buttons = bounds(cx, "window-buttons");
            assert_eq!(buttons.right(), px(width), "{at}");
            assert_eq!(buttons.top(), px(0.), "{at}");
            if !id.is_empty() {
                let dialog = cx.debug_bounds(id).unwrap_or_else(|| panic!("{at}: {id}"));
                assert!(dialog.top() >= buttons.bottom(), "{at}: {dialog:?}");
                assert!(dialog.bottom() <= px(height), "{at}: {dialog:?}");
                // What is left of the bar moves the window.
                let free = bounds(cx, "window-dialog-drag");
                assert_eq!(free.size, size(px(width), buttons.size.height), "{at}");
            }
            cx.simulate_keystrokes("escape");
            draw(cx);
            cx.simulate_keystrokes("escape");
            draw(cx);
            assert!(cx.debug_bounds("window-dialog-drag").is_none(), "{at}");
        }
    }
    studio.update_in(cx, |s, w, c| s.open_palette(None, w, c));
    draw(cx);
    let palette = bounds(cx, "command-palette");
    assert!(palette.top() >= bounds(cx, "window-buttons").bottom());
}

/// The form of the chosen step, and the one of a new step, stand beside the
/// workflow. The buttons on the bar of the window go on working.
#[gpui::test]
fn a_form_in_the_panel_leaves_the_bar_alone(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    show(cx, 1366., 768.);
    cx.update(|w, _| w.activate_window());
    draw(cx);
    assert!(studio.read_with(cx, |s, _| s.shows_step_form()));
    assert!(cx.debug_bounds("window-dialog-drag").is_none());
    // Flowchart is left, Steps is right.
    let views = bounds(cx, "designer-canvas-view-tabs");
    let steps = gpui::point(views.right() - px(20.), views.center().y);
    cx.simulate_click(steps, Default::default());
    draw(cx);
    studio.read_with(cx, |s, _| {
        assert!(s.document.editable().unwrap().view == View::Steps);
    });
    cx.simulate_keystrokes("a");
    cx.simulate_input("text.trim");
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(studio.read_with(cx, |s, _| s.form_is_open() && !s.shows_step_form()));
    assert!(cx.debug_bounds("window-dialog-drag").is_none());
}

/// The bar counts once: the form stands right below it, and its last row with
/// Cancel and Add is inside the window.
#[gpui::test]
fn a_table_form_keeps_its_buttons_below_the_one_bar(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    for (width, height) in [(1920., 1032.), (1366., 768.), (1024., 700.), (640., 430.)] {
        let at = format!("{width}x{height}");
        show(cx, width, height);
        cx.update(|w, _| w.activate_window());
        cx.simulate_keystrokes("a");
        draw(cx);
        cx.simulate_input("csv.read");
        draw(cx);
        cx.simulate_keystrokes("enter");
        draw(cx);
        let bar = bounds(cx, "studio-document-titlebar");
        let form = bounds(cx, "table-form");
        let edge = px(metrics::SPACE_8);
        // Beside the canvas it starts level with it; alone it keeps an edge.
        let above = if width < 900. { edge } else { px(0.) };
        assert_eq!(form.top(), bar.bottom() + above, "{at}");
        assert_eq!(form.bottom(), px(height) - edge, "{at}");
        assert_eq!(form.right(), px(width) - edge, "{at}");
        for button in ["cancel-insert", "table-form-apply"] {
            let button = bounds(cx, button);
            assert!(form.contains(&button.origin), "{at}: {button:?}");
            assert!(form.contains(&button.bottom_right()), "{at}: {button:?}");
        }
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(studio.read_with(cx, |s, _| s.no_open_form()), "{at}");
    }
}

#[gpui::test]
fn a_screen_without_the_bar_gets_its_own_row(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    show(cx, 1280., 720.);
    cx.update(|w, _| w.activate_window());
    let eye = super::super::smart_layout_preview::preview_row(cx);
    cx.simulate_click(eye, Default::default());
    draw(cx);
    assert!(studio.read_with(cx, |s, _| s.smart_layout_preview.is_some()));
    let strip = bounds(cx, "window-strip");
    assert_eq!(strip.size, size(px(1280.), px(STRIP)));
    let buttons = bounds(cx, "window-buttons");
    assert_eq!((buttons.right(), buttons.bottom()), (px(1280.), px(STRIP)));
    cx.update(|w, _| assert_eq!(screen_size(w), size(px(1280.), px(720. - STRIP))));
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("window-strip").is_none());
    cx.update(|w, _| assert_eq!(screen_size(w), w.viewport_size()));
}

#[gpui::test]
fn the_window_is_named_after_the_file_and_never_its_folder(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    show(cx, 1280., 720.);
    studio.read_with(cx, |s, _| {
        assert_eq!(s.painted_title, "Intake review - Lensweft Studio");
    });
    let save = bounds(cx, "file.save");
    assert!(studio.read_with(cx, |s, c| s.has_unsaved(c)));
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Weekly orders.lwflow");
    std::fs::write(&path, Draft::sample().workflow_bytes()).unwrap();
    studio.update_in(cx, |s, w, c| s.load_file(path, w, c));
    draw(cx);
    studio.read_with(cx, |s, _| {
        assert_eq!(s.painted_title, "Weekly orders - Lensweft Studio");
        assert_eq!(s.document.title(), "Weekly orders.lwflow");
    });
    assert!(!studio.read_with(cx, |s, c| s.has_unsaved(c)));
    assert_eq!(save.size, bounds(cx, "file.save").size);
}

#[gpui::test]
fn close_asks_about_unsaved_work_like_every_other_way_out(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    show(cx, 1280., 720.);
    let windows = |cx: &mut VisualTestContext| cx.cx.windows().len();
    studio.update_in(cx, |s, w, c| {
        let draft = s.document.editable_mut().unwrap();
        draft.orient(Orientation::Horizontal);
        assert!(draft.is_dirty());
        s.close_from_bar(w, c);
    });
    cx.run_until_parked();
    assert_eq!(windows(cx), 1, "a changed workflow is not thrown away");
    assert!(cx.has_pending_prompt());
    // The system draws the title bar elsewhere, so nothing of ours shows.
    studio.update(cx, |s, c| {
        s.own_frame = false;
        c.notify();
    });
    draw(cx);
    assert!(cx.debug_bounds("window-buttons").is_none());
    assert!(cx.debug_bounds("window-separator").is_none());
}

#[gpui::test]
fn trouble_with_the_file_never_takes_the_room_of_the_name(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Weekly orders.lwflow");
    std::fs::write(&path, Draft::sample().workflow_bytes()).unwrap();
    studio.update_in(cx, |s, w, c| s.load_file(path.clone(), w, c));
    draw(cx);
    std::fs::write(&path, b"changed by another program").unwrap();
    studio.update_in(cx, |s, w, c| {
        w.activate_window();
        s.check_disk(w, c);
    });
    draw(cx);
    assert!(studio.read_with(cx, |s, _| s.disk_conflict_state().is_some()));
    for changed in [false, true] {
        if changed {
            studio.update(cx, |s, c| {
                s.document
                    .editable_mut()
                    .unwrap()
                    .orient(Orientation::Horizontal);
                c.notify();
            });
        }
        for locale in [Locale::En, Locale::Vi] {
            studio.update(cx, |s, c| {
                s.locale = locale;
                c.notify();
            });
            for width in (640..=1920).step_by(64) {
                show(cx, width as f32, 700.);
                let at = format!("{locale:?} {width} changed={changed}");
                let title = bounds(cx, "active-document-title");
                assert!(title.size.width >= px(40.), "{at}: {title:?}");
                let words = cx.debug_bounds("studio-document-words");
                let sign = cx.debug_bounds("studio-document-trouble");
                assert!(words.is_some() || sign.is_some(), "{at}: the state is gone");
                assert!(words.is_some() || width < 800, "{at}: only a sign");
                let state = bounds(cx, "studio-document-status");
                let name = bounds(cx, "file-trigger");
                let views = bounds(cx, "designer-canvas-view-tabs");
                assert!(name.right() <= state.left(), "{at}: {name:?} {state:?}");
                assert!(state.right() <= views.left(), "{at}: {state:?} {views:?}");
                assert!(cx.debug_bounds("file.save").is_some(), "{at}");
                if width == 1920 {
                    let middle = views.center().x;
                    assert!((middle - px(960.)).abs() <= px(1.), "{at}: {middle:?}");
                }
                let run = bounds(cx, "runtime-v1-run");
                assert!(run.right() < bounds(cx, "window-separator").left(), "{at}");
            }
        }
    }
}

#[gpui::test]
fn an_open_menu_leaves_the_bar_free_and_stays_below_it(app: &mut TestAppContext) {
    let (studio, cx) = open(app);
    for (width, height) in [(1440., 900.), (640., 430.)] {
        show(cx, width, height);
        studio.update_in(cx, |s, w, c| s.open_menu(Menu::File, w, c));
        draw(cx);
        let bar = bounds(cx, "studio-document-titlebar");
        let menu = bounds(cx, "file-menu");
        assert!(
            menu.top() >= bounds(cx, "file-trigger").bottom(),
            "{menu:?}"
        );
        assert!(menu.bottom() <= px(height), "{menu:?}");
        let free = bounds(cx, "window-menu-drag");
        assert_eq!(free.size, size(px(width), bar.size.height));
        cx.simulate_click(point(px(width / 2.), px(2.)), Default::default());
        draw(cx);
        assert!(studio.read_with(cx, |s, _| s.menu.is_none()));
        cx.update(|w, c| assert!(studio.read(c).file_trigger.is_focused(w)));
    }
}

#[gpui::test]
fn a_docked_data_lens_lies_below_the_one_bar(app: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let (studio, cx) = open(app);
    let bytes = include_bytes!("../samples/typed-provenance.lwflow");
    let OpenedWorkflow::Editable(doc) = decode(bytes).unwrap() else {
        panic!("the sample can be edited")
    };
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(Draft::new(doc))), "", w, c);
        w.activate_window();
    });
    // 650 is less than the lens needs below a row of 32.
    for (width, height) in [(1440., 900.), (1024., 768.), (960., 650.)] {
        let at = format!("{width}x{height}");
        show(cx, width, height);
        let card = studio.read_with(cx, |s, _| {
            s.canvas_controls.borrow()["node-replace"].bounds.get()
        });
        cx.simulate_click(card.center(), Default::default());
        draw(cx);
        if !studio.update_in(cx, |s, w, _| s.show_panel(Panel::Properties, w)) {
            studio.update_in(cx, |s, w, c| s.toggle_panel(Panel::Properties, w, c));
            draw(cx);
        }
        crate::studio::step_menu::test_presses::open(cx, "binding-lens-0");
        const BAR: [&str; 7] = [
            "studio-document-titlebar",
            "file-trigger",
            "active-document-title",
            "designer-canvas-view-tabs",
            "search-commands",
            "runtime-v1-run",
            "window-buttons",
        ];
        let before = BAR.map(|id| cx.debug_bounds(id));
        crate::studio::step_menu::test_presses::field_lens(cx, 0);
        // Not one frame with a second row.
        for _ in 0..3 {
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
            assert!(cx.debug_bounds("window-strip").is_none(), "{at}");
        }
        draw(cx);
        assert_eq!(BAR.map(|id| cx.debug_bounds(id)), before, "{at}");
        let bar = bounds(cx, "studio-document-titlebar");
        assert_eq!(bar.size.width, px(width), "{at}");
        let lens = bounds(cx, "binding-lens-side-dock");
        let workbench = bounds(cx, "binding-lens-authored-workbench");
        let canvas = bounds(cx, "designer-scroll");
        assert_eq!((lens.top(), workbench.top()), (bar.bottom(), bar.bottom()));
        assert_eq!((lens.right(), lens.bottom()), (px(width), px(height)));
        assert_eq!(workbench.right(), lens.left(), "{at}");
        assert!(canvas.right() <= lens.left(), "{at}");
        // The window moves and closes; the workflow waits for the lens.
        assert_eq!(
            bounds(cx, "binding-lens-bar-scrim").size,
            size(px(width), bar.size.height)
        );
        let names = button_names(cx);
        for name in ["Minimize", "Maximize", "Close"] {
            assert!(names.iter().any(|n| n == name), "{at}: {name}");
        }
        let run = bounds(cx, "runtime-v1-run");
        cx.simulate_click(run.center(), Default::default());
        draw(cx);
        studio.read_with(cx, |s, _| {
            assert!(s.in_memory.is_none() && s.binding_lens.is_some(), "{at}");
        });
        // Over the whole window it has no bar, so the row is back.
        let toggle = bounds(cx, "binding-lens-presentation-toggle");
        cx.simulate_click(toggle.center(), Default::default());
        draw(cx);
        assert!(cx.debug_bounds("window-strip").is_some(), "{at}");
        assert!(cx.debug_bounds("binding-lens-side-dock").is_none(), "{at}");
        let toggle = bounds(cx, "binding-lens-presentation-toggle");
        cx.simulate_click(toggle.center(), Default::default());
        draw(cx);
        assert!(cx.debug_bounds("window-strip").is_none(), "{at}");
        assert!(cx.debug_bounds("binding-lens-side-dock").is_some(), "{at}");
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(studio.read_with(cx, |s, _| s.binding_lens.is_none()));
        assert_eq!(BAR.map(|id| cx.debug_bounds(id)), before, "{at}");
    }
}
