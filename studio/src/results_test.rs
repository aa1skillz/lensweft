//! The results of a run in a real window. The reports are synthetic.
use super::*;
use gpui::{Entity, TestAppContext, VisualTestContext};
use lensweft_editor::{
    Bindings, EditorSession, Input, Scalar, Scope, Variable, WorkflowDocument,
    workflow::WorkflowDraft,
};

/// What saves and copies the result.
pub(in crate::studio) fn export_menu(studio: &Studio) -> &FocusHandle {
    &studio.sheet.menus[results_menu::SheetMenu::Export as usize]
}

/// An entry of one of the two menus in the head of Results.
pub(in crate::studio) fn choose_entry(cx: &mut VisualTestContext, entry: &'static str) {
    // The full view has its few as buttons, and the entries of an open menu
    // are there to press.
    if cx.debug_bounds(entry).is_some() {
        return click(cx, entry);
    }
    let menu = match entry.starts_with("run-export") {
        true => "results-export-menu",
        false => "results-view-menu",
    };
    click(cx, menu);
    click(cx, entry);
}

pub(in crate::studio) fn capture_replacement(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    entry: &'static str,
    path: &Path,
    prompt: &str,
    frame: &str,
) {
    use crate::ui::form_controls::field::gallery::{draw, w2_frame};
    let captures = cfg!(target_os = "linux") && std::env::var_os("LENSWEFT_FORM_GALLERY").is_some();
    cx.update(|_, app| crate::ui::prompt::install(app));
    if captures {
        cx.update(|_, app| {
            app.set_global(result_export::ResultSaveTestPath(path.to_owned()));
        });
    }
    choose_entry(cx, entry);
    if !captures {
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| Some(path.to_owned()));
    }
    for _ in 0..200 {
        settle(cx);
        if cx.debug_bounds("prompt-card").is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        cx.executor().advance_clock(Duration::from_millis(50));
    }
    assert!(says(cx, prompt));
    let locale = studio.read_with(cx, |s, _| s.locale);
    w2_frame(cx, (frame, locale), |dark, cx| {
        studio.update(cx, |s, c| s.apply_theme(dark, c));
        draw(cx);
        cx.debug_bounds("prompt-card")
            .expect("mounted Results prompt")
    });
    let keys = cx.update(|w, c| (w.focused(c), w.context_stack()));
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(
        !cx.update(|w, _| w.has_active_prompt()),
        "Escape must dismiss {prompt}; focus before Escape: {keys:?}"
    );
}

/// A failure or an ordinary previous table has no current value to copy.
pub(in crate::studio) fn saves_no_table(cx: &mut VisualTestContext) {
    for id in [
        "results-export-menu",
        "run-export-save",
        "run-export-copy",
        "run-export-workbook",
    ] {
        assert!(cx.debug_bounds(id).is_none(), "unexpected action: {id}");
    }
}

/// Tab comes to the text that is longer than its place.
pub(in crate::studio) fn tab_to_the_text(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
) -> FocusHandle {
    let text = studio.read_with(cx, |s, _| s.results.as_ref().unwrap().focus.reading.clone());
    for _ in 0..12 {
        if cx.update(|w, _| text.is_focused(w)) {
            return text;
        }
        cx.simulate_keystrokes("tab");
        settle(cx);
    }
    panic!("Tab does not reach the text");
}

/// The other results of a run wait behind an entry of the menu.
fn show_all(cx: &mut VisualTestContext) {
    if cx.debug_bounds("results-list").is_none() {
        choose_entry(cx, "results-toggle-list");
    }
}

fn id(text: &str) -> Id {
    Id::new(text).unwrap()
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
            w.simulate_next_frame(c);
        });
    }
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx.debug_bounds(selector).expect(selector).center();
    cx.simulate_click(at, Default::default());
    settle(cx);
}

fn open_result_list(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    let menu = studio.read_with(cx, |s, _| {
        s.sheet.menus[results_menu::SheetMenu::View as usize].clone()
    });
    // The menus stand over the rows: back from there with the regular Tab order.
    for _ in 0..12 {
        if cx.update(|w, _| menu.is_focused(w)) {
            break;
        }
        cx.simulate_keystrokes("shift-tab");
        settle(cx);
    }
    assert!(cx.update(|w, _| menu.is_focused(w)));
    cx.simulate_keystrokes("space");
    settle(cx);
    let list = cx.debug_bounds("results-toggle-list").unwrap();
    cx.simulate_click(list.center(), Default::default());
    settle(cx);
    assert!(cx.debug_bounds("results-list").is_some());
}

fn says(cx: &mut VisualTestContext, text: &str) -> bool {
    cx.update(|w, _| crate::ui::spoken(w.debug_a11y_tree_json()).contains(text))
}

/// A workflow of one step that ran to its end.
fn ran(app: &mut TestAppContext, extent: (f32, f32)) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let trim = Action::catalog(
        "text.trim",
        1,
        Bindings {
            inputs: [("text".into(), Input::Text(" done ".into()))].into(),
            outputs: [("text".into(), id("first"))].into(),
        },
    );
    let step = Node::Action {
        id: id("trim"),
        action: trim.unwrap(),
    };
    let variables = ["first", "second", "third"].map(|key| Variable {
        id: id(key),
        name: format!("The {key}"),
        ty: Scalar::Text,
        scope: Scope::Output,
    });
    let doc = WorkflowDocument::with_variables(id("flow"), 0, vec![step], variables.into());
    let draft = Draft::new(WorkflowDraft::new("Flow", EditorSession::new(doc.unwrap())));
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(extent.0), px(extent.1)));
    cx.simulate_accessibility_activation();
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
        w.activate_window();
        w.focus(&s.focus, c);
        c.notify();
    });
    settle(cx);
    cx.simulate_keystrokes("ctrl-f5");
    for _ in 0..40 {
        settle(cx);
        if studio.read_with(cx, |s, _| s.last_report().is_some()) {
            return (studio, cx);
        }
        cx.executor().advance_clock(Duration::from_millis(20));
    }
    panic!("the run did not finish");
}

fn table(rows: usize, columns: usize) -> Value {
    let line = |cell: &dyn Fn(usize) -> String| {
        (0..columns).map(cell).collect::<Vec<_>>().join(",") + "\n"
    };
    let mut csv = line(&|column| format!("name {column}"));
    for row in 0..rows {
        csv += &line(&|column| format!("r{row}c{column}"));
    }
    Value::Table(result_export::tests::read_table(csv.as_bytes()))
}

pub(in crate::studio) fn give(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    outputs: Vec<(&str, Value)>,
) {
    end(studio, cx, None, outputs);
}

/// The same, with another end than the last run had.
fn end(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    terminal: Option<Terminal>,
    outputs: Vec<(&str, Value)>,
) {
    studio.update_in(cx, |s, w, c| {
        let old = s.last_report().unwrap();
        let outputs = outputs.into_iter().map(|(key, value)| (id(key), value));
        let report = RunReport {
            caught: Vec::new(),
            workflow_id: old.workflow_id.clone(),
            revision: old.revision,
            generation: old.generation,
            terminal: terminal.unwrap_or(old.terminal),
            rejected_node: None,
            refused_file: None,
            refused_column: None,
            refused_variable: None,
            script_problem: None,
            log: Default::default(),
            business_reason: None,
            cells: Vec::new(),
            tables: Vec::new(),
            first_rows: Default::default(),
            events: Vec::new(),
            outputs: outputs.collect(),
        };
        s.replace_report(report, w, c);
    });
    settle(cx);
}

fn item(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Option<Item> {
    studio.read_with(cx, |s, _| s.results.as_ref().unwrap().item)
}

#[gpui::test]
fn the_last_table_is_open_and_the_keyboard_walks_the_list(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    give(
        &studio,
        cx,
        vec![
            ("first", table(2, 2)),
            ("second", table(3, 2)),
            ("third", Value::Text("the end".into())),
        ],
    );
    assert_eq!(item(&studio, cx), Some(Item::Output(1)));
    studio.read_with(cx, |s, c| assert_eq!(s.open_rows_text(c).len(), 3));
    assert!(says(cx, "3 rows, 2 columns"));
    assert!(cx.debug_bounds("results-list").is_none());
    click(cx, "results-view-menu");
    assert!(says(cx, "1 table · 1 output"));
    cx.simulate_keystrokes("escape");
    settle(cx);
    open_result_list(&studio, cx);
    cx.simulate_keystrokes("down");
    settle(cx);
    assert_eq!(item(&studio, cx), Some(Item::Output(0)));
    studio.read_with(cx, |s, c| assert_eq!(s.open_rows_text(c).len(), 2));
    cx.simulate_keystrokes("down");
    settle(cx);
    assert_eq!(item(&studio, cx), Some(Item::Output(2)));
    assert!(says(cx, "the end"));
    cx.simulate_keystrokes("up up");
    settle(cx);
    assert_eq!(item(&studio, cx), Some(Item::Output(1)));
    choose_entry(cx, "results-toggle-list");
    assert!(cx.debug_bounds("results-list").is_none());
    choose_entry(cx, "results-toggle-list");
    assert!(cx.debug_bounds("results-list").is_some());
    assert_eq!(item(&studio, cx), Some(Item::Output(1)));
}

#[gpui::test]
fn a_short_results_table_shows_every_column_and_amount_on_desktop(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    let exceptions = result_export::tests::read_table(
        b"invoice,unpaid_minor,ledger_minor,difference\n\
          0002,25000,24999,amount\n\
          0003,30000,,only_unpaid\n\
          0005,,7200,only_ledger\n",
    );
    give(
        &studio,
        cx,
        vec![("first", table(4, 2)), ("second", Value::Table(exceptions))],
    );

    for (width, height) in [(1440., 900.), (1366., 768.), (1280., 720.), (1024., 768.)] {
        cx.simulate_resize(size(px(width), px(height)));
        settle(cx);

        let grid = cx.debug_bounds("result-rows").unwrap();
        let canvas = cx.debug_bounds("designer-scroll").unwrap();
        assert!(canvas.size.width > px(0.) && canvas.bottom() <= grid.top());
        for selector in [
            "result-row-cell-0-3",
            "result-row-header-1",
            "result-row-header-2",
            "result-row-header-3",
            "result-row-header-4",
            "result-row-cell-2-4",
        ] {
            let part = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} is missing at {width}×{height}"));
            assert!(
                part.size.width > px(0.) && grid.intersect(&part) == part,
                "{selector} ({part:?}) is clipped by {grid:?} at {width}×{height}"
            );
        }
        assert!(says(cx, "24999") && says(cx, "difference"));
        assert!(cx.debug_bounds("results-list").is_none());
        // One line has the answer, and what can be done with it.
        let line = cx.debug_bounds("results-bar").unwrap();
        for part in [
            "run-results-status",
            "results-view-menu",
            "results-export-menu",
        ] {
            let part = cx.debug_bounds(part).expect(part);
            assert_eq!(line.intersect(&part), part, "{width}×{height}");
        }
        assert!(line.bottom() <= grid.top(), "{width}×{height}");
    }

    open_result_list(&studio, cx);
    cx.simulate_keystrokes("down");
    settle(cx);
    assert_eq!(item(&studio, cx), Some(Item::Output(0)));
    cx.simulate_keystrokes("up");
    settle(cx);
    assert_eq!(item(&studio, cx), Some(Item::Output(1)));
    choose_entry(cx, "run-export-semicolon");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.choices.separator,
            crate::studio::choices::Separator::Semicolon
        )
    });
    choose_entry(cx, "run-export-copy");
    let copied = cx.read_from_clipboard().unwrap().text().unwrap();
    assert!(copied.contains("0002\t25000\t24999\tamount"));
}

#[gpui::test]
fn a_wide_result_still_scrolls_to_its_last_column_with_the_canvas_open(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1024., 768.));
    give(
        &studio,
        cx,
        vec![
            ("first", table(3, 40)),
            ("second", Value::Text("done".into())),
        ],
    );

    let grid = cx.debug_bounds("result-rows").unwrap();
    let last = "result-row-header-40";
    assert!(
        cx.debug_bounds(last)
            .is_none_or(|header| header.right() > grid.right())
    );
    cx.simulate_event(gpui::ScrollEvent {
        position: point(grid.center().x, grid.top() + px(12.)),
        delta: gpui::ScrollDelta::Pixels(point(px(-5000.), px(0.))),
        ..Default::default()
    });
    settle(cx);
    let header = cx
        .debug_bounds(last)
        .expect("horizontal scroll reveals the final column");
    assert_eq!(grid.intersect(&header), header);
    assert!(cx.debug_bounds("designer-scroll").unwrap().bottom() <= grid.top());
}

#[gpui::test]
fn keyboard_reaches_the_last_column_of_a_wide_result_and_returns(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    give(
        &studio,
        cx,
        vec![
            ("first", table(3, 40)),
            ("second", Value::Text("done".into())),
        ],
    );
    let rows = studio.read_with(cx, |s, c| {
        s.results
            .as_ref()
            .unwrap()
            .rows
            .as_ref()
            .unwrap()
            .focus_handle(c)
    });
    for _ in 0..12 {
        if cx.update(|w, _| rows.is_focused(w)) {
            break;
        }
        cx.simulate_keystrokes("tab");
        settle(cx);
    }
    assert!(cx.update(|w, _| rows.is_focused(w)), "Tab reaches the grid");

    let visible = |cx: &mut VisualTestContext, selector| {
        let grid = cx.debug_bounds("result-rows").unwrap();
        cx.debug_bounds(selector)
            .is_some_and(|part| part.size.width > px(0.) && grid.intersect(&part) == part)
    };
    let last_cell = "result-row-cell-0-40";
    assert!(!visible(cx, last_cell));
    cx.simulate_keystrokes("right end");
    settle(cx);
    assert!(
        visible(cx, last_cell),
        "Right then End reveals the last cell"
    );
    assert!(visible(cx, "result-row-header-40") && says(cx, "r0c39"));
    assert!(cx.update(|w, _| rows.is_focused(w)));

    cx.simulate_keystrokes("home");
    settle(cx);
    assert!(visible(cx, "result-row-cell-0-1") && says(cx, "r0c0"));
    assert!(!visible(cx, last_cell));
    assert_eq!(item(&studio, cx), Some(Item::Output(0)));

    cx.simulate_keystrokes("down down");
    settle(cx);
    let tree: serde_json::Value =
        cx.update(|w, _| serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap());
    let active = tree["active_descendant_focus"]
        .as_str()
        .expect("focused row");
    assert_eq!(tree["nodes"][active]["aria"]["row_index"], 2);
}

#[gpui::test]
fn the_focused_result_stays_visible_when_only_the_window_height_shrinks(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    let names = [
        "first", "second", "third", "r3", "r4", "r5", "r6", "r7", "r8",
    ];
    let outputs = names.into_iter().enumerate().map(|(at, name)| {
        let value = if at == 5 {
            table(3, 40)
        } else {
            Value::Text(name.into())
        };
        (name, value)
    });
    give(&studio, cx, outputs.collect());
    open_result_list(&studio, cx);
    let selected = "run-results-output-r5";
    let focus = studio.read_with(cx, |s, _| {
        s.results
            .as_ref()
            .unwrap()
            .item_focus(Item::Output(5))
            .unwrap()
            .clone()
    });
    let focused = |cx: &mut VisualTestContext| cx.update(|w, _| focus.is_focused(w));
    let list = cx.debug_bounds("results-list").unwrap();
    let row = cx.debug_bounds(selected).unwrap();
    assert_eq!(item(&studio, cx), Some(Item::Output(5)));
    assert_eq!(list.intersect(&row), row);
    assert!(focused(cx));

    cx.simulate_resize(size(px(1440.), px(720.)));
    settle(cx);
    let shorter = cx.debug_bounds("results-list").unwrap();
    assert_eq!(shorter.size.width, list.size.width);
    assert!(
        shorter.bottom() < row.bottom(),
        "the old position would now clip the row"
    );
    let row = cx.debug_bounds(selected).unwrap();
    assert_eq!(
        shorter.intersect(&row),
        row,
        "height-only resize reveals the focused result"
    );
    assert!(focused(cx));

    cx.simulate_event(gpui::ScrollEvent {
        position: shorter.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-500.))),
        ..Default::default()
    });
    settle(cx);
    let row = cx.debug_bounds(selected).unwrap();
    assert!(
        row.top() < shorter.top(),
        "manual scrolling is still possible"
    );
}

/// The splitter may be pulled further than the panel can go. It stops there,
/// lets go, and still has the keyboard.
#[gpui::test]
fn the_splitter_keeps_the_keyboard_past_its_limit(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    give(&studio, cx, vec![("first", table(200, 3))]);
    let before = studio.read_with(cx, |s, _| (s.workbench.prefs, s.workbench.persisted));
    let height = |cx: &mut VisualTestContext| cx.debug_bounds("results-dock").unwrap().size.height;
    let mut seen = Vec::new();
    for far in [-2000., -90., 2000.] {
        let from = cx.debug_bounds("results-splitter").unwrap().center();
        let to = point(from.x, (from.y + px(far)).clamp(px(2.), px(898.)));
        cx.simulate_mouse_down(from, MouseButton::Left, Default::default());
        for part in [0.3, 0.7, 1.] {
            let at = point(from.x, from.y + (to.y - from.y) * part);
            cx.simulate_mouse_move(at, MouseButton::Left, Default::default());
            settle(cx);
        }
        cx.simulate_mouse_up(to, MouseButton::Left, Default::default());
        settle(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.separators[Side::Bottom as usize].is_focused(w), "{far}");
            assert!(s.workbench.drag.is_none(), "{far}");
            assert_eq!((s.workbench.prefs, s.workbench.persisted), before);
        });
        let canvas = cx.debug_bounds("designer-scroll").unwrap();
        assert!(canvas.size.height > px(0.), "{far}");
        seen.push(height(cx));
    }
    assert_eq!(seen[0], seen[1], "it was at its most already");
    assert!(seen[2] < seen[0], "{seen:?}");
    // The keys go on from where the pointer left it.
    cx.simulate_keystrokes("up");
    settle(cx);
    assert!(height(cx) > seen[2]);
}

#[gpui::test]
fn results_without_a_final_table_stack_in_a_narrow_window(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1080., 800.));
    give(
        &studio,
        cx,
        vec![
            ("first", Value::Text("first result".into())),
            ("second", Value::Text("second result".into())),
        ],
    );
    assert!(cx.debug_bounds("results-toggle-list").is_none());
    let before = studio.read_with(cx, |s, _| (s.workbench.prefs, s.workbench.persisted));
    for width in [352., 420., 640., 1080., 1200.] {
        cx.simulate_resize(size(px(width), px(800.)));
        settle(cx);
        let dock = cx.debug_bounds("results-dock").unwrap();
        let list = cx.debug_bounds("results-list").unwrap();
        let viewer = cx.debug_bounds("result-viewer").unwrap();
        assert!(dock.right() <= px(width));
        assert_eq!(dock.intersect(&list), list);
        assert_eq!(dock.intersect(&viewer), viewer);
        if dock.size.width < px(420.) {
            assert_eq!(list.left(), viewer.left());
            assert_eq!(list.right(), viewer.right());
            assert!(list.bottom() <= viewer.top());
        } else {
            assert_eq!(list.top(), viewer.top());
            assert_eq!(list.bottom(), viewer.bottom());
            assert!(list.right() <= viewer.left());
        }
        studio.read_with(cx, |s, _| {
            assert_eq!((s.workbench.prefs, s.workbench.persisted), before);
        });
    }
}

#[gpui::test]
fn a_large_table_draws_only_what_is_in_sight(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    give(&studio, cx, vec![("first", table(100_000, 3))]);
    assert!(cx.debug_bounds("designer-scroll").is_some());
    let started = Instant::now();
    for _ in 0..10 {
        settle(cx);
    }
    println!("30 frames of 100,000 x 41 in {:?}", started.elapsed());
    assert!(cx.debug_bounds("rows-row-0").is_some());
    assert!(cx.debug_bounds("rows-row-100").is_none());
    assert!(says(cx, "r0c0") && !says(cx, "r500c0"));
    // Copy takes the whole table or says why it does not.
    choose_entry(cx, "run-export-copy");
    assert!(says(cx, "Too large to copy."));
    assert!(cx.read_from_clipboard().is_none());
    give(&studio, cx, vec![("first", table(3, 2))]);
    choose_entry(cx, "run-export-copy");
    let text = cx.read_from_clipboard().unwrap().text().unwrap();
    assert_eq!(text.lines().count(), 4);
    assert!(says(cx, "Table copied."));
}

#[gpui::test]
fn a_run_without_a_result_says_so_and_results_wait_for_a_run(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    give(&studio, cx, vec![]);
    assert!(cx.debug_bounds("results-nothing").is_some());
    // The keyboard is on something that is there.
    cx.update(|w, c| {
        let open = &studio.read(c).sheet.bar;
        assert!(open.is_focused(w));
    });
    studio.update(cx, |s, c| {
        s.results = None;
        s.sheet.results = false;
        c.notify();
    });
    settle(cx);
    // Before a run there is nothing to say, and so there is no line.
    assert!(cx.debug_bounds("results-dock").is_none());
    assert!(cx.debug_bounds("results-toggle").is_none());
}

/// The view Results keeps the commands of the workflow that make sense there.
#[gpui::test]
fn undo_and_run_work_in_the_view_and_the_rest_leaves_it(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    studio.update_in(cx, |s, w, c| s.open_results(w, c));
    settle(cx);
    studio.update_in(cx, |s, w, c| {
        s.document.editable_mut().unwrap().selected = Some(id("trim"));
        s.execute(palette::Command::Duplicate, w, c);
    });
    settle(cx);
    let steps = |s: &Studio| s.document.editable().unwrap().document().body().len();
    studio.read_with(cx, |s, _| {
        assert_eq!(steps(s), 2);
    });
    studio.update_in(cx, |s, w, c| s.open_results(w, c));
    settle(cx);
    assert!(cx.debug_bounds("run-results-old").is_some());
    assert!(says(cx, "From before your last change"));
    cx.simulate_keystrokes("ctrl-z");
    settle(cx);
    studio.read_with(cx, |s, _| {
        assert!(s.sheet.results);
        assert_eq!(steps(s), 1);
    });
    // The keys that change steps have nothing to work on here.
    cx.simulate_keystrokes("delete");
    settle(cx);
    studio.read_with(cx, |s, _| assert_eq!(steps(s), 1));
    let before = studio.read_with(cx, |s, _| s.in_memory_generation);
    let_run_key_go(cx);
    cx.executor().advance_clock(RUN_AFTER_STOP);
    cx.simulate_keystrokes("ctrl-f5");
    for _ in 0..20 {
        cx.executor().advance_clock(Duration::from_millis(20));
        settle(cx);
    }
    studio.read_with(cx, |s, _| {
        assert_eq!(s.in_memory_generation, before + 1);
        assert!(s.sheet.results && s.last_report().is_some());
    });
    assert!(cx.debug_bounds("run-results-old").is_none());
}

/// While it runs again, what the last run gave stays where it was, and Stop is
/// exactly where Run was. A run that gives nothing leaves the old results.
#[gpui::test]
fn a_second_run_moves_nothing_and_a_failed_one_keeps_the_old_results(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    give(&studio, cx, vec![("first", table(3, 2))]);
    for _ in 0..2 {
        let parts = ["results-sheet", "result-rows", "search-commands"];
        let before = parts.map(|part| cx.debug_bounds(part).expect(part));
        let run = cx.debug_bounds("runtime-v1-run").unwrap();
        // Stop has the place of Run and of the arrow beside it.
        let run = run.union(&cx.debug_bounds("run-menu-trigger").unwrap());
        cx.executor().advance_clock(RUN_AFTER_STOP);
        studio.update_in(cx, |s, w, c| s.run_and_hold(w, c));
        settle(cx);
        let now = |cx: &mut VisualTestContext| parts.map(|part| cx.debug_bounds(part).expect(part));
        assert_eq!(now(cx), before);
        assert_eq!(cx.debug_bounds("runtime-v1-toolbar-stop"), Some(run));
        assert!(cx.debug_bounds("run-results-running").is_some());
        assert!(cx.debug_bounds("run-results-spinner").is_none());
        studio.update(cx, |s, c| s.copy_open_result(c));
        assert!(cx.read_from_clipboard().is_none(), "nothing to take yet");
        for _ in 0..20 {
            cx.executor().advance_clock(Duration::from_millis(20));
            settle(cx);
        }
        assert!(cx.debug_bounds("run-results-spinner").is_some());
        assert_eq!(now(cx), before);
        studio.read_with(cx, |s, _| s.let_run_end());
        for _ in 0..20 {
            cx.executor().advance_clock(Duration::from_millis(20));
            settle(cx);
        }
        assert!(cx.debug_bounds("run-results-running").is_none());
        give(&studio, cx, vec![("first", table(3, 2))]);
    }
    let failed = Terminal::Failed(lensweft_runtime::runtime_v1::Failure::Limit);
    end(&studio, cx, Some(failed), vec![]);
    assert_eq!(item(&studio, cx), Some(Item::Problem));
    show_all(cx);
    click(cx, "result-previous-first");
    assert!(cx.debug_bounds("result-rows").is_some());
    assert!(says(cx, "Previous run, 3 rows"));
    // Earlier comparisons can label their workbook. Ordinary tables offer no export here.
    saves_no_table(cx);
}

/// Results of a part never look like those of all, not even after the next run.
#[gpui::test]
fn a_part_stays_a_part_and_tells_no_wrong_reason(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    let part = |cx: &mut VisualTestContext, reached: bool| {
        studio.update(cx, |s, c| {
            s.results.as_mut().unwrap().until = Some(Until {
                step: id("trim"),
                title: "Trim text".into(),
                reached,
                rounds: Vec::new(),
            });
            c.notify();
        });
        settle(cx);
    };
    end(&studio, cx, None, vec![("first", table(3, 2))]);
    part(cx, true);
    assert!(says(cx, "Only up to Trim text"));
    let failed = Terminal::Failed(lensweft_runtime::runtime_v1::Failure::Limit);
    end(&studio, cx, Some(failed), vec![]);
    show_all(cx);
    assert!(says(cx, "Previous run, only a part, 3 rows"));

    // The step itself can be what failed: the workflow went no other way.
    part(cx, false);
    assert!(says(cx, "This run was only up to Trim text"));
    assert!(!says(cx, "went another way"));
    end(&studio, cx, Some(Terminal::Stopped), vec![]);
    part(cx, false);
    assert!(!says(cx, "went another way"));
    end(&studio, cx, Some(Terminal::Succeeded), vec![]);
    part(cx, false);
    assert!(says(cx, "went another way"));
}

/// Two presses, one after the other, are one run: its results stay.
#[gpui::test]
fn a_second_press_right_after_a_run_does_not_run_again(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    let runs = |s: &Studio, _: &App| s.in_memory_generation;
    let before = studio.read_with(cx, runs);
    let report = studio.read_with(cx, |s, _| Arc::clone(&s.results.as_ref().unwrap().report));
    for _ in 0..2 {
        cx.simulate_keystrokes("ctrl-f5");
        settle(cx);
    }
    studio.update_in(cx, |s, w, c| s.run_in_memory(None, w, c));
    settle(cx);
    studio.read_with(cx, |s, _| {
        assert_eq!(s.in_memory_generation, before);
        assert!(s.in_memory.is_none());
        assert!(Arc::ptr_eq(&s.results.as_ref().unwrap().report, &report));
    });
    // The key is let go, and this is another press.
    let_run_key_go(cx);
    cx.executor().advance_clock(RUN_AFTER_STOP);
    cx.simulate_keystrokes("ctrl-f5");
    settle(cx);
    assert_eq!(studio.read_with(cx, runs), before + 1);
}

fn let_run_key_go(cx: &mut VisualTestContext) {
    let keystroke = gpui::Keystroke::parse("ctrl-f5").unwrap();
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
}

/// One long press is one run, on a computer that repeats a key late and often.
#[gpui::test]
fn a_run_key_that_is_held_down_runs_once(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    let runs = |s: &Studio, _: &App| s.in_memory_generation;
    for first in [250, 1000] {
        let_run_key_go(cx);
        cx.executor().advance_clock(Duration::from_secs(3));
        let before = studio.read_with(cx, runs);
        cx.simulate_keystrokes("ctrl-f5");
        settle(cx);
        assert_eq!(studio.read_with(cx, runs), before + 1);
        cx.executor().advance_clock(Duration::from_millis(first));
        for _ in 0..60 {
            cx.simulate_keystrokes("ctrl-f5");
            settle(cx);
            cx.executor().advance_clock(Duration::from_millis(33));
        }
        assert_eq!(studio.read_with(cx, runs), before + 1, "{first}");
    }
}

#[gpui::test]
fn a_text_is_copied_within_the_limits_of_a_table(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    let limit = 256 * 1024;
    for (text, words) in [
        ("x".repeat(limit), "Copied."),
        ("x".repeat(limit + 1), "Too large to copy."),
        (
            "a\0b".into(),
            "This value has a sign that cannot be copied.",
        ),
    ] {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into()));
        give(&studio, cx, vec![("first", Value::Text(text.clone()))]);
        choose_entry(cx, "run-export-copy");
        studio.read_with(cx, |s, _| {
            assert_eq!(
                (s.status_text().as_ref(), s.error),
                (words, words != "Copied.")
            );
        });
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        let right = if words == "Copied." { &text } else { "before" };
        assert!(copied.as_deref() == Some(right), "{words}");
    }
}

/// The keys that change the chosen step belong to the flowchart.
#[gpui::test]
fn a_key_on_a_result_never_changes_the_chosen_step(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    studio.update(cx, |s, _| {
        s.document.editable_mut().unwrap().selected = Some(id("trim"));
    });
    let bytes = |s: &Studio, _: &App| s.document.editable().unwrap().workflow_bytes();
    let before = studio.read_with(cx, bytes);
    for outputs in [
        vec![("first", Value::Text("one".into()))],
        vec![("first", table(3, 2))],
        vec![("first", table(3, 2)), ("second", table(2, 2))],
    ] {
        give(&studio, cx, outputs);
        for key in ["delete", "a", "ctrl-d", "alt-down", "space", "down"] {
            cx.simulate_keystrokes(key);
            settle(cx);
            studio.read_with(cx, |s, c| {
                assert!(s.no_open_form(), "{key}");
                assert!(bytes(s, c) == before, "{key}");
            });
        }
        // Escape lets go of a chosen row, then puts the sheet away and gives
        // the keys back to the flowchart.
        cx.simulate_keystrokes("escape");
        settle(cx);
        if cx.debug_bounds("results-sheet").is_some() {
            cx.simulate_keystrokes("escape");
            settle(cx);
        }
        assert!(cx.debug_bounds("results-sheet").is_none());
        cx.update(|w, c| assert!(studio.read(c).focus.is_focused(w)));
    }
    cx.simulate_keystrokes("delete");
    settle(cx);
    assert!(studio.read_with(cx, bytes) != before);
}

/// Every control of the sheet, not only the one that has the keys at first.
#[gpui::test]
fn no_control_of_the_sheet_lets_a_key_change_the_chosen_step(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    studio.update(cx, |s, _| {
        s.document.editable_mut().unwrap().selected = Some(id("trim"));
    });
    let bytes = |s: &Studio, _: &App| s.document.editable().unwrap().workflow_bytes();
    let before = studio.read_with(cx, bytes);
    for control in 0..4 {
        give(&studio, cx, vec![("first", table(3, 2))]);
        if control == 3 {
            // An entry of the open menu: how the values in a CSV are parted.
            click(cx, "results-export-menu");
            assert!(cx.debug_bounds("run-export-semicolon").is_some());
        }
        let handle = studio.read_with(cx, |s, _| match control {
            0 => s.separators[Side::Bottom as usize].clone(),
            1 => s.sheet.bar.clone(),
            2 => s.sheet.menus[1].clone(),
            _ => s.sheet.entries[3].clone(),
        });
        cx.update(|w, c| {
            assert!(handle.is_rendered(w), "{control}");
            w.focus(&handle, c);
        });
        settle(cx);
        cx.update(|w, _| assert!(handle.is_focused(w), "{control}"));
        for key in ["delete", "a", "ctrl-x", "ctrl-v", "ctrl-d", "alt-down"] {
            cx.simulate_keystrokes(key);
            settle(cx);
            studio.read_with(cx, |s, c| {
                assert!(s.no_open_form() && s.placing.is_none(), "{control} {key}");
                assert!(bytes(s, c) == before, "{control} {key}");
            });
        }
        if control == 3 {
            cx.simulate_keystrokes("escape");
            settle(cx);
            assert!(cx.debug_bounds("run-export-semicolon").is_none());
        }
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert!(cx.debug_bounds("results-sheet").is_none(), "{control}");
    }
}

#[gpui::test]
fn data_and_results_have_their_own_places_beside_the_workflow(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    give(&studio, cx, vec![("first", table(3, 2))]);
    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().selected = Some(id("trim"));
        c.notify();
    });
    settle(cx);
    let snapshot = |s: &Studio, _: &App| {
        let draft = s.document.editable().unwrap();
        (draft.workflow_bytes(), draft.selected.clone())
    };
    let before = studio.read_with(cx, snapshot);
    let sheet = cx.debug_bounds("results-dock").unwrap();
    for tab in ["data-tab", "actions-tab", "data-tab"] {
        click(cx, tab);
        let canvas = cx.debug_bounds("designer-scroll").unwrap();
        let panel = cx.debug_bounds("left-panel-tabs").unwrap();
        // Left, middle and below, and neither moves the other.
        assert!(panel.right() <= canvas.left() && canvas.bottom() <= sheet.top());
        assert_eq!(cx.debug_bounds("results-dock"), Some(sheet));
        assert!(cx.debug_bounds("flowchart-title-trim").is_some());
        assert!(studio.read_with(cx, snapshot) == before);
    }
    // F6 goes on from the last panel to the line with the answer.
    cx.simulate_keystrokes("escape f6 f6");
    settle(cx);
    cx.update(|w, c| assert!(studio.read(c).sheet.panel.contains_focused(w, c)));
    let answer = studio.read_with(cx, |s, _| s.sheet.bar.clone());
    cx.update(|w, c| w.focus(&answer, c));
    assert!(cx.debug_bounds("results-sheet").is_some());
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(cx.debug_bounds("results-sheet").is_none());
    cx.update(|w, c| assert!(studio.read(c).focus.is_focused(w)));
    click(cx, "results-toggle");

    // Canvas keys keep their usual scope while Results is open.
    let step = cx.debug_bounds("flowchart-title-trim").unwrap().center();
    cx.simulate_click(step, Default::default());
    settle(cx);
    studio.update_in(cx, |s, w, c| assert!(!s.results_have_keys(w, c)));
    assert!(studio.read_with(cx, snapshot) == before);
    // Results opened by themselves after the run, so Escape closes them from
    // here too, and nothing else.
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(cx.debug_bounds("results-sheet").is_none());
    assert!(studio.read_with(cx, snapshot) == before);
}

#[gpui::test]
fn a_narrow_dock_reopens_results_with_the_workflow_in_sight(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (640., 480.));
    give(
        &studio,
        cx,
        vec![("first", table(2, 2)), ("second", table(3, 2))],
    );
    assert!(cx.debug_bounds("results-sheet").is_some());
    let before = item(&studio, cx);
    click(cx, "results-toggle");
    assert!(cx.debug_bounds("results-sheet").is_none());
    assert!(cx.debug_bounds("flowchart-title-trim").is_some());
    click(cx, "results-toggle");
    assert!(cx.debug_bounds("results-sheet").is_some());
    let canvas = cx.debug_bounds("designer-scroll").unwrap();
    let sheet = cx.debug_bounds("results-dock").unwrap();
    assert!(canvas.bottom() <= sheet.top());
    assert!(cx.debug_bounds("flowchart-title-trim").is_some());
    assert_eq!(item(&studio, cx), before);
    studio.update_in(cx, |s, w, c| assert!(s.results_have_keys(w, c)));
}

#[gpui::test]
fn a_narrow_dock_shows_progress_for_a_held_rerun(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (640., 480.));
    assert!(cx.debug_bounds("results-sheet").is_some());
    cx.executor().advance_clock(RUN_AFTER_STOP);
    studio.update_in(cx, |s, w, c| s.run_and_hold(w, c));
    settle(cx);
    assert!(cx.debug_bounds("run-results-running").is_some());
    for _ in 0..20 {
        cx.executor().advance_clock(Duration::from_millis(20));
        settle(cx);
    }
    // The old results keep their place, and their line says what goes on.
    assert!(cx.debug_bounds("results-sheet").is_some());
    let line = cx.debug_bounds("run-results-running").unwrap();
    let canvas = cx.debug_bounds("designer-scroll").unwrap();
    assert!(canvas.bottom() <= line.top() && line.right() <= px(640.));
    assert!(cx.debug_bounds("runtime-v1-toolbar-stop").is_some());
    studio.read_with(cx, |s, _| s.let_run_end());
    for _ in 0..20 {
        cx.executor().advance_clock(Duration::from_millis(20));
        settle(cx);
    }
    assert!(cx.debug_bounds("results-sheet").is_some());
    assert!(cx.debug_bounds("run-progress").is_none());
}

#[gpui::test]
fn a_narrow_dock_puts_the_step_details_below_the_step_list(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (420., 600.));
    choose_entry(cx, "results-tab-steps");
    click(cx, "run-summary-step-trim");
    let list = cx.debug_bounds("run-summary-steps").unwrap();
    let detail = cx.debug_bounds("run-step-detail").unwrap();
    let show = cx.debug_bounds("run-step-show").unwrap();
    assert!(list.bottom() <= detail.top());
    assert_eq!(list.size.width, detail.size.width);
    assert!(detail.size.width >= px(200.));
    assert!(detail.contains(&show.origin) && show.right() <= detail.right());
    assert!(show.bottom() <= detail.bottom());
    assert!(cx.debug_bounds("designer-scroll").unwrap().bottom() <= list.top());
    click(cx, "run-step-show");
    studio.read_with(cx, |s, _| {
        assert_eq!(s.document.editable().unwrap().selected, Some(id("trim")));
    });
    assert!(cx.debug_bounds("flowchart-title-trim").is_some());
}

#[gpui::test]
fn a_long_list_keeps_the_chosen_result_in_sight(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1000., 640.));
    let names: Vec<_> = (0..20).map(|at| format!("r{at}")).collect();
    let values = names
        .iter()
        .map(|name| (name.as_str(), Value::Text(name.clone())));
    give(&studio, cx, values.collect());
    assert!(cx.debug_bounds("results-toggle-list").is_none());
    let seen = |cx: &mut VisualTestContext, name: &str| {
        let row = format!("run-results-output-{name}").leak();
        let (row, list) = (cx.debug_bounds(row), cx.debug_bounds("results-list"));
        let (row, list) = (row.unwrap(), list.unwrap());
        list.top() <= row.top() && row.bottom() <= list.bottom()
    };
    assert!(seen(cx, names.last().unwrap()), "last output is revealed");
    assert!(!seen(cx, &names[0]), "not all outputs fit in the list");
    for name in names.iter().rev().skip(1) {
        cx.simulate_keystrokes("up");
        settle(cx);
        assert!(seen(cx, name), "{name}");
    }
}

#[gpui::test]
fn a_workflow_stop_hides_this_runs_rows_but_keeps_the_log_and_previous_table(
    app: &mut TestAppContext,
) {
    use serde_json::json;
    let (studio, cx) = ran(app, (1440., 900.));
    give(&studio, cx, vec![("first", table(3, 2))]);
    let log = json!({"kind":"action","id":"say","action":"system.log","version":1,
        "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":"Read"}}},"outputs":{}});
    let stop = json!({"kind":"stop","id":"finish","version":1});
    let mut report = result_export::tests::read_report(b"Item\nTea\nInk\n", vec![log, stop]);
    let (reader, output) = (id("reader"), id("table"));
    assert_eq!(report.terminal, Terminal::WorkflowStopped);
    assert_eq!(
        report.first_rows.get(&reader, &output).unwrap().rows[1][0].text,
        "Ink"
    );
    assert_eq!(report.tables[0].rows, 2);
    studio.update_in(cx, |s, w, c| {
        let old = s.last_report().unwrap();
        report.workflow_id = old.workflow_id.clone();
        report.revision = old.revision;
        report.generation = old.generation;
        s.replace_report(report, w, c);
        let results = s.results.as_ref().unwrap();
        assert_eq!(results.status(), ExecutionStatus::WorkflowStopped);
        assert_eq!(results.report.events.last().unwrap().node, id("finish"));
        assert_eq!(results.report.log.entries.len(), 1);
        assert!(results.report.outputs.is_empty() && results.report.tables.is_empty());
        assert!(results.report.first_rows.get(&reader, &output).is_none());
        assert!(!s.run_has_rows_of(&reader) && s.kept_table(&output).is_none());
        let items: Vec<_> = results.items.iter().map(|(item, _)| *item).collect();
        assert_eq!(items, [Item::Log, Item::Previous(0)]);
    });
    settle(cx);
    show_all(cx);
    click(cx, "result-previous-first");
    assert!(says(cx, "Previous run, 3 rows"));
}

#[gpui::test]
fn a_failed_run_with_table_results_has_a_visible_keyboard_and_pointer_log(
    app: &mut TestAppContext,
) {
    use lensweft_runtime::runtime_v1::Failure;
    use serde_json::json;

    let (studio, cx) = ran(app, (1440., 900.));
    give(&studio, cx, vec![("first", table(3, 2))]);
    let literal = |value: &str| json!({"kind":"literal","value":{"type":"Text","value":value}});
    let log = json!({"kind":"action","id":"say","action":"system.log","version":1,
        "inputs":{"message":literal("Read the invoice table")},"outputs":{}});
    let raise = json!({"kind":"action","id":"raise","action":"queue.raise_business","version":1,
        "inputs":{"code":literal("CHECK_INVOICE"),"message":literal("Check the invoice")},"outputs":{}});
    let mut report = result_export::tests::read_report(b"Item\nTea\nInk\n", vec![log, raise]);
    assert_eq!(
        report.terminal,
        Terminal::Failed(Failure::BusinessException)
    );
    assert_eq!(report.tables[0].rows, 2);
    assert_eq!(report.log.entries.len(), 1);
    studio.update_in(cx, |s, w, c| {
        report.workflow_id = s.last_report().unwrap().workflow_id.clone();
        s.replace_report(report, w, c);
    });
    settle(cx);
    assert_eq!(item(&studio, cx), Some(Item::Problem));
    assert!(says(cx, "Check the invoice"));
    // Beside what went wrong, or below it where there is no room beside it.
    for (width, beside) in [(420., false), (1440., true)] {
        cx.simulate_resize(size(px(width), px(900.)));
        settle(cx);
        let sheet = cx.debug_bounds("results-sheet").unwrap();
        let shortcut = cx.debug_bounds("results-open-log").unwrap();
        let pane = cx.debug_bounds("result-viewer").unwrap();
        assert_eq!(sheet.intersect(&shortcut), shortcut, "{width}");
        assert!(shortcut.size.height > px(0.) && !shortcut.intersects(&pane));
        assert_eq!(shortcut.left() >= pane.right(), beside, "{width}");
    }
    assert!(says(cx, "1 log entry"));

    let focus = studio.read_with(cx, |s, _| s.results.as_ref().unwrap().focus.log.clone());
    for _ in 0..12 {
        if cx.update(|w, _| focus.is_focused(w)) {
            break;
        }
        cx.simulate_keystrokes("tab");
        settle(cx);
    }
    assert!(cx.update(|w, _| focus.is_focused(w)));
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(item(&studio, cx), Some(Item::Log));
    assert!(says(cx, "Read the invoice table"));
    let reader = studio.read_with(cx, |s, _| s.results.as_ref().unwrap().focus.reading.clone());
    assert!(cx.update(|w, _| reader.is_focused(w)));

    show_all(cx);
    click(cx, "result-previous-first");
    assert!(cx.debug_bounds("result-rows").is_some());
    click(cx, "results-open-log");
    assert_eq!(item(&studio, cx), Some(Item::Log));
    assert!(says(cx, "Read the invoice table"));
}

#[gpui::test]
fn a_stopped_run_gives_nothing_by_its_steps_either(app: &mut TestAppContext) {
    use lensweft_runtime::runtime_v1::StepTable;
    let (studio, cx) = ran(app, (1440., 900.));
    studio.update_in(cx, |s, w, c| {
        // The run before it gave nothing that could stay.
        let mut empty = s.results.take().unwrap();
        let report = Arc::get_mut(&mut empty.report).expect("one owner");
        (report.outputs, report.tables) = Default::default();
        s.results = Some(empty);
        let old = s.last_report().unwrap();
        let report = RunReport {
            caught: Vec::new(),
            workflow_id: old.workflow_id.clone(),
            revision: old.revision,
            generation: old.generation,
            terminal: Terminal::Stopped,
            rejected_node: None,
            refused_file: None,
            refused_column: None,
            refused_variable: None,
            script_problem: None,
            log: Default::default(),
            business_reason: None,
            cells: Vec::new(),
            tables: vec![StepTable {
                node: id("trim"),
                output: id("first"),
                rows: 1_234,
                columns: 2,
                source_rows: vec![],
                right_alone: None,
                overwritten_in_loop: false,
            }],
            first_rows: Default::default(),
            events: Vec::new(),
            outputs: vec![(id("first"), table(3, 2))],
        };
        s.replace_report(report, w, c);
        s.open_results(w, c);
    });
    settle(cx);
    assert!(cx.debug_bounds("results-nothing").is_some());
    choose_entry(cx, "results-tab-steps");
    assert!(cx.debug_bounds("run-summary-step-trim").is_some());
    assert!(!says(cx, "1,234"));
}

/// Undo keeps the keyboard in the list, and a new step shows in the flowchart.
#[gpui::test]
fn commands_from_the_view_lead_to_what_they_change(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("ctrl-f5").unwrap(),
    });
    // Turning the flowchart changes no step, so the results are not old.
    cx.simulate_keystrokes("escape alt-2");
    settle(cx);
    studio.update_in(cx, |s, w, c| s.open_results(w, c));
    settle(cx);
    assert!(cx.debug_bounds("run-results-status").is_some());
    assert!(cx.debug_bounds("run-results-old").is_none());
    cx.simulate_keystrokes("escape alt-1");
    settle(cx);

    studio.update_in(cx, |s, w, c| {
        s.document.editable_mut().unwrap().selected = Some(id("trim"));
        w.focus(&s.focus, c);
        s.execute(palette::Command::Duplicate, w, c);
    });
    let steps = |s: &Studio, _: &App| s.document.editable().unwrap().document().body().len();
    assert_eq!(studio.read_with(cx, steps), 2);
    let texts = ["first", "second"].map(|name| (name, Value::Text(name.into())));
    give(&studio, cx, texts.into());
    studio.update_in(cx, |s, w, c| s.open_results(w, c));
    settle(cx);
    cx.simulate_keystrokes("ctrl-z");
    settle(cx);
    assert_eq!(studio.read_with(cx, steps), 1);
    assert_eq!(item(&studio, cx), Some(Item::Output(1)));
    assert!(cx.debug_bounds("results-toggle-list").is_none());
    cx.simulate_keystrokes("up");
    settle(cx);
    assert_eq!(item(&studio, cx), Some(Item::Output(0)));

    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input("add");
    settle(cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    studio.read_with(cx, |s, _| {
        assert!(s.picker.is_some(), "the place to look for an action");
    });
    assert!(cx.debug_bounds("designer-scroll").is_some());
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert_eq!(item(&studio, cx), Some(Item::Output(0)));
    assert!(cx.debug_bounds("result-viewer").is_some());

    let draft = |s: &Studio, _: &App| {
        let draft = s.document.editable().unwrap();
        (draft.selected.clone(), draft.workflow_bytes())
    };
    let before = studio.read_with(cx, draft);
    let generation = studio.read_with(cx, |s, _| s.in_memory_generation);
    cx.simulate_keystrokes("f5");
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("f5").unwrap(),
    });
    settle(cx);
    assert!(cx.debug_bounds("check-panel").is_some());
    assert!(cx.update(|w, c| studio.read(c).check_focus().is_focused(w)));
    assert_eq!(studio.read_with(cx, draft), before);
    cx.executor().advance_clock(RUN_AFTER_STOP);
    cx.simulate_keystrokes("ctrl-f5");
    for _ in 0..40 {
        settle(cx);
        if studio.read_with(cx, |s, _| {
            s.in_memory_generation > generation && s.in_memory.is_none()
        }) {
            break;
        }
        cx.executor().advance_clock(Duration::from_millis(20));
    }
    studio.read_with(cx, |s, _| {
        assert_eq!(s.in_memory_generation, generation + 1);
        assert_eq!(s.last_report().unwrap().terminal, Terminal::Succeeded);
        // Results have their own place, so the list beside them can stay.
        assert!(s.check_open());
    });
    assert!(cx.debug_bounds("check-panel").is_some());
    assert!(cx.debug_bounds("run-results-status").is_some());
    studio.update_in(cx, |s, w, c| s.close_check(w, c));
    settle(cx);
    assert_eq!(studio.read_with(cx, draft), before);

    cx.simulate_keystrokes("ctrl-alt-f ctrl-b");
    settle(cx);
    studio.read_with(cx, |s, _| {
        assert!(s.workbench.focus);
        assert_eq!(s.workbench.drawer, Some(Side::Left));
    });
    cx.simulate_keystrokes("ctrl-alt-b");
    settle(cx);
    // Focus keeps the results that are open.
    studio.update_in(cx, |s, w, c| s.open_results(w, c));
    settle(cx);
    let dock = cx.debug_bounds("results-dock").unwrap();
    assert!(cx.debug_bounds("designer-scroll").unwrap().bottom() <= dock.top());
    assert!(cx.debug_bounds("run-results-status").is_some());
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(s.workbench.focus && s.workbench.drawer.is_none());
        assert!(s.results_have_keys(w, c));
    });
    assert_eq!(studio.read_with(cx, draft), before);
}

/// The check from the view Results shows its list beside the workflow.
#[gpui::test]
fn a_check_from_the_results_goes_back_to_the_workflow(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    studio.update_in(cx, |s, w, c| s.open_results(w, c));
    settle(cx);
    cx.simulate_keystrokes("f5");
    settle(cx);
    // It takes the place of Properties, so both can be seen.
    studio.read_with(cx, |s, _| assert!(s.check_open()));
    assert!(cx.debug_bounds("check-panel").is_some());
}

#[test]
fn an_output_from_an_earlier_loop_round_is_not_the_first_writers_result() {
    let mut report = result_export::tests::read_report(b"Item\nTea\n", vec![]);
    assert_eq!(item_at(&report, 0), Some(Item::Output(0)));
    report.tables[0].overwritten_in_loop = true;
    report.outputs[0].1 = table(3, 2);
    assert_eq!(item_at(&report, 0), Some(Item::Rows(0)));
    assert!(first_cells(&report, &id("table")).is_none());
    assert!(run_results::shared_table(&report.tables, &id("table")));
    report.first_rows = Default::default();
    assert_eq!(item_at(&report, 0), None);
}

#[gpui::test]
fn an_earlier_loop_round_cannot_supply_local_table_counts(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    studio.update_in(cx, |s, w, c| {
        let mut report = result_export::tests::read_report(b"Item\nTea\n", vec![]);
        report.tables[0].overwritten_in_loop = true;
        report.outputs.clear();
        s.replace_report(report, w, c);
        assert!(s.kept_table(&id("table")).is_none());
    });
}

#[gpui::test]
fn an_earlier_loop_round_is_not_labelled_as_the_last_round(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    studio.update_in(cx, |s, w, c| {
        let mut report = result_export::tests::read_report(b"Item\nTea\n", vec![]);
        report.tables[0].node = id("trim");
        report.tables[0].overwritten_in_loop = true;
        report.outputs[0].1 = table(3, 2);
        s.replace_report(report, w, c);
        assert_eq!(s.result_round(&id("table")), Some(Round::Earlier));
        assert!(s.kept_table(&id("table")).unwrap().1.is_some());
    });
}

#[test]
fn a_call_in_an_earlier_loop_round_owns_the_result_even_without_a_preview() {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use serde_json::json;

    let read = |node: &str, output: &str| {
        json!({
            "id":node,"kind":"action","action":"csv.read","version":1,
            "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":"fixture.csv"}}},
            "outputs":{"table":output}
        })
    };
    for (jump, previous) in [("break", true), ("continue", false)] {
        let mut body = vec![];
        if previous {
            body.push(read("early", "table"));
        }
        body.push(
            json!({"id":"split","kind":"action","action":"text.split","version":1,
            "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"a,b"}},
                "delimiter":{"kind":"literal","value":{"type":"Text","value":","}}},
            "outputs":{"parts":"parts"}}),
        );
        body.push(
            json!({"id":"each","kind":"for_each","items":"parts","item":"item","body":[
                {"id":"choose","kind":"if","version":2,
                    "condition":{"kind":"rules","match":"all","rules":[{"source":"item",
                        "compare":{"kind":"text","ignore_case":false},"op":"eq",
                        "values":[{"kind":"literal","value":"b"}]}]},
                    "then":[{"kind":jump,"id":"jump","version":1}],"else":[]},
                {"id":"later","kind":"call","version":1,"subflow":"child",
                    "inputs":{},"outputs":{"inside":"table"}}
            ]}),
        );
        let wire = serde_json::to_vec(&json!({
            "schema_version":1,"workflow_id":"export","name":"Export","revision":1,
            "resources":[],"layout":{"positions":{}},"body":body,
            "variables":[{"id":"table","name":"Table","type":"DataTable","scope":"output"},
                {"id":"parts","name":"Parts","type":"List","scope":"local"},
                {"id":"item","name":"Item","type":"Text","scope":"local"}],
            "subflows":[{"id":"child","name":"Child","layout":{"positions":{}},
                "variables":[{"id":"inside","name":"Inside","type":"DataTable","scope":"output"}],
                "body":[read("reader", "inside")]}]
        }))
        .unwrap();
        let OpenedWorkflow::Editable(flow) = decode(&wire).unwrap() else {
            panic!("editable workflow")
        };
        let report = result_export::tests::run_fixture(b"Item\nTea\n", &wire);
        assert_eq!(report.terminal, Terminal::Succeeded);
        assert_eq!(report.outputs[0].0, id("table"));
        if previous {
            assert_eq!(item_at(&report, 0), Some(Item::Rows(0)));
        }
        assert!(current_table(&report, &id("table")).is_none());
        assert_eq!(
            origins(&Draft::new(flow), &report)[&id("table")].1.unwrap(),
            Round::Earlier
        );
    }
}

#[test]
fn catch_break_keeps_the_table_from_the_earlier_round() {
    caught_table_round("break", false);
}

#[test]
fn catch_continue_keeps_the_table_from_the_earlier_round() {
    caught_table_round("continue", false);
}

#[test]
fn outer_rollback_discards_nested_writes_from_every_attempt() {
    caught_table_round("continue", true);
}

fn caught_table_round(jump: &str, nested: bool) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use serde_json::json;

    let read = json!({"id":"read","kind":"action","action":"csv.read","version":1,
        "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":"fixture.csv"}}},
        "outputs":{"table":"table"}});
    let write = if nested {
        json!({"id":"inner","kind":"try","version":1,"attempts":1,"wait_seconds":0,
            "body":[read],"catch":[]})
    } else {
        read
    };
    // Only the second item grows beyond the text limit, after the table was written.
    let attempts = if nested { 2 } else { 1 };
    let wire = serde_json::to_vec(&json!({
        "schema_version":1,"workflow_id":"export","name":"Export","revision":1,
        "resources":[],"layout":{"positions":{}},"subflows":[],
        "variables":[{"id":"table","name":"Table","type":"DataTable","scope":"output"},
            {"id":"parts","name":"Parts","type":"List","scope":"local"},
            {"id":"item","name":"Item","type":"Text","scope":"local"},
            {"id":"text","name":"Text","type":"Text","scope":"local"}],
        "body":[{"id":"split","kind":"action","action":"text.split","version":1,
            "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"a,bbbbbbbbbbbb"}},
                "delimiter":{"kind":"literal","value":{"type":"Text","value":","}}},
            "outputs":{"parts":"parts"}},
            {"id":"each","kind":"for_each","items":"parts","item":"item","body":[
                {"id":"outer","kind":"try","version":1,"attempts":attempts,"wait_seconds":0,
                    "body":[write,{"id":"grow","kind":"action","action":"text.replace","version":1,
                        "inputs":{"text":{"kind":"variable","id":"item"},
                            "from":{"kind":"literal","value":{"type":"Text","value":"b"}},
                            "to":{"kind":"literal","value":{"type":"Text","value":"x".repeat(2000)}}},
                        "outputs":{"text":"text"}}],
                    "catch":[{"kind":jump,"id":"jump","version":1}]}]}]
    }))
    .unwrap();
    let OpenedWorkflow::Editable(flow) = decode(&wire).unwrap() else {
        panic!("editable workflow")
    };
    let report = result_export::tests::run_fixture(b"Item\nTea\n", &wire);
    assert_eq!(report.terminal, Terminal::Succeeded);
    assert_eq!(report.outputs[0].0, id("table"));
    assert!(report.tables.is_empty());
    assert_eq!(
        report
            .events
            .iter()
            .filter(|event| event.node == id("read") && event.phase == Phase::Completed)
            .count(),
        attempts + 1
    );
    assert_eq!(
        origins(&Draft::new(flow), &report)[&id("table")].1.unwrap(),
        Round::Earlier
    );
}
const NOT_IN_LEDGER: &str = "Rows with no matching invoice in the ledger";

/// One step reads "raw", the next one joins two other tables into two results.
fn joined_invoices() -> WorkflowDraft {
    use serde_json::json;
    let long_name = NOT_IN_LEDGER;
    let column = |table: &str| {
        let text = |value: &str| json!({"type":"Text","value":value});
        json!({"type":"Record","value":{"table_id":text(table),"provider_id":text("prior"),
            "schema_id":text(table),"schema_revision":text("v1"),"column_id":text("invoice")}})
    };
    let pair = json!({"type":"Record","value":{"left":column("left"),"right":column("right")}});
    let literal = |kind: &str, value: serde_json::Value| json!({"kind":"literal","value":{"type":kind,"value":value}});
    let wire = json!({
        "schema_version":1,"workflow_id":"flow","name":"Compare invoices","revision":0,
        "variables":[
            {"id":"left","name":"Unpaid","type":"DataTable","scope":"input"},
            {"id":"right","name":"Ledger","type":"DataTable","scope":"input"},
            {"id":"raw","name":"Earlier export","type":"DataTable","scope":"output"},
            {"id":"joined","name":"Joined rows","type":"DataTable","scope":"local"},
            {"id":"unmatched","name":long_name,"type":"DataTable","scope":"local"}
        ],
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "body":[
            {"kind":"action","id":"read","action":"csv.read","version":1,
             "inputs":{"path":literal("FilePath", json!("invoice.csv"))},
             "outputs":{"table":"raw"}},
            {"kind":"action","id":"join","action":"data.join","version":1,
            "inputs":{"left":{"kind":"variable","id":"left"},"right":{"kind":"variable","id":"right"},
              "keys":literal("List",json!([pair])),"mode":literal("Text",json!("inner")),
              "cardinality":literal("Text",json!("one_to_one"))},
            "outputs":{"table":"joined","unmatched":"unmatched"}}]
    });
    use lensweft_editor::workflow::{OpenedWorkflow, column_identity::saved::decode_for_run};
    match decode_for_run(&serde_json::to_vec(&wire).unwrap()).unwrap() {
        OpenedWorkflow::Editable(workflow) => workflow,
        OpenedWorkflow::ReadOnly(readonly) => panic!("editable fixture: {:?}", readonly.reason()),
    }
}

#[gpui::test]
fn two_canvas_badges_fit_and_open_the_named_output_by_keyboard(app: &mut TestAppContext) {
    use lensweft_runtime::runtime_v1::StepTable;
    let (studio, cx) = ran(app, (1280., 720.));
    let long_name = NOT_IN_LEDGER;
    let outputs = [id("joined"), id("unmatched")];
    let step = id("join");
    let workflow = joined_invoices();
    studio.update_in(cx, |s, w, c| {
        let ended = Ended {
            started: std::time::UNIX_EPOCH,
            utc_offset_seconds: Some(0),
            export_names: Default::default(),
            pin: s.results.as_ref().unwrap().pin.clone(),
            identity: s.results.as_ref().unwrap().identity,
            report: RunReport {
                workflow_id: id("flow"),
                revision: 0,
                generation: 1,
                terminal: Terminal::Succeeded,
                rejected_node: None,
                refused_file: None,
                refused_column: None,
                refused_variable: None,
                script_problem: None,
                business_reason: None,
                log: Default::default(),
                caught: Vec::new(),
                cells: Vec::new(),
                first_rows: Default::default(),
                events: Vec::new(),
                tables: [
                    (id("read"), id("raw"), 1),
                    (step.clone(), outputs[0].clone(), 2),
                    (step.clone(), outputs[1].clone(), 3),
                ]
                .into_iter()
                .map(|(node, output, rows)| StepTable {
                    node,
                    output,
                    overwritten_in_loop: false,
                    rows,
                    columns: 2,
                    source_rows: Vec::new(),
                    right_alone: None,
                })
                .collect(),
                outputs: [id("raw"), outputs[0].clone(), outputs[1].clone()]
                    .into_iter()
                    .enumerate()
                    .map(|(at, output)| (output, table(at + 1, 2)))
                    .collect(),
            },
            python: None,
            unsaved: false,
            stopped: false,
            sent_inputs: Vec::new(),
            files: Default::default(),
            took: Duration::from_millis(40),
            inside: None,
            until: None,
        };
        s.replace_document(Document::Editable(Box::new(Draft::new(workflow))), "", w, c);
        s.show_ended_run(
            Ended {
                started: std::time::UNIX_EPOCH,
                utc_offset_seconds: Some(0),
                export_names: Default::default(),
                pin: DraftPin::current(s).unwrap(),
                ..ended
            },
            None,
            w,
            c,
        );
    });
    settle(cx);
    assert_eq!(
        item(&studio, cx),
        Some(Item::Output(1)),
        "the latest writer leads"
    );
    assert!(says(cx, "Joined rows"));
    let first = "flowchart-table-join-joined";
    let second = "flowchart-table-join-unmatched";
    let [left, right] = [first, second].map(|key| cx.debug_bounds(key).unwrap());
    let canvas = cx.debug_bounds("designer-scroll").unwrap();
    assert_eq!(canvas.intersect(&left), left);
    assert_eq!(canvas.intersect(&right), right);
    assert!(left.right() < right.left());
    assert!(says(cx, long_name));

    cx.simulate_mouse_move(right.center(), None, Default::default());
    settle(cx);
    cx.executor().advance_clock(Duration::from_millis(600));
    settle(cx);
    assert!(cx.debug_bounds("studio-status-detail-tip").is_some());
    cx.simulate_mouse_move(point(px(0.), px(0.)), None, Default::default());
    let [left_focus, right_focus] = studio.read_with(cx, |s, _| {
        let controls = s.canvas_controls.borrow();
        [first, second].map(|key| controls[key].focus.clone())
    });
    cx.update(|w, c| w.focus(&left_focus, c));
    cx.simulate_keystrokes("tab");
    settle(cx);
    assert!(cx.update(|w, _| right_focus.is_focused(w)));
    assert!(cx.debug_bounds("flowchart-table-focus-tip").is_some());
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(item(&studio, cx), Some(Item::Output(2)));
    assert_eq!(studio.read_with(cx, |s, c| s.open_rows_text(c).len()), 3);
}

#[gpui::test]
fn an_empty_table_still_has_columns_and_can_be_saved(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    give(&studio, cx, vec![("first", table(0, 4))]);
    assert!(says(cx, "0 rows, 4 columns"));
    assert!(cx.debug_bounds("result-row-header-4").is_some());
    assert!(cx.debug_bounds("rows-row-0").is_none());
    choose_entry(cx, "run-export-save");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| None);
}

#[gpui::test]
fn mounted_w2_export_csv(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    let (studio, cx) = ran(app, (1366., 720.));
    cx.simulate_scale_factor_change(1.);
    give(&studio, cx, vec![("first", table(6, 4))]);
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("Orders.csv");
    let original = b"Order,Amount\nA1,9\n";
    std::fs::write(&path, original).unwrap();
    use crate::ui::form_controls::field::gallery::w2_locales;
    for &locale in w2_locales() {
        studio.update(cx, |s, c| {
            s.locale = locale;
            c.notify();
        });
        settle(cx);
        capture_replacement(
            &studio,
            cx,
            "run-export-save",
            &path,
            locale.label(Msg::Source(
                "Replace this CSV file?",
                "Thay thế tệp CSV này?",
            )),
            "replace-csv",
        );
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
}

#[gpui::test]
fn full_table_view_opens_by_keyboard_and_returns_to_the_same_result(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1280., 720.));
    give(&studio, cx, vec![("first", table(12, 12))]);
    let panel = cx.debug_bounds("result-rows").unwrap();
    let (results_tab, opener) = studio.read_with(cx, |s, _| {
        (
            s.sheet.bar.clone(),
            s.results.as_ref().unwrap().focus.full_table.clone(),
        )
    });
    assert!(cx.update(|w, _| opener.is_rendered(w)));
    cx.update(|w, c| w.focus(&results_tab, c));
    for _ in 0..12 {
        if cx.update(|w, _| opener.is_focused(w)) {
            break;
        }
        cx.simulate_keystrokes("shift-tab");
        settle(cx);
    }
    assert!(cx.update(|w, _| opener.is_focused(w)));
    cx.simulate_keystrokes("ctrl-enter");
    settle(cx);
    let full = cx.debug_bounds("result-full-table").unwrap();
    assert!(full.size.width > panel.size.width);
    assert!(full.size.height > panel.size.height);
    assert!(says(cx, "12 rows · 12 columns"));
    assert!(says(cx, "Table grid"));
    let focus = studio.read_with(cx, |s, c| {
        s.results
            .as_ref()
            .unwrap()
            .table_view
            .as_ref()
            .unwrap()
            .view
            .read(c)
            .focus_handle()
    });
    assert!(cx.update(|w, _| focus.is_focused(w)));
    cx.simulate_keystrokes("ctrl-end");
    settle(cx);
    assert!(says(cx, "L12 · r11c11"));
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(cx.update(|w, _| opener.is_focused(w)));
    assert_eq!(cx.debug_bounds("result-rows"), Some(panel));
    assert_eq!(item(&studio, cx), Some(Item::Output(0)));

    cx.simulate_keystrokes("space");
    settle(cx);
    click(cx, "result-close-full-view");
    assert!(cx.update(|w, _| opener.is_focused(w)));
    assert!(cx.debug_bounds("result-full-table").is_none());
}

#[gpui::test]
fn full_table_csv_follows_visible_order_without_changing_report(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    let csv = b"Amount,Customer\n9.20,Nguyen\n1.10,Tran\n2.30,Pham\n";
    give(
        &studio,
        cx,
        vec![("first", Value::Table(result_export::tests::read_table(csv)))],
    );
    let folder = tempfile::tempdir().unwrap();
    let before = folder.path().join("before.csv");
    let after = folder.path().join("after.csv");
    let finish = |cx: &mut VisualTestContext, path: &Path| {
        cx.simulate_new_path_selection(|_| Some(path.to_owned()));
        settle(cx);
        for _ in 0..40 {
            if path.is_file() {
                break;
            }
            cx.executor().advance_clock(Duration::from_millis(100));
            settle(cx);
        }
        assert!(path.is_file());
    };
    // The kit places the sort button immediately after the header text.
    // Its first click sorts descending, its second ascending.
    for _ in 0..2 {
        let head = cx.debug_bounds("result-row-header-1").unwrap();
        cx.simulate_click(
            gpui::point(head.right() + gpui::px(7.), head.center().y),
            Default::default(),
        );
        settle(cx);
    }
    click(cx, "copy-result");
    let dock = cx.read_from_clipboard().unwrap().text().unwrap();
    assert_eq!(dock.lines().nth(1), Some("1.10\tTran"));
    click(cx, "result-open-full-view");
    assert!(says(cx, "A1 · 9.20"));
    choose_entry(cx, "run-export-save");
    finish(cx, &before);
    assert_eq!(
        std::fs::read_to_string(&before).unwrap(),
        "\u{feff}Amount,Customer\r\n9.20,Nguyen\r\n1.10,Tran\r\n2.30,Pham\r\n"
    );
    click(cx, "table-view-sort-0");
    settle(cx);
    assert!(says(cx, "Ascending in this view"));
    assert!(says(cx, "A1 · 1.10"));
    click(cx, "table-view-sort-0");
    settle(cx);
    assert!(says(cx, "Descending in this view"));
    assert!(says(cx, "A1 · 9.20"));
    choose_entry(cx, "run-export-save");
    finish(cx, &after);
    assert_eq!(
        std::fs::read_to_string(&after).unwrap(),
        "\u{feff}Amount,Customer\r\n9.20,Nguyen\r\n2.30,Pham\r\n1.10,Tran\r\n"
    );
    assert_eq!(
        studio.read_with(cx, |s, _| {
            match &s.results.as_ref().unwrap().report.outputs[0].1 {
                Value::Table(table) => table.rows()[0].cells()[0].clone(),
                _ => panic!("table output"),
            }
        }),
        "9.20"
    );
    click(cx, "result-close-full-view");
    click(cx, "copy-result");
    assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), dock);
    choose_entry(cx, "run-export-visible");
    let returned = folder.path().join("returned.csv");
    finish(cx, &returned);
    assert_eq!(
        std::fs::read_to_string(returned).unwrap(),
        "\u{feff}Amount,Customer\r\n1.10,Tran\r\n2.30,Pham\r\n9.20,Nguyen\r\n"
    );
}

#[gpui::test]
fn the_step_log_from_the_menu_leaves_the_keyboard_where_one_sees_it(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    settle(cx);
    studio.update_in(cx, |s, w, c| {
        w.focus(&s.sheet.menus[results_menu::SheetMenu::View as usize], c);
    });
    cx.simulate_keystrokes("enter down enter");
    settle(cx);
    studio.read_with(cx, |s, _| {
        assert_eq!(s.results.as_ref().unwrap().page, Page::Steps)
    });
    cx.update(|w, c| {
        assert!(
            w.focused(c).is_some_and(|focus| focus.is_rendered(w)),
            "choosing Step log sent focus to an unrendered control"
        );
    });
}

/// A list of texts has no name of its own for its column, so the head is a word
/// of the interface and changes with the language.
#[gpui::test]
fn the_head_of_a_list_of_texts_is_in_the_language_of_the_window(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1440., 900.));
    studio.update_in(cx, |s, w, c| {
        let mut report = result_export::tests::read_report(b"Item\nTea\n", vec![]);
        let texts = ["North", "South"].map(Into::into);
        report
            .outputs
            .push((id("texts"), Value::ListText(texts.into())));
        report.tables.clear();
        s.replace_report(report, w, c);
        s.open_result_named("texts", w, c);
    });
    for (locale, head) in [
        (Locale::En, "Text"),
        (Locale::Vi, "Văn bản"),
        (Locale::En, "Text"),
    ] {
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.results_change_language(w, c);
        });
        settle(cx);
        let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
        let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
        let mut heads = Vec::new();
        named(&tree, "ColumnHeader", &mut heads);
        assert_eq!(heads.last().map(String::as_str), Some(head));
    }
}

fn named(tree: &serde_json::Value, role: &str, found: &mut Vec<String>) {
    match tree {
        serde_json::Value::Object(map) => {
            let is = |key: &str| map.get(key).and_then(|value| value.as_str());
            if is("role") == Some(role) {
                found.extend(is("label").or(is("name")).map(str::to_owned));
            }
            map.values().for_each(|value| named(value, role, found));
        }
        serde_json::Value::Array(all) => all.iter().for_each(|value| named(value, role, found)),
        _ => {}
    }
}

/// The card that runs both steps opens the same table as the steps did.
#[test]
fn a_subflow_opens_the_table_that_its_steps_would_open() {
    use lensweft_editor::{Command, SubflowSelection};
    let mut draft = Draft::new(joined_invoices());
    let report = |tables: [(&str, &str); 3]| RunReport {
        workflow_id: id("flow"),
        revision: 0,
        generation: 1,
        terminal: Terminal::Succeeded,
        rejected_node: None,
        refused_file: None,
        refused_column: None,
        refused_variable: None,
        script_problem: None,
        business_reason: None,
        log: Default::default(),
        caught: Vec::new(),
        cells: Vec::new(),
        first_rows: Default::default(),
        events: Vec::new(),
        tables: tables
            .map(|(node, output)| StepTable {
                node: id(node),
                output: id(output),
                overwritten_in_loop: false,
                rows: 1,
                columns: 2,
                source_rows: Vec::new(),
                right_alone: None,
            })
            .into(),
        outputs: ["raw", "joined", "unmatched"]
            .map(|name| (id(name), table(1, 2)))
            .into(),
    };
    let steps = report([("read", "raw"), ("join", "joined"), ("join", "unmatched")]);
    assert_eq!(shown_first::table(&draft, &steps), Some(1));
    let document = draft.document();
    let selection = SubflowSelection {
        workflow: document.id().clone(),
        revision: document.revision(),
        owner: None,
        scope: Vec::new(),
        steps: vec![id("read"), id("join")],
        name: "Join".into(),
        subflow: id("both"),
        call: id("run"),
    };
    let done = draft.edit_steps(Command::ExtractSubflow(selection));
    assert!(done.is_ok(), "{done:?}");
    let card = report([("run", "raw"), ("run", "joined"), ("run", "unmatched")]);
    assert_eq!(shown_first::table(&draft, &card), Some(1));
    // Steps that stand the other way round.
    let card = report([("run", "joined"), ("run", "unmatched"), ("run", "raw")]);
    assert_eq!(shown_first::table(&draft, &card), Some(0));
}

#[gpui::test]
fn scalar_source_follows_the_completed_writer(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1366., 720.));
    studio.read_with(cx, |s, _| {
        let result = s.results.as_ref().unwrap();
        assert_eq!(result.shown_step(), Some(&id("trim")));
        assert_eq!(result.item_of(&id("trim")), Some(Item::Output(0)));
    });
    assert!(cx.debug_bounds("result-source").is_some());
    give(&studio, cx, vec![("first", Value::Integer(6640))]);
    studio.read_with(cx, |s, _| {
        let result = s.results.as_ref().unwrap();
        assert_eq!(result.shown_step(), None);
        assert_eq!(result.output_title(0, Locale::En), "6,640");
    });
}

#[gpui::test]
fn usual_answers_keep_their_full_width_at_1280(app: &mut TestAppContext) {
    let (studio, cx) = ran(app, (1280., 720.));
    let date = Value::Date(lensweft_editor::Date::new(2027, 2, 14).unwrap());
    for (value, title) in [(table(6, 4), "6 outstanding orders"), (date, "14 Feb 2027")] {
        give(&studio, cx, vec![("first", value)]);
        studio.update(cx, |s, c| {
            let results = s.results.as_mut().unwrap();
            results
                .names
                .insert(id("first"), "outstanding orders".into());
            assert_eq!(results.output_title(0, Locale::En), title);
            c.notify();
        });
        let mut full = None;
        for width in [1800., 1366., 1280.] {
            cx.simulate_resize(size(px(width), px(720.)));
            settle(cx);
            let answer = cx.debug_bounds("run-answer").unwrap();
            let menu = cx.debug_bounds("results-view-menu").unwrap();
            assert!(answer.right() <= menu.left());
            // Only the table title changes from 20 to 17 px on the smallest screen.
            let scale = if width < 1366. && title.starts_with('6') {
                17. / 20.
            } else {
                1.
            };
            let shown = f32::from(answer.size.width);
            let natural = *full.get_or_insert(shown);
            assert!(
                shown + 3. >= natural * scale,
                "{title} at {width}: {shown} of {natural}"
            );
        }
    }
}
