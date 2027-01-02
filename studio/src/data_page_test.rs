//! The page Data in a real window, after runs whose tables are synthetic.
use super::*;
use gpui::{Entity, TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use serde_json::json;
use std::time::Duration;

fn id(text: &str) -> Id {
    Id::new(text).unwrap()
}

/// One step fills "Footer" from the question "Note". The tables come from a
/// report that the tests give.
fn draft() -> Draft {
    let wire = json!({
        "schema_version": 1, "workflow_id": "orders", "name": "Orders", "revision": 0,
        "variables": [
            {"id":"footer","name":"Footer","type":"Text","scope":"output"},
            {"id":"note","name":"Note","type":"Text","scope":"input"},
            {"id":"orders","name":"Orders","type":"DataTable","scope":"output"},
            {"id":"late","name":"Late","type":"DataTable","scope":"output"}
        ],
        "resources": [], "subflows": [], "layout": {"positions": {}},
        "body": [{"kind":"action","id":"trim","action":"text.trim","version":1,
            "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":" done "}}},
            "outputs":{"text":"footer"}}]
    });
    match decode(&serde_json::to_vec(&wire).unwrap()).unwrap() {
        OpenedWorkflow::Editable(flow) => Draft::new(flow),
        OpenedWorkflow::ReadOnly(one) => panic!("{:?}", one.reason()),
    }
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.refresh();
            w.simulate_next_frame(c);
            w.draw(c).clear(c);
        });
    }
}

fn mount(app: &mut TestAppContext, extent: (f32, f32)) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(extent.0), px(extent.1)));
    cx.simulate_accessibility_activation();
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(draft())), "", w, c);
        w.activate_window();
        w.focus(&s.focus, c);
    });
    settle(cx);
    (studio, cx)
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    settle(cx);
}

/// In a low window the wheel brings into sight what is above or further down.
pub(in crate::studio) fn in_sight(
    cx: &mut VisualTestContext,
    selector: &'static str,
) -> Point<Pixels> {
    // What stands above and below the part that scrolls.
    const STILL: [&str; 10] = [
        "data-tab",
        "data-find",
        "data-manage",
        "data-port-apply",
        "data-port-cancel",
        "data-port-type-select",
        "data-name-keep",
        "data-name-leave",
        "data-name-more",
        "data-name-type-select",
    ];
    let at = cx.debug_bounds(selector).expect(selector).center();
    let area = ["data-port-fields", "data-new-fields", "data-list"]
        .into_iter()
        .find_map(|area| cx.debug_bounds(area));
    let Some(area) = area.filter(|_| {
        let kind = selector.starts_with("data-port-kind") || selector.starts_with("data-kind");
        selector.starts_with("data-") && !kind && !STILL.contains(&selector)
    }) else {
        return at;
    };
    if area.contains(&at) {
        return at;
    }
    cx.simulate_event(gpui::ScrollEvent {
        position: area.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), area.center().y - at.y)),
        ..Default::default()
    });
    settle(cx);
    cx.debug_bounds(selector).expect(selector).center()
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = in_sight(cx, selector);
    cx.simulate_click(at, Default::default());
    settle(cx);
}

/// Choose a name in the list, and see what there is to know about it.
fn look_at(cx: &mut VisualTestContext, name: &'static str) {
    click(cx, name);
    if cx.debug_bounds("data-detail").is_none() {
        click(cx, name);
    }
    assert!(cx.debug_bounds("data-detail").is_some(), "{name}");
}

fn settle_type_picker(cx: &mut VisualTestContext) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    settle(cx);
}

fn pick_port_kind(cx: &mut VisualTestContext, selector: &'static str) {
    click(cx, "data-port-type-select");
    settle_type_picker(cx);
    let menu = cx.debug_bounds("dropdown-menu").unwrap();
    let target = cx.debug_bounds(selector).unwrap().center();
    if !menu.contains(&target) {
        cx.simulate_event(gpui::ScrollEvent {
            position: menu.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), menu.center().y - target.y)),
            ..Default::default()
        });
        settle(cx);
    }
    assert!(menu.contains(&cx.debug_bounds(selector).unwrap().center()));
    click(cx, selector);
    settle_type_picker(cx);
    assert!(cx.debug_bounds(selector).is_none());
}

fn says(cx: &mut VisualTestContext, text: &str) -> bool {
    cx.update(|w, _| crate::ui::spoken(w.debug_a11y_tree_json()).contains(text))
}

fn file_data(cx: &mut VisualTestContext) {
    click(cx, "file-trigger");
    keys(
        cx,
        "home down down down down down down down down down enter",
    );
}

fn chosen(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Option<String> {
    studio.read_with(cx, |s, _| {
        let page = s.data.0.as_ref()?;
        Some(page.chosen.as_ref()?.as_str().to_owned())
    })
}

fn table(csv: &str) -> Value {
    Value::Table(result_export::tests::read_table(csv.as_bytes()))
}

#[gpui::test]
fn data_more_counts_loop_and_log_references(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1200., 850.));
    let OpenedWorkflow::Editable(example) =
        decode(include_bytes!("../samples/start-list.lwflow")).unwrap()
    else {
        panic!("list example must be editable");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::En;
        s.replace_document(Document::Editable(Box::new(Draft::new(example))), "", w, c);
    });
    settle(cx);
    click(cx, "data-tab");
    click(cx, "data-new");
    click(cx, "data-name-more");
    assert!(says(cx, "References in this workflow"));
    assert!(says(cx, "For each item"));
    click(cx, "variable-lens-0");
    assert!(says(cx, "References · All branches · 2/2"));
    assert!(says(cx, "#1 · Split text"));
    assert!(says(cx, "#2 · For each item: uses it"));
    keys(cx, "escape");
    click(cx, "variable-lens-1");
    assert!(says(cx, "References · All branches · 1/1"));
    assert!(says(cx, "#3 · Log message: uses it"));
    assert!(cx.debug_bounds("binding-use-0").is_none());
    keys(cx, "escape");
    assert!(says(cx, "Log message"));
    assert!(!says(cx, "No matching references."));
}

#[gpui::test]
fn manage_data_reveals_the_new_declaration_after_a_filter(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    click(cx, "data-tab");
    let before = named(&studio, cx);
    click(cx, "data-find");
    cx.simulate_input("Orders");
    settle(cx);
    click(cx, "data-new");
    assert!(says(cx, "Manage data…"));
    click(cx, "data-name-more");
    cx.simulate_input("Approved");
    settle(cx);
    click(cx, "variable-type-0");
    click(cx, "add-variable");
    assert!(says(cx, "Approved, Yes or no"));
    cx.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        let added = draft
            .document()
            .variables()
            .iter()
            .find(|v| v.name == "Approved")
            .unwrap();
        let page = s.data.0.as_ref().unwrap();
        assert_eq!(page.chosen.as_ref(), Some(&added.id));
        assert!(page.find.read(c).value().is_empty());
        assert!(
            page.items
                .iter()
                .any(|(id, focus)| id == &added.id && focus.is_focused(w))
        );
        assert_eq!(draft.editor().undo_depth(), 1);
        let list = &page.scroll;
        let all = listed(draft);
        let at = all
            .iter()
            .position(|(_, variable)| variable.id == added.id)
            .unwrap();
        let row = list.bounds_for_item(data_list_row(&all, at)).unwrap();
        assert!(row.bottom() + list.offset().y <= list.bounds().bottom());
    });
    keys(cx, "ctrl-z");
    assert_eq!(named(&studio, cx), before);
}

#[gpui::test]
fn closing_manage_data_from_new_value_restores_the_new_value_button(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (640., 480.));
    click(cx, "data-tab");
    click(cx, "data-new");
    click(cx, "data-name-more");
    assert!(studio.read_with(cx, |s, _| s.variables.is_some()));
    keys(cx, "escape");
    assert!(cx.debug_bounds("data-new-line").is_none());
    cx.update(|w, c| {
        let page = studio.read(c).data.0.as_ref().unwrap();
        assert!(page.new.is_rendered(w) && page.new.is_focused(w));
    });
    keys(cx, "enter");
    assert!(cx.debug_bounds("data-new-line").is_some());
}

#[gpui::test]
fn file_data_opens_and_reveals_the_dock_after_check(app: &mut TestAppContext) {
    for focus in [false, true] {
        let (studio, cx) = mount(app, (640., 512.));
        if focus {
            keys(cx, "ctrl-alt-f");
        }
        for already_open in [false, true] {
            keys(cx, "f5");
            assert!(cx.debug_bounds("check-panel").is_some());
            assert_eq!(studio.read_with(cx, |s, _| s.data_open()), already_open);
            file_data(cx);
            assert!(cx.debug_bounds("data-page").is_some());
            cx.update(|w, c| {
                let s = studio.read(c);
                assert_eq!(s.workbench.focus, focus);
                assert!(s.results_have_keys(w, c));
            });
        }
    }
}

#[gpui::test]
fn file_data_reveals_an_invalid_saved_integer_after_entering_focus(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (640., 512.));
    let mut wire: serde_json::Value = serde_json::from_slice(&draft().workflow_bytes()).unwrap();
    wire["variables"][1]["type"] = json!("Integer");
    let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("editable fixture");
    };
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(Draft::new(flow))), "", w, c);
    });
    settle(cx);
    click(cx, "data-tab");
    click(cx, "data-item-note");
    click(cx, "data-saved");
    cx.simulate_input("2 5");
    keys(cx, "ctrl-alt-f");
    assert!(cx.debug_bounds("data-page").is_none());

    file_data(cx);
    assert!(cx.debug_bounds("data-saved").is_some());
    assert!(cx.debug_bounds("data-saved-wrong").is_some());
    studio.read_with(cx, |s, c| {
        assert!(s.workbench.focus);
        let page = s.data.0.as_ref().unwrap();
        assert_eq!(page.saved.as_ref().unwrap().text(c), "2 5");
        let draft = s.document.editable().unwrap();
        assert!(draft.document().saved_value(&id("note")).is_none());
        assert_eq!(draft.editor().undo_depth(), 0);
    });
    keys(cx, "ctrl-a");
    cx.simulate_input("25");
    keys(cx, "enter");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(
            draft.document().saved_value(&id("note")),
            Some(&lensweft_editor::SavedValue::Integer(25))
        );
        assert_eq!(draft.editor().undo_depth(), 1);
    });
}

#[gpui::test]
fn saved_value_marks_pending_edits_until_applied(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    click(cx, "data-tab");
    click(cx, "data-item-note");
    click(cx, "data-saved");
    cx.simulate_input("Draft");
    settle(cx);
    assert!(says(cx, "Unsaved changes."));
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(draft.document().saved_value(&id("note")).is_none());
        assert_eq!(draft.editor().undo_depth(), 0);
    });
    keys(cx, "enter");
    assert!(!says(cx, "Unsaved changes."));
    assert!(says(cx, "Saved values"));
    studio.read_with(cx, |s, _| {
        assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 1)
    });
}

const ORDERS: &str = "Order,Customer,Amount,Due\n\
    A-1,An,1500,2026-12-02\n\
    A-2,Binh ,20,2026-12-31\n\
    A-3,An,47,next week\n";

/// Run the workflow, and give these tables to it as what the run made.
fn run(studio: &Entity<Studio>, cx: &mut VisualTestContext, outputs: Vec<(&str, Value)>) {
    keys(cx, "ctrl-f5");
    for _ in 0..40 {
        if studio.read_with(cx, |s, _| s.last_report().is_some()) {
            break;
        }
        cx.executor().advance_clock(Duration::from_millis(20));
        settle(cx);
    }
    results::tests::give(studio, cx, outputs);
}

#[gpui::test]
fn everything_the_workflow_works_with_is_listed_before_a_run(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    click(cx, "data-tab");
    assert!(cx.debug_bounds("data-page").is_some());
    for words in [
        "Asks for",
        "Gives back",
        "Data",
        "Orders, Table",
        "Note, Text",
    ] {
        assert!(says(cx, words), "{words}");
    }
    assert_eq!(chosen(&studio, cx).as_deref(), Some("note"));
    // What there is to know comes with a press on the name.
    assert!(cx.debug_bounds("data-detail").is_none());
    look_at(cx, "data-item-note");
    assert!(says(cx, "no saved default"));
    assert!(says(cx, "No step uses it."));
    assert!(!says(cx, "required at run time"));
    click(cx, "data-item-orders");
    assert!(says(cx, "Run the workflow to see its columns and rows."));
    assert!(says(cx, "No step fills it."));
    click(cx, "data-item-footer");
    // To the step that fills it.
    click(cx, "data-from-0");
    assert!(cx.debug_bounds("data-page").is_some());
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.selected, Some(id("trim")));
        assert_eq!(draft.editor().undo_depth(), 0);
    });
    // Over to Actions and back again.
    click(cx, "actions-tab");
    assert!(cx.debug_bounds("data-page").is_none());
    click(cx, "data-tab");
    assert!(cx.debug_bounds("data-page").is_some());
    // Escape folds what is open, and then gives the keyboard to the workflow.
    look_at(cx, "data-item-footer");
    keys(cx, "escape");
    assert!(cx.debug_bounds("data-detail").is_none());
    keys(cx, "escape");
    assert!(cx.debug_bounds("data-page").is_some());
    cx.update(|w, c| assert!(studio.read(c).focus.is_focused(w)));
}

#[gpui::test]
fn a_column_says_what_is_in_it(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    run(&studio, cx, vec![("orders", table(ORDERS))]);
    click(cx, "data-tab");
    settle(cx);
    assert_eq!(chosen(&studio, cx).as_deref(), Some("orders"));
    // What each column holds is one press away.
    assert!(cx.debug_bounds("data-column-0").is_none());
    look_at(cx, "data-item-orders");
    assert!(says(cx, "3 rows, 4 columns, from the last run"));
    assert!(says(cx, "Order. Text, All filled in, 3 different"));
    assert!(says(
        cx,
        "Customer. Text, All filled in, 2 different, 1 has an extra space"
    ));
    assert!(says(
        cx,
        "Amount. Number, All filled in, 20 to 1500, Middle value 47"
    ));
    click(cx, "data-column-0");
    keys(cx, "end");
    let column = |s: &Studio, _: &App| s.data.0.as_ref().unwrap().column;
    assert_eq!(studio.read_with(cx, column), Some(3));
    assert!(cx.debug_bounds("data-column-detail").is_some());
    // Escape closes the column first.
    keys(cx, "escape");
    assert_eq!(studio.read_with(cx, column), None);
    // The rows themselves have the width of Results.
    click(cx, "data-rows");
    studio.read_with(cx, |s, c| {
        assert!(s.sheet.results && s.data_open());
        assert_eq!(s.open_rows_text(c)[0], "A-1,An,1500,2026-12-02");
    });
    // A change of the workflow makes the numbers old and keeps them.
    keys(cx, "escape");
    studio.update_in(cx, |s, w, c| {
        s.document.editable_mut().unwrap().selected = Some(id("trim"));
        w.focus(&s.focus, c);
    });
    keys(cx, "delete");
    click(cx, "data-tab");
    assert!(says(cx, "before your last change"));
    // The number in the list looks like that of the last run, so it says it too.
    assert!(cx.debug_bounds("data-from-before").is_some());
}

/// A result that is no table, and what was answered for the run.
#[gpui::test]
fn a_value_is_shown_as_it_is(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    run(&studio, cx, vec![("footer", Value::Text(" done".into()))]);
    let sent = |text: &str| run_results::SentInput::capture(id("note"), "Note", "Text", text);
    studio.update_in(cx, |s, w, c| {
        s.results
            .as_mut()
            .unwrap()
            .give_answers(vec![sent(r"C:\Data\a.csv")]);
        s.bring_data(w, c);
    });
    settle(cx);
    click(cx, "data-item-footer");
    assert!(cx.debug_bounds("data-value").is_some());
    assert!(cx.debug_bounds("data-tabs").is_none());
    assert!(says(cx, "·done"));
    click(cx, "data-item-note");
    let answer = |s: &Studio, _: &App| s.data_last_value(&id("note"));
    assert_eq!(studio.read_with(cx, answer).unwrap(), r"C:\Data\a.csv");
    studio.update(cx, |s, _| {
        s.results.as_mut().unwrap().give_answers(vec![sent("")])
    });
    assert_eq!(studio.read_with(cx, answer).unwrap(), "An empty text");
    studio.update(cx, |s, c| {
        s.results
            .as_mut()
            .unwrap()
            .give_answers(vec![sent(r#"{"access_token":"CANARY918"}"#)]);
        c.notify();
    });
    settle(cx);
    assert!(!studio.read_with(cx, answer).unwrap().contains("CANARY918"));
    assert!(!says(cx, "CANARY918"));
    // The run did not keep a table that it never made.
    click(cx, "data-item-late");
    assert!(says(cx, "The last run did not keep what was in it."));
}

/// The language changes behind the page, and what is typed stays.
#[gpui::test]
fn the_page_follows_the_language(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    run(&studio, cx, vec![("orders", table(ORDERS))]);
    click(cx, "data-tab");
    click(cx, "data-find");
    cx.simulate_input("ord");
    studio.update(cx, |s, c| {
        s.locale = Locale::Vi;
        c.notify();
    });
    settle(cx);
    assert!(says(cx, "Tìm dữ liệu") && !says(cx, "Find data"));
    cx.simulate_input("ers");
    settle(cx);
    let find = |s: &Studio, c: &App| {
        let page = s.data.0.as_ref().unwrap();
        page.find.read(c).value().to_owned()
    };
    assert_eq!(studio.read_with(cx, find), "orders");
    click(cx, "data-new");
    assert!(says(cx, "Quản lý dữ liệu…"));
}

/// Only the first columns are listed and counted, and the arrows stay in sight.
#[gpui::test]
fn a_wide_table_lists_its_first_columns(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1000., 430.));
    let wide = |count: usize| {
        let line = |n: usize| {
            (0..count)
                .map(|at| (at * n).to_string())
                .collect::<Vec<_>>()
        };
        table(&format!("{}\n{}\n", line(1).join(","), line(2).join(",")))
    };
    run(&studio, cx, vec![("orders", wide(COLUMNS + 20))]);
    click(cx, "data-tab");
    settle(cx);
    look_at(cx, "data-item-orders");
    assert!(says(cx, "1 row, 120 columns, from the last run"));
    // A few of them, and then all that are listed.
    assert!(cx.debug_bounds("data-column-8").is_none());
    let more = studio.read_with(cx, |s, _| s.data.0.as_ref().unwrap().more_columns.clone());
    cx.update(|w, c| w.focus(&more, c));
    keys(cx, "enter");
    assert!(says(
        cx,
        "The first 100 of 120 columns. The rows have all of them."
    ));
    let done = |s: &Studio, _: &App| s.data.0.as_ref().unwrap().look.done;
    assert_eq!(studio.read_with(cx, done), COLUMNS);
    let first = studio.read_with(cx, |s, _| s.data.0.as_ref().unwrap().columns[0].clone());
    cx.update(|w, c| w.focus(&first, c));
    keys(cx, "enter end");
    settle(cx);
    settle(cx);
    let main = cx.debug_bounds("data-list").unwrap();
    let last = cx.debug_bounds("data-column-99").unwrap();
    assert!(last.top() >= main.top() && last.bottom() <= main.bottom() + px(1.));
    keys(cx, "home");
    let first = cx.debug_bounds("data-column-0").unwrap();
    assert!(first.top() >= main.top() && first.bottom() <= main.bottom());
    // Another choice drops the counting of the one before.
    let stop = |s: &Studio, _: &App| s.data.0.as_ref().unwrap().look.stop.control();
    let before = studio.read_with(cx, stop);
    assert!(before.check().is_ok());
    studio.update_in(cx, |s, w, c| s.show_detail(false, w, c));
    settle(cx);
    click(cx, "data-item-footer");
    assert!(before.check().is_err());
}

/// The first of two steps fills a table that the second one goes on with.
#[gpui::test]
fn a_table_that_a_later_step_used_says_what_is_kept(app: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let names: Vec<_> = (0..35).map(|at| format!("c{at}")).collect();
    let path = folder.path().join("wide.csv");
    let line = vec!["7"; 35].join(",");
    std::fs::write(
        &path,
        format!("{}\n{}", names.join(","), format!("{line}\n").repeat(30)),
    )
    .unwrap();
    let wire = json!({
        "schema_version": 1, "workflow_id": "wide", "name": "Wide", "revision": 0,
        "variables": [
            {"id":"wide","name":"Wide","type":"DataTable","scope":"local"},
            {"id":"again","name":"Again","type":"DataTable","scope":"local"},
            {"id":"line","name":"Line","type":"Text","scope":"local"}
        ],
        "resources": [], "subflows": [], "layout": {"positions": {}},
        "body": [
            {"kind":"action","id":"read","action":"csv.read","version":1,
                "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":path}}},
                "outputs":{"table":"wide"}},
            {"kind":"for_each","id":"rows","items":"wide","item":"line","body":[
                {"kind":"action","id":"log","action":"system.log","version":1,
                    "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":"a"}}},
                    "outputs":{}},
                {"kind":"action","id":"reread","action":"csv.read","version":1,
                    "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":path}}},
                    "outputs":{"table":"again"}}]}
        ]
    });
    let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("an editable workflow")
    };
    let (studio, cx) = mount(app, (1440., 900.));
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(Draft::new(flow))), "", w, c);
        w.focus(&s.focus, c);
    });
    settle(cx);
    keys(cx, "ctrl-f5");
    // Allow the file, and then run. A press at once answers nothing.
    for _ in 0..2 {
        cx.executor().advance_clock(Duration::from_secs(1));
        keys(cx, "enter");
    }
    for _ in 0..200 {
        // The runner reads the file on a thread of its own.
        std::thread::sleep(Duration::from_millis(10));
        if studio.read_with(cx, |s, _| s.last_report().is_some()) {
            break;
        }
        cx.executor().advance_clock(Duration::from_millis(20));
        settle(cx);
    }
    click(cx, "data-tab");
    look_at(cx, "data-item-wide");
    assert!(says(cx, "30 rows, 35 columns, from the last run"));
    // The names of its columns are there, though nothing can be counted from
    // a part of the rows. That the others are missing is said below them.
    assert!(cx.debug_bounds("data-column-0").is_some());
    assert!(says(cx, "The run kept the first 20 of 35 columns."));
    assert!(!says(cx, "The rows have all of them."));
    // Thirty rounds made this table thirty times. The run kept the last one.
    assert!(says(cx, "Again, 30 rows, last round"));
    click(cx, "data-item-again");
    assert!(says(
        cx,
        "30 rows, 35 columns, from the last run, the last round of its loop only"
    ));
    // It is still one round of that run when the loop is gone.
    studio.update(cx, |s, c| {
        let draft = s.document.editable_mut().unwrap();
        draft.selected = Some(Id::new("rows").unwrap());
        let target = draft.action_target().unwrap();
        draft.delete_action(&target).unwrap();
        c.notify();
    });
    settle(cx);
    assert!(says(
        cx,
        "30 rows, 35 columns, from the last run, the last round of its loop only, before your last change"
    ));
}

/// What no step works with steps back into a closed group at the end. A search
/// finds it there, and a new value is never hidden.
#[gpui::test]
fn what_no_step_uses_waits_in_a_closed_group(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    let wire = json!({
        "schema_version": 1, "workflow_id": "spare", "name": "Spare", "revision": 0,
        "variables": [
            {"id":"spare","name":"Spare","type":"Text","scope":"local"},
            {"id":"kept","name":"Kept","type":"Text","scope":"local"},
            {"id":"empty","name":"Empty","type":"DataTable","scope":"local"}
        ],
        "resources": [], "subflows": [], "layout": {"positions": {}},
        "body": [{"kind":"action","id":"trim","action":"text.trim","version":1,
            "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":" done "}}},
            "outputs":{"text":"kept"}}]
    });
    let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("an editable workflow")
    };
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(Draft::new(flow))), "", w, c);
    });
    settle(cx);
    click(cx, "data-tab");
    assert_eq!(chosen(&studio, cx).as_deref(), Some("kept"));
    assert!(cx.debug_bounds("data-item-spare").is_none());
    assert!(says(cx, "Not used, 2"));
    // The arrow keys go where one can see.
    keys(cx, "down");
    assert_eq!(chosen(&studio, cx).as_deref(), Some("kept"));
    click(cx, "data-unused");
    assert!(cx.debug_bounds("data-item-spare").is_some());
    click(cx, "data-item-spare");
    assert!(says(cx, "No step uses it."));
    // Closed again, it stays the chosen one.
    click(cx, "data-unused");
    assert!(cx.debug_bounds("data-item-spare").is_none());
    assert_eq!(chosen(&studio, cx).as_deref(), Some("spare"));
    click(cx, "data-find");
    cx.simulate_input("emp");
    settle(cx);
    assert!(cx.debug_bounds("data-item-empty").is_some());
    assert!(cx.debug_bounds("data-unused").is_none());
    keys(cx, "ctrl-a backspace");
    assert!(cx.debug_bounds("data-item-empty").is_none());
    studio.update_in(cx, |s, w, c| s.open_data_of(&id("empty"), w, c));
    settle(cx);
    assert!(cx.debug_bounds("data-item-empty").is_some());
    let focus = studio.read_with(cx, |s, _| s.data.0.as_ref().unwrap().items.clone());
    let (_, focus) = focus.iter().find(|(item, _)| *item == id("empty")).unwrap();
    cx.update(|w, _| assert!(focus.is_focused(w)));
}

#[gpui::test]
fn the_list_is_searched_by_name(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    click(cx, "data-tab");
    click(cx, "data-find");
    cx.simulate_input("foo");
    settle(cx);
    assert!(cx.debug_bounds("data-item-orders").is_none());
    click(cx, "data-item-footer");
    assert_eq!(chosen(&studio, cx).as_deref(), Some("footer"));
    // The list keeps the keyboard, and the search is still on.
    cx.update(|w, c| {
        let page = studio.read(c).data.0.as_ref().unwrap();
        let (_, focus) = page
            .items
            .iter()
            .find(|(item, _)| *item == id("footer"))
            .unwrap();
        assert!(focus.is_focused(w));
    });
    click(cx, "data-find");
    cx.simulate_input("zzz");
    settle(cx);
    assert!(says(cx, "Nothing has this name."));
    assert!(cx.debug_bounds("data-detail").is_none());
    assert!(cx.debug_bounds("data-from-0").is_none());
    for (index, section, add, label) in [
        (0, "data-inputs-section", "data-add-input", "Add input"),
        (1, "data-outputs-section", "data-add-output", "Add output"),
    ] {
        let section = cx.debug_bounds(section).unwrap();
        let action = cx.debug_bounds(add).unwrap();
        assert_eq!(section.intersect(&action), action);
        assert!(says(cx, label));
        let focus = studio.read_with(cx, |s, _| {
            s.data.0.as_ref().unwrap().add_ports[index].clone()
        });
        cx.update(|w, c| w.focus(&focus, c));
        keys(cx, "enter");
        assert!(cx.debug_bounds("data-port-form").is_some());
        keys(cx, "escape");
        assert!(cx.debug_bounds("data-port-form").is_none());
        cx.update(|w, _| assert!(focus.is_focused(w)));
    }
    click(cx, "data-find");
    keys(cx, "ctrl-a backspace");
    assert_eq!(chosen(&studio, cx).as_deref(), Some("footer"));
    assert!(cx.debug_bounds("data-from-0").is_some());
}

#[gpui::test]
fn empty_port_sections_contain_their_actions_in_a_narrow_dock(app: &mut TestAppContext) {
    for (locale, input, output) in [
        (Locale::En, "Add input", "Add output"),
        (Locale::Vi, "Thêm đầu vào", "Thêm đầu ra"),
    ] {
        let (studio, cx) = mount(app, (520., 480.));
        studio.update(cx, |s, c| {
            s.locale = locale;
            c.notify();
        });
        settle(cx);
        click(cx, "data-tab");
        click(cx, "data-find");
        cx.simulate_input("zzz");
        settle(cx);

        let list = cx.debug_bounds("data-list").unwrap();
        let inputs = cx.debug_bounds("data-inputs-section").unwrap();
        let outputs = cx.debug_bounds("data-outputs-section").unwrap();
        let empty = cx.debug_bounds("data-none").unwrap();
        assert!(inputs.bottom() <= outputs.top() && outputs.bottom() <= empty.top());
        for (section, add, label) in [
            (inputs, "data-add-input", input),
            (outputs, "data-add-output", output),
        ] {
            let action = cx.debug_bounds(add).unwrap();
            assert_eq!(list.intersect(&section), section);
            assert_eq!(section.intersect(&action), action);
            assert!(says(cx, label));
        }
    }
}

#[gpui::test]
fn the_page_fits_every_window_and_folds_what_is_open(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (640., 430.));
    run(&studio, cx, vec![("orders", table(ORDERS))]);
    studio.update_in(cx, |s, w, c| s.bring_data(w, c));
    for extent in [
        (1440., 900.),
        (1000., 700.),
        (700., 430.),
        (640., 430.),
        (420., 480.),
    ] {
        cx.simulate_resize(size(px(extent.0), px(extent.1)));
        settle(cx);
        // Where the panel has no room beside the workflow it lies over it.
        studio.update_in(cx, |s, w, c| s.bring_data(w, c));
        settle(cx);
        let page = cx.debug_bounds("data-page").expect("the page");
        assert!(
            page.right() <= px(extent.0) && page.bottom() <= px(extent.1),
            "{extent:?}"
        );
        let list = cx.debug_bounds("data-list").unwrap();
        assert!(list.right() <= page.right() + px(1.), "{extent:?}");
        assert!(list.size.width > px(150.), "{extent:?}");
        // What is known of a name has the width of the list in every window.
        look_at(cx, "data-item-orders");
        let detail = cx.debug_bounds("data-detail").unwrap();
        assert!(detail.left() >= list.left() && detail.right() <= list.right());
        assert!(detail.size.width > px(150.), "{extent:?} {detail:?}");
        for part in ["data-column-0", "data-rows"] {
            let part = cx.debug_bounds(part).expect(part);
            assert!(part.left() >= detail.left() && part.right() <= detail.right() + px(1.));
        }
        studio.update_in(cx, |s, w, c| s.show_detail(false, w, c));
        settle(cx);
    }
    look_at(cx, "data-item-orders");
    let [list, detail] = ["data-list", "data-detail"].map(|name| cx.debug_bounds(name).unwrap());
    assert!(detail.left() >= list.left() && detail.right() <= list.right());
    // Held down, the key folds it once.
    let keystroke = gpui::Keystroke::parse("enter").unwrap();
    for repeat in 0..4 {
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: repeat > 0,
            prefer_character_input: false,
        });
        settle(cx);
    }
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    settle(cx);
    assert!(cx.debug_bounds("data-detail").is_none());
    look_at(cx, "data-item-orders");
    keys(cx, "escape");
    assert!(cx.debug_bounds("data-detail").is_none());
    assert!(cx.debug_bounds("data-page").is_some());
}

/// Two ways to read a column that give two numbers leave it a text.
#[test]
fn a_column_is_read_only_as_what_it_is_for_sure() {
    let read = |cells: &str| {
        let csv = format!("one\n{}\n", cells.replace('|', "\n"));
        let Value::Table(table) = table(&csv) else {
            unreachable!()
        };
        facts(&table, 0, Locale::En, &|| false).unwrap()
    };
    assert_eq!(read("1|2|30").reading, Reading::Number);
    assert_eq!(read("1.5|2.25").reading, Reading::Number);
    assert_eq!(
        read("\"1,234\"|\"5,678\"").reading,
        Reading::Text,
        "1234 or 1.234"
    );
    assert_eq!(read("\"1,234.5\"|\"5,678\"").reading, Reading::Number);
    assert_eq!(read("2026-12-02|2026-12-31").reading, Reading::Date);
    assert_eq!(
        read("01/02/2026|03/04/2026").reading,
        Reading::Text,
        "which is the month?"
    );
    assert_eq!(read("31/12/2026|01/02/2026").reading, Reading::Date);
    assert_eq!(read("A-1|A-2").reading, Reading::Text);
    // One and a half, or one thousand five hundred.
    assert_eq!(read("1.500|2.000").reading, Reading::Text);
    assert_eq!(read("950|1.500|12.000").reading, Reading::Text);
    assert_eq!(read("1.250.000|950").reading, Reading::Number);
    // The first amounts are too small for a dot. The later ones count as well.
    let small = (100..200).map(|n| n.to_string()).collect::<Vec<_>>();
    let small = small.join("|");
    let sorted = format!("{small}|1.500|12.000|1.250.000");
    assert_eq!(read(&sorted).reading, Reading::Text);
    assert_eq!(read(&format!("{small}|007")).reading, Reading::Text);
    let one = "|1.500".repeat(8);
    assert_eq!(read(&format!("{small}{one}|n.a.")).reading, Reading::Text);
    assert_eq!(read(&format!("{small}|1.5|2.25")).reading, Reading::Number);
    // Codes and telephone numbers.
    assert_eq!(read("007|008|7").reading, Reading::Text);
    assert_eq!(read("0912345678|0987654321").reading, Reading::Text);
    assert_eq!(read("0|0.5|10").reading, Reading::Number);
    let mostly = (1..=40)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join("|");
    let found = read(&format!("{mostly}|soon"));
    assert_eq!((found.reading, found.unfit), (Reading::Number, 1));
    assert_eq!(found.unfit_cells, [(40, "soon".to_owned())]);
    let nothing = facts(
        &match table("one\n") {
            Value::Table(table) => table,
            _ => unreachable!(),
        },
        0,
        Locale::En,
        &|| false,
    );
    assert_eq!(nothing.unwrap().rows, 0);
}

/// Both lanes of a Try, both ways of an If and a call count.
#[test]
fn the_steps_that_fill_and_use_a_value_are_found_everywhere() {
    let trim = |id: &str, from: &str, to: &str| {
        json!({"kind":"action","id":id,"action":"text.trim","version":1,
            "inputs":{"text":{"kind":"variable","id":from}},"outputs":{"text":to}})
    };
    let wire = json!({
        "schema_version": 1, "workflow_id": "uses", "name": "Uses", "revision": 0,
        "variables": [
            {"id":"in","name":"In","type":"Text","scope":"input"},
            {"id":"yes","name":"Yes","type":"Boolean","scope":"input"},
            {"id":"out","name":"Out","type":"Text","scope":"output"}
        ],
        "resources": [], "layout": {"positions": {}},
        "subflows": [{"id":"sub","name":"Sub","layout":{"positions":{}},
            "variables":[{"id":"given","name":"Given","type":"Text","scope":"input"},
                {"id":"made","name":"Made","type":"Text","scope":"output"}],
            "body":[trim("inside","given","made")]}],
        "body": [
            {"kind":"try","id":"try","version":1,"attempts":1,"wait_seconds":0,
                "body":[trim("a","in","out")],"catch":[trim("b","in","out")]},
            {"kind":"if","id":"if","version":2,"condition":{"kind":"variable","id":"yes"},
                "then":[trim("c","in","out")],"else":[trim("d","in","out")]},
            {"kind":"call","id":"call","version":1,"subflow":"sub",
                "inputs":{"given":{"kind":"variable","id":"in"}},"outputs":{"made":"out"}}
        ]
    });
    let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("an editable workflow")
    };
    let draft = Draft::new(flow);
    let uses = uses(draft.document());
    let ids = |nodes: &[&Node]| {
        let ids = nodes.iter().map(|node| node.id().as_str().to_owned());
        ids.collect::<Vec<_>>()
    };
    assert_eq!(ids(&uses[&id("in")].readers), ["a", "b", "c", "d", "call"]);
    assert_eq!(ids(&uses[&id("out")].writers), ["a", "b", "c", "d", "call"]);
    assert_eq!(ids(&uses[&id("yes")].readers), ["if"]);
}

fn named(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<String> {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let all = draft.document().variables().iter();
        all.map(|one| format!("{} {:?} {:?}", one.name, one.ty, one.scope))
            .collect()
    })
}

#[gpui::test]
fn a_new_value_is_named_in_a_line_of_the_list(app: &mut TestAppContext) {
    for extent in [(1920., 1080.), (1024., 700.), (640., 480.), (420., 480.)] {
        let (studio, cx) = mount(app, extent);
        if extent == (1024., 700.) {
            studio.update(cx, |s, c| {
                s.locale = Locale::Vi;
                c.notify();
            });
            settle(cx);
        }
        click(cx, "data-tab");
        if cx.debug_bounds("data-new").is_none() {
            click(cx, "data-back");
        }
        let before = named(&studio, cx);
        click(cx, "data-new");
        assert!(cx.debug_bounds("data-new-line").is_some(), "{extent:?}");
        let fields = cx.debug_bounds("data-new-fields").unwrap();
        let name = cx.debug_bounds("data-name").unwrap();
        assert_eq!(fields.intersect(&name), name);
        for selector in ["data-name-keep", "data-name-leave", "data-name-more"] {
            let action = cx.debug_bounds(selector).unwrap();
            assert_eq!(fields.intersect(&action), action, "{extent:?}: {selector}");
        }
        assert!(cx.debug_bounds("data-new").is_none());
        // Escape takes the line away and nothing else.
        keys(cx, "escape");
        assert!(
            cx.debug_bounds("data-new-line").is_none()
                && studio.read_with(cx, |s, _| s.data_open())
        );
        click(cx, "data-new");
        // No name, and one that is there: it is said, and the line stays.
        keys(cx, "enter");
        assert!(cx.debug_bounds("data-name-wrong").is_some());
        cx.simulate_input("orders");
        settle(cx);
        assert!(cx.debug_bounds("data-name-wrong").is_none());
        keys(cx, "enter");
        assert!(cx.debug_bounds("data-name-wrong").is_some());
        assert_eq!(named(&studio, cx), before);
        cx.simulate_input(" to pay");
        settle(cx);
        click(cx, "data-name-type-select");
        keys(cx, "home down down down enter");
        click(cx, "data-name-asks");
        click(cx, "data-name-keep");
        assert!(cx.debug_bounds("data-new-line").is_none());
        assert_eq!(
            named(&studio, cx).last().unwrap(),
            "orders to pay Date Input"
        );
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.status_text().as_ref(),
                s.locale.label(Msg::VariableInputAdded)
            );
        });
        let new = chosen(&studio, cx).unwrap();
        let name = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let mut all = draft.document().variables().iter();
            all.find(|one| one.id.as_str() == new).unwrap().name.clone()
        });
        assert_eq!(name, "orders to pay");
        keys(cx, "ctrl-z");
        assert_eq!(named(&studio, cx), before);
    }
}

#[gpui::test]
fn narrow_new_value_keeps_the_form_and_actions_reachable(app: &mut TestAppContext) {
    for extent in [(352., 320.), (640., 320.), (1440., 900.)] {
        for locale in [Locale::En, Locale::Vi] {
            check_new_value_layout(app, extent, locale);
        }
    }
}

fn check_new_value_layout(app: &mut TestAppContext, extent: (f32, f32), locale: Locale) {
    let (studio, cx) = mount(app, extent);
    studio.update(cx, |s, c| {
        s.locale = locale;
        c.notify();
    });
    settle(cx);
    click(cx, "data-tab");
    click(cx, "data-new");

    let fields = cx.debug_bounds("data-new-fields").unwrap();
    let name = cx.debug_bounds("data-name").unwrap();
    assert!(
        name.size.width >= px(120.),
        "{extent:?} {locale:?}: {name:?}"
    );
    assert_eq!(fields.intersect(&name), name);
    let kind = cx.debug_bounds("data-name-type-select").unwrap();
    let ask = cx.debug_bounds("data-name-asks").unwrap();
    assert!(name.bottom() < kind.top() && kind.bottom() < ask.top());
    assert_eq!(fields.intersect(&kind), kind);
    assert_eq!(kind.left(), name.left());
    assert_eq!(kind.right(), name.right());
    if extent.0 < 1000. {
        assert_eq!(name.left() - fields.left(), fields.right() - name.right());
        assert!(name.size.width >= fields.size.width - px(16.));
    }
    for selector in ["data-name-keep", "data-name-leave", "data-name-more"] {
        let bounds = cx.debug_bounds(selector).unwrap();
        assert!(
            ask.bottom() <= bounds.top()
                && name.left() <= bounds.left()
                && bounds.right() <= name.right(),
            "{extent:?} {locale:?}: {selector} {bounds:?} exceeds {name:?}"
        );
    }
    for selector in ["data-name-keep", "data-name-leave"] {
        let action = cx.debug_bounds(selector).unwrap();
        assert_eq!(
            fields.intersect(&action),
            action,
            "{extent:?} {locale:?}: {selector}"
        );
    }
    assert!(says(cx, view::say(locale, "Use as input", "Làm đầu vào")));
    check_name_type_accessibility(cx, locale, false);
    assert!(cx.debug_bounds("data-kind-0").is_none());
    let focus = studio.read_with(cx, |s, c| {
        s.data
            .0
            .as_ref()
            .unwrap()
            .naming
            .as_ref()
            .unwrap()
            .focus_handle(c)
    });
    cx.update(|w, _| assert!(focus.is_rendered(w) && focus.is_focused(w)));
    let typed = view::say(
        locale,
        "Delivery date for international customer orders",
        "Ngày giao hàng cho các đơn hàng quốc tế",
    );
    cx.simulate_input(typed);
    let before = named(&studio, cx);
    keys(cx, "tab");
    let type_focus = cx.update(|w, c| w.focused(c).unwrap());
    assert_ne!(focus, type_focus);
    assert!(cx.debug_bounds("data-name-preview").is_some());
    assert!(says(cx, typed));
    keys(cx, "down");
    let list = cx.debug_bounds("data-name-type-list").unwrap();
    assert_eq!(fields.intersect(&list), list, "{extent:?} {locale:?}");
    check_name_type_accessibility(cx, locale, true);
    let first = cx.debug_bounds("data-kind-0").unwrap();
    assert_eq!(list.intersect(&first), first);
    keys(cx, "end");
    let list = cx.debug_bounds("data-name-type-list").unwrap();
    let last = cx.debug_bounds("data-kind-5").unwrap();
    assert_eq!(list.intersect(&last), last);
    if extent.0 < 1000. {
        let first_visible = cx.debug_bounds("data-kind-2").unwrap();
        assert_eq!(list.top(), first_visible.top());
    }
    check_name_type_active_option(cx, view::type_words(Scalar::List, locale), false);
    keys(cx, "escape");
    assert!(cx.debug_bounds("data-name-type-list").is_none());
    cx.update(|w, _| assert!(type_focus.is_focused(w)));

    keys(cx, "space");
    check_name_type_accessibility(cx, locale, true);
    assert_eq!(named(&studio, cx), before);
    keys(cx, "shift-tab");
    assert!(cx.debug_bounds("data-name-type-list").is_none());
    cx.update(|w, _| assert!(focus.is_focused(w)));

    assert!(cx.debug_bounds("data-name-preview").is_none());
    keys(cx, "end");
    cx.simulate_input(" 2027");

    keys(cx, "tab enter tab");
    assert!(cx.debug_bounds("data-name-type-list").is_none());
    cx.update(|w, _| assert!(!type_focus.is_focused(w)));
    for selector in ["data-name-keep", "data-name-leave", "data-name-more"] {
        keys(cx, "tab");
        let button = cx.debug_bounds(selector).unwrap();
        assert_eq!(
            fields.intersect(&button),
            button,
            "{extent:?} {locale:?}: {selector}"
        );
    }
    for _ in 0..5 {
        keys(cx, "shift-tab");
    }
    cx.update(|w, _| assert!(focus.is_focused(w)));
    let name = cx.debug_bounds("data-name").unwrap();
    assert_eq!(fields.intersect(&name), name);
    assert_eq!(named(&studio, cx), before);
    keys(cx, "enter");
    assert!(cx.debug_bounds("data-new-line").is_none());
    assert_eq!(
        named(&studio, cx).last().unwrap(),
        &format!("{typed} 2027 Text Local")
    );
}

fn check_name_type_accessibility(cx: &mut VisualTestContext, locale: Locale, expanded: bool) {
    let tree: serde_json::Value =
        cx.update(|w, _| serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap());
    let nodes = tree["nodes"].as_object().unwrap();
    let label = view::say(locale, "Type", "Loại");
    let aria = nodes
        .values()
        .map(|node| &node["aria"])
        .find(|aria| aria["role"] == "ComboBox" && aria["label"] == label)
        .expect("Type combobox in the mounted accessibility tree");
    assert_eq!(aria["expanded"], expanded);
    let actions = aria["on_action"].as_array().unwrap();
    assert!(actions.contains(&json!("Expand")) && actions.contains(&json!("Collapse")));
}

fn check_name_type_active_option(cx: &mut VisualTestContext, label: &str, selected: bool) {
    let tree: serde_json::Value =
        cx.update(|w, _| serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap());
    let active = tree["active_descendant_focus"]
        .as_str()
        .expect("active Type option in the mounted accessibility tree");
    let aria = &tree["nodes"][active]["aria"];
    assert_eq!(aria["role"], "ListBoxOption");
    assert_eq!(aria["label"], label);
    assert_eq!(aria["selected"], selected);
}

#[gpui::test]
fn a_click_on_the_blurred_name_reaches_the_visible_prefix(app: &mut TestAppContext) {
    check_blurred_name_clicks(app);
}

fn check_blurred_name_clicks(app: &mut TestAppContext) {
    let name = "Ngày giao hàng cho các đơn hàng quốc tế";
    for prefix in ["", "Ngày "] {
        let (studio, cx) = mount(app, (352., 320.));
        studio.update(cx, |s, c| {
            s.locale = Locale::Vi;
            c.notify();
        });
        settle(cx);
        click(cx, "data-tab");
        if cx.debug_bounds("data-new").is_none() {
            click(cx, "data-back");
        }
        click(cx, "data-new");
        cx.simulate_input(name);
        keys(cx, "end tab");
        let preview = cx.debug_bounds("data-name-preview-text").unwrap();
        let offset = if prefix.is_empty() {
            px(-1.)
        } else {
            cx.update(|w, _| {
                let run = gpui::TextRun {
                    len: name.len(),
                    font: crate::style::interface_font(),
                    color: rgb(0).into(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                w.text_system()
                    .shape_line(name.into(), px(metrics::BODY), &[run], None)
                    .x_for_index(prefix.len())
            })
        };
        assert!(preview.left() + offset < preview.right());
        cx.simulate_click(
            point(preview.left() + offset, preview.center().y),
            Default::default(),
        );
        settle(cx);
        assert!(cx.debug_bounds("data-name-preview").is_none());
        cx.simulate_input("X");
        keys(cx, "enter");
        assert_eq!(
            named(&studio, cx).last().unwrap(),
            &format!("{prefix}X{} Text Local", &name[prefix.len()..]),
            "click after {prefix:?}"
        );
    }
}

#[gpui::test]
fn the_type_picker_dismisses_before_form_actions_and_accepts_a_mouse_choice(
    app: &mut TestAppContext,
) {
    let (studio, cx) = mount(app, (1440., 900.));
    click(cx, "data-tab");
    click(cx, "data-new");
    cx.simulate_input("Number of orders");
    settle(cx);
    let before = named(&studio, cx);
    click(cx, "data-name-type-select");
    let at = cx.debug_bounds("data-name-keep").unwrap().center();
    cx.simulate_event(gpui::MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        click_count: 1,
        ..Default::default()
    });
    settle(cx);
    assert!(cx.debug_bounds("data-name-type-list").is_none());
    cx.simulate_event(gpui::MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        click_count: 1,
        ..Default::default()
    });
    settle(cx);
    assert_eq!(named(&studio, cx), before);
    assert!(cx.debug_bounds("data-new-line").is_some());

    click(cx, "data-name-type-select");
    click(cx, "data-kind-1");
    assert!(cx.debug_bounds("data-name-type-list").is_none());
    assert_eq!(named(&studio, cx), before);
    click(cx, "data-name-keep");
    assert_eq!(
        named(&studio, cx).last().unwrap(),
        "Number of orders Integer Local"
    );
}

#[gpui::test]
fn a_new_data_draft_keeps_its_type_and_text_focus_when_the_dock_reopens(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    click(cx, "data-tab");
    let before = named(&studio, cx);
    click(cx, "data-new");
    let field = cx.update(|w, c| w.focused(c).unwrap());
    cx.simulate_input("Original delivery");
    settle(cx);
    click(cx, "data-name-type-select");
    keys(cx, "home down down down enter");
    click(cx, "data-name-asks");
    click(cx, "data-name-type-select");
    keys(cx, "end ctrl-b");
    assert!(cx.debug_bounds("data-new-line").is_none());
    click(cx, "data-tab");
    assert!(cx.debug_bounds("data-name-type-list").is_none());
    cx.update(|w, _| assert!(field.is_rendered(w) && field.is_focused(w)));
    keys(cx, "tab enter");
    assert!(cx.debug_bounds("data-name-type-list").is_some());
    check_name_type_active_option(cx, "Date", true);
    keys(cx, "escape");
    click(cx, "actions-tab");
    assert!(cx.debug_bounds("data-new-line").is_none());
    cx.simulate_resize(size(px(640.), px(480.)));
    settle(cx);
    click(cx, "data-tab");
    assert!(cx.debug_bounds("data-new-line").is_some());
    assert!(cx.debug_bounds("data-list").is_none());
    cx.update(|w, _| assert!(field.is_rendered(w) && field.is_focused(w)));
    click(cx, "toggle-actions");
    assert!(cx.debug_bounds("data-page").is_none());
    click(cx, "data-tab");
    cx.update(|w, _| assert!(field.is_rendered(w) && field.is_focused(w)));
    assert_eq!(named(&studio, cx), before);
    keys(cx, "end");
    cx.simulate_input(" date");
    settle(cx);
    keys(cx, "enter");
    assert_eq!(
        named(&studio, cx).last().unwrap(),
        "Original delivery date Date Input"
    );
    keys(cx, "ctrl-z");
    assert_eq!(named(&studio, cx), before);
}

#[gpui::test]
fn a_list_is_never_asked_for(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    click(cx, "data-tab");
    click(cx, "data-new");
    cx.simulate_input("Names");
    settle(cx);
    click(cx, "data-name-asks");
    click(cx, "data-name-type-select");
    keys(cx, "end enter");
    click(cx, "data-name-asks");
    click(cx, "data-name-keep");
    assert_eq!(named(&studio, cx).last().unwrap(), "Names List Local");
    studio.read_with(cx, |s, _| {
        assert_eq!(s.status_text().as_ref(), s.locale.label(Msg::VariableAdded));
    });
}

#[gpui::test]
fn another_name_is_written_in_the_title_and_f2_starts_it(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    click(cx, "data-tab");
    click(cx, "data-item-note");
    click(cx, "data-rename");
    cx.simulate_input("Remark");
    settle(cx);
    keys(cx, "enter");
    assert_eq!(named(&studio, cx)[1], "Remark Text Input");
    // The keyboard is back in the list, where F2 does the same.
    keys(cx, "f2");
    cx.simulate_input("Orders");
    settle(cx);
    keys(cx, "enter");
    assert!(cx.debug_bounds("data-name-wrong").is_some());
    keys(cx, "escape");
    assert!(cx.debug_bounds("data-name").is_none());
    assert_eq!(named(&studio, cx)[1], "Remark Text Input");
    // Delete in the field is about its letters, never about a step.
    keys(cx, "f2 delete");
    studio.read_with(cx, |s, _| {
        assert_eq!(s.document.editable().unwrap().document().body().len(), 1);
    });
    // Leaving the field keeps a name that can be, as with a step.
    cx.simulate_input("Memo");
    settle(cx);
    click(cx, "data-item-late");
    assert_eq!(named(&studio, cx)[1], "Memo Text Input");
    assert_eq!(chosen(&studio, cx).as_deref(), Some("late"));
}

#[gpui::test]
fn choosing_by_hand_lights_the_steps_that_give_it(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    click(cx, "data-tab");
    assert!(cx.debug_bounds("flowchart-data-pill").is_none());
    click(cx, "data-item-footer");
    let pill = cx.debug_bounds("flowchart-data-pill").unwrap();
    let card = studio.read_with(cx, |s, _| {
        s.canvas_controls.borrow()["node-trim"].bounds.get()
    });
    assert!(pill.top() < card.top() && pill.right() <= card.right());
    // Nothing gives this one, so the flowchart stays as it is.
    click(cx, "data-item-note");
    assert!(cx.debug_bounds("flowchart-data-pill").is_none());
    studio.read_with(cx, |s, _| {
        assert!(s.lit_data(s.document.editable().unwrap()).is_none());
    });
    click(cx, "data-item-footer");
    click(cx, "toggle-actions");
    assert!(cx.debug_bounds("flowchart-data-pill").is_none());
}

#[path = "data_saved_test.rs"]
mod saved_values;

#[gpui::test]
fn the_width_of_the_left_panel_is_one_for_actions_and_data(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    let snapshot = |s: &Studio, _: &App| {
        let draft = s.document.editable().unwrap();
        (
            draft.workflow_bytes(),
            draft.editor().history_state(),
            draft.selected.clone(),
        )
    };
    let before = studio.read_with(cx, snapshot);
    let canvas = |cx: &mut VisualTestContext| cx.debug_bounds("designer-scroll").unwrap();
    let actions = canvas(cx);
    click(cx, "data-tab");
    assert_eq!(canvas(cx), actions);
    click(cx, "data-item-footer");
    assert!(cx.debug_bounds("data-detail").is_some());

    let grip = cx.debug_bounds("left-splitter").unwrap().center();
    let moved = grip + point(px(60.), px(0.));
    cx.simulate_mouse_down(grip, MouseButton::Left, Default::default());
    cx.simulate_mouse_move(moved, Some(MouseButton::Left), Default::default());
    cx.simulate_mouse_up(moved, MouseButton::Left, Default::default());
    settle(cx);
    let narrower = canvas(cx);
    assert!(narrower.left() > actions.left());
    // What was open and looked for is still there.
    assert_eq!(chosen(&studio, cx).as_deref(), Some("footer"));
    studio.update_in(cx, |s, w, c| {
        let find = s.data.0.as_ref().unwrap().find.focus_handle(c);
        w.focus(&find, c);
    });
    cx.simulate_input("foo");
    settle(cx);
    click(cx, "actions-tab");
    assert_eq!(canvas(cx), narrower);
    click(cx, "data-tab");
    assert!(cx.debug_bounds("data-item-footer").is_some());
    assert!(cx.debug_bounds("data-item-orders").is_none());
    click(cx, "toggle-actions");
    assert!(cx.debug_bounds("data-page").is_none());
    assert!(canvas(cx).left() < actions.left());
    // The button beside the closed panel leads straight back.
    click(cx, "data-tab");
    assert_eq!(chosen(&studio, cx).as_deref(), Some("footer"));
    assert_eq!(canvas(cx), narrower);
    assert!(before == studio.read_with(cx, snapshot));
}

#[gpui::test]
fn escape_cancels_the_live_splitter_without_leaving_the_form(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    let preference = |s: &Studio, _: &App| s.workbench.pref(Side::Left).size;
    let initial = studio.read_with(cx, preference);
    click(cx, "data-tab");
    click(cx, "data-add-input");
    keys(cx, "ctrl-a");
    cx.simulate_input("Original customer request");
    settle(cx);
    let original = cx.debug_bounds("designer-scroll").unwrap();
    let grip = cx.debug_bounds("left-splitter").unwrap().center();
    let moved = grip + point(px(64.), px(0.));
    cx.simulate_mouse_down(grip, MouseButton::Left, Default::default());
    cx.simulate_mouse_move(moved, Some(MouseButton::Left), Default::default());
    settle(cx);
    let live = cx.debug_bounds("designer-scroll").unwrap();
    assert!(live.size.width < original.size.width);
    keys(cx, "escape");
    cx.simulate_mouse_up(moved, MouseButton::Left, Default::default());
    settle(cx);
    assert_eq!(cx.debug_bounds("designer-scroll"), Some(original));
    studio.read_with(cx, |s, _| assert!(s.workbench.drag.is_none()));
    assert_eq!(studio.read_with(cx, preference), initial);
    assert!(cx.debug_bounds("data-port-form").is_some());
    click(cx, "data-port-apply");
    assert_eq!(
        named(&studio, cx).last().unwrap(),
        "Original customer request Text Input"
    );
}

#[gpui::test]
fn dock_keeps_staged_ports_when_the_window_resizes_and_the_tab_closes(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    click(cx, "data-tab");
    for (button, name, scope) in [
        (
            "data-add-input",
            "Original onboarding request for a customer collecting an international shipment",
            Scope::Input,
        ),
        (
            "data-add-output",
            "Validated customer onboarding summary for the international shipping report",
            Scope::Output,
        ),
    ] {
        click(cx, button);
        keys(cx, "ctrl-a");
        cx.simulate_input(name);
        settle(cx);
        if scope == Scope::Input {
            click(cx, "data-port-default-set");
            cx.simulate_input("International");
            settle(cx);
        }
        let field = cx.update(|w, c| w.focused(c).unwrap());
        cx.simulate_resize(size(px(640.), px(480.)));
        settle(cx);
        // There is no room for the panel now. It comes back over the workflow.
        click(cx, "data-tab");
        cx.update(|w, _| assert!(field.is_rendered(w) && field.is_focused(w)));
        let panel = cx.debug_bounds("data-page").unwrap();
        let apply = cx.debug_bounds("data-port-apply").unwrap();
        let name_field = cx.debug_bounds("data-port-name").unwrap();
        assert!(name_field.right() <= panel.right());
        assert!(cx.debug_bounds("data-port-full-name").is_none());
        assert!(says(cx, name));
        assert!(apply.right() <= panel.right() && apply.bottom() <= panel.bottom());
        click(cx, "actions-tab");
        assert!(cx.debug_bounds("data-port-form").is_none());
        click(cx, "data-tab");
        assert!(cx.debug_bounds("data-port-form").is_some());
        click(cx, "toggle-actions");
        assert!(cx.debug_bounds("data-page").is_none());
        click(cx, "data-tab");
        cx.update(|w, _| assert!(field.is_focused(w)));
        let undo = studio.read_with(cx, |s, _| {
            s.document.editable().unwrap().editor().undo_depth()
        });
        click(cx, "data-port-apply");
        let title = cx.debug_bounds("data-title").unwrap();
        let remove = cx.debug_bounds("data-delete-port").unwrap();
        assert!(title.size.height > px(metrics::TITLE_LINE));
        assert!(title.bottom() < remove.top() && remove.right() <= panel.right());
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let last = draft.document().variables().last().unwrap();
            assert_eq!(last.name, name);
            assert_eq!(last.scope, scope);
            if scope == Scope::Input {
                assert_eq!(
                    draft.document().saved_value(&last.id),
                    Some(&lensweft_editor::SavedValue::Text("International".into()))
                );
            }
            assert_eq!(draft.editor().undo_depth(), undo + 1);
        });
        cx.simulate_resize(size(px(1440.), px(900.)));
        settle(cx);
        studio.update_in(cx, |s, w, c| s.bring_data(w, c));
        settle(cx);
        let title = cx.debug_bounds("data-title").unwrap();
        let remove = cx.debug_bounds("data-delete-port").unwrap();
        assert!(title.size.height > px(metrics::TITLE_LINE));
        assert!(title.bottom() < remove.top());
    }
}

#[gpui::test]
fn data_page_port_forms_name_the_value_and_keep_actions_in_the_dock(app: &mut TestAppContext) {
    for (locale, input_name, output_name) in [
        (Locale::En, "Input name", "Output name"),
        (Locale::Vi, "Tên đầu vào", "Tên đầu ra"),
    ] {
        let (studio, cx) = mount(app, (640., 480.));
        studio.update(cx, |s, c| {
            s.locale = locale;
            c.notify();
        });
        settle(cx);
        click(cx, "data-tab");
        for (selector, name) in [
            ("data-add-input", input_name),
            ("data-add-output", output_name),
        ] {
            click(cx, selector);
            let dock = cx.debug_bounds("data-page").unwrap();
            let fields = cx.debug_bounds("data-port-fields").unwrap();
            let label_and_field = cx.debug_bounds("data-port-name").unwrap();
            let heading = cx.debug_bounds("data-port-heading").unwrap();
            assert!(heading.bottom() < label_and_field.top());
            assert_eq!(fields.intersect(&label_and_field), label_and_field);
            assert!(says(cx, name));
            for selector in ["data-port-apply", "data-port-cancel"] {
                let button = cx.debug_bounds(selector).unwrap();
                assert_eq!(dock.intersect(&button), button);
                assert!(button.top() >= fields.bottom());
            }
            keys(cx, "escape");
            assert!(cx.debug_bounds("data-port-form").is_none());
        }
    }
}

#[gpui::test]
fn results_come_by_themselves_and_keep_their_page_when_closed(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    click(cx, "data-tab");
    run(&studio, cx, vec![("orders", table(ORDERS))]);
    assert!(cx.debug_bounds("results-sheet").is_some());
    assert!(cx.debug_bounds("data-page").is_some());
    crate::studio::results::tests::choose_entry(cx, "results-tab-steps");
    click(cx, "results-toggle");
    assert!(cx.debug_bounds("run-summary-step-trim").is_none());
    click(cx, "results-toggle");
    assert!(cx.debug_bounds("run-summary-step-trim").is_some());
}

#[gpui::test]
fn choosing_data_pauses_follow_until_explicitly_resumed(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().selected = Some(id("trim"));
        c.notify();
    });
    settle(cx);
    click(cx, "data-tab");
    assert_eq!(chosen(&studio, cx).as_deref(), Some("footer"));
    click(cx, "data-item-orders");
    click(cx, "actions-tab");
    click(cx, "data-tab");
    studio.update_in(cx, |s, w, c| s.follow_step(&id("trim"), w, c));
    settle(cx);
    assert_eq!(chosen(&studio, cx).as_deref(), Some("orders"));
    let pin = cx.debug_bounds("data-follow").unwrap();
    assert!(
        cx.debug_bounds("data-page")
            .unwrap()
            .contains(&pin.center())
    );
    assert!(says(cx, "Unpin to follow the selected step"));
    studio.update_in(cx, |s, w, c| w.focus(&s.sheet.pins[0], c));
    keys(cx, "space");
    assert_eq!(chosen(&studio, cx).as_deref(), Some("footer"));
    assert!(says(cx, "Keep this selection when changing steps"));
}

#[gpui::test]
fn data_page_adds_typed_ports_with_one_undo_and_unique_output_names(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (640., 430.));
    studio.update_in(cx, |s, _, c| {
        s.locale = Locale::En;
        s.apply_theme(true, c);
    });
    settle(cx);
    click(cx, "data-tab");
    click(cx, "data-add-input");
    assert!(cx.debug_bounds("data-port-form").is_some());
    assert!(says(cx, "Runs can ask for this value when a step uses it."));
    cx.simulate_input("Approved");
    settle(cx);
    pick_port_kind(cx, "data-port-kind-4");
    click(cx, "data-port-apply");
    let input = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let input = draft.document().variables().last().unwrap();
        assert_eq!((input.scope, input.ty), (Scope::Input, Scalar::Boolean));
        assert_eq!(input.name, "Approved");
        assert_eq!(draft.editor().undo_depth(), 1);
        input.id.clone()
    });
    assert!(says(cx, "No run yet."));
    click(cx, "data-saved-no");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(
            draft.document().saved_value(&input),
            Some(&lensweft_editor::SavedValue::Boolean(false))
        );
        assert_eq!(draft.editor().undo_depth(), 2);
    });
    click(cx, "data-add-output");
    click(cx, "data-port-apply");
    click(cx, "data-add-output");
    click(cx, "data-port-apply");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let all = draft.document().variables();
        assert_eq!(all[all.len() - 2].name, "Output");
        assert_eq!(all[all.len() - 1].name, "Output 2");
        assert_eq!(all[all.len() - 1].scope, Scope::Output);
        assert_eq!(draft.editor().undo_depth(), 4);
    });
    keys(cx, "ctrl-z");
    assert_eq!(named(&studio, cx).last().unwrap(), "Output Text Output");
}

#[gpui::test]
fn data_page_remove_defaults_to_cancel_refuses_reads_and_keeps_a_producer(
    app: &mut TestAppContext,
) {
    let (studio, cx) = mount(app, (1440., 900.));
    app_prompt_and_input(&studio, cx);
    let body = studio.read_with(cx, |s, _| {
        s.document.editable().unwrap().document().body().to_vec()
    });
    click(cx, "data-tab");
    click(cx, "data-item-note");
    assert!(cx.debug_bounds("data-by-0").is_some());
    click(cx, "data-delete-port");
    assert!(says(cx, "Remove the references from those steps"));
    assert!(says(cx, "#1"));
    assert!(cx.debug_bounds("prompt-answer-1").is_none());
    keys(cx, "enter");
    assert!(
        named(&studio, cx)
            .iter()
            .any(|entry| entry == "Note Text Input")
    );

    click(cx, "data-item-footer");
    click(cx, "data-delete-port");
    assert!(says(cx, "The value stays in Data"));
    keys(cx, "enter");
    assert!(
        named(&studio, cx)
            .iter()
            .any(|entry| entry == "Footer Text Output")
    );
    click(cx, "data-delete-port");
    crate::ui::prompt::arm_for_test(cx);
    click(cx, "prompt-answer-1");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.document().variables()[0].scope, Scope::Local);
        assert_eq!(draft.document().variables()[0].id, id("footer"));
        assert_eq!(draft.document().body(), body);
        assert_eq!(draft.editor().undo_depth(), 2);
    });
    keys(cx, "ctrl-z");
    assert!(
        named(&studio, cx)
            .iter()
            .any(|entry| entry == "Footer Text Output")
    );
}

fn app_prompt_and_input(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    studio.update_in(cx, |s, _, c| {
        crate::ui::prompt::install(c);
        let draft = s.document.editable_mut().unwrap();
        let document = draft.document();
        let command = lensweft_editor::Command::SetBinding {
            workflow: document.id().clone(),
            revision: document.revision(),
            node_id: id("trim"),
            binding: lensweft_editor::Binding::Field {
                action: "text.trim".into(),
                version: 1,
                change: lensweft_editor::Change::Input {
                    key: "text".into(),
                    value: Some(Input::Variable(id("note"))),
                },
            },
        };
        draft.workflow_draft_mut().dispatch(command).unwrap();
    });
    settle(cx);
}

#[gpui::test]
fn data_page_port_name_history_stays_in_the_open_form(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (640., 430.));
    app_prompt_and_input(&studio, cx);
    click(cx, "data-tab");
    for (button, name) in [
        ("data-add-input", "Incoming"),
        ("data-add-output", "Outgoing"),
    ] {
        click(cx, button);
        keys(cx, "ctrl-z");
        studio.read_with(cx, |s, _| {
            assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 1);
        });
        cx.simulate_input(name);
        settle(cx);
        assert!(says(cx, name));
        keys(cx, "ctrl-z");
        assert!(!says(cx, name));
        keys(cx, "ctrl-shift-z");
        assert!(says(cx, name));
        // Typing continues in the same field after redo.
        cx.simulate_input(" port");
        settle(cx);
        assert!(says(cx, &format!("{name} port")));
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.editor().undo_depth(), 1);
            assert_eq!(draft.document().variables().len(), 4);
        });
        keys(cx, "escape");
    }
}

#[gpui::test]
fn data_page_type_picker_keeps_keyboard_focus_and_cancels_separately(app: &mut TestAppContext) {
    for (extent, locale, label) in [
        ((1440., 900.), Locale::En, "Value type"),
        ((640., 480.), Locale::Vi, "Kiểu giá trị"),
    ] {
        let (studio, cx) = mount(app, extent);
        studio.update_in(cx, |s, _, c| {
            s.locale = locale;
            c.notify();
        });
        settle(cx);
        click(cx, "data-tab");
        click(cx, "data-add-input");
        cx.simulate_input("Delivery reference");
        settle(cx);
        assert!(says(cx, "ComboBox") && says(cx, label));
        assert!(cx.debug_bounds("data-port-default-set").is_some());
        assert!(cx.debug_bounds("data-port-kind-0").is_none());
        keys(cx, "tab");
        let trigger = cx.update(|w, c| w.focused(c).unwrap());
        keys(cx, "down");
        assert!(cx.debug_bounds("data-port-kind-0").is_some());
        assert!(says(cx, "MenuItemRadio"));
        cx.update(|w, _| assert!(w.last_input_was_keyboard()));
        keys(cx, "escape");
        settle_type_picker(cx);
        assert!(cx.debug_bounds("data-port-kind-0").is_none());
        assert!(cx.debug_bounds("data-port-form").is_some());
        cx.update(|w, _| assert!(trigger.is_focused(w)));

        keys(cx, "down");
        for _ in 0..4 {
            keys(cx, "down");
        }
        keys(cx, "enter");
        settle_type_picker(cx);
        assert!(cx.debug_bounds("data-port-kind-4").is_none());
        assert!(cx.debug_bounds("data-port-form").is_some());
        cx.update(|w, _| assert!(trigger.is_focused(w)));
        click(cx, "data-port-apply");
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let input = draft.document().variables().last().unwrap();
            assert_eq!(input.name, "Delivery reference");
            assert_eq!(input.ty, Scalar::Boolean);
            assert_eq!(draft.editor().undo_depth(), 1);
        });
    }
}

#[gpui::test]
fn data_page_input_types_explain_run_prompt_support(app: &mut TestAppContext) {
    let (_, cx) = mount(app, (1440., 900.));
    click(cx, "data-tab");
    click(cx, "data-add-input");
    cx.simulate_input("Payload");
    settle(cx);
    for selector in ["data-port-kind-2", "data-port-kind-3"] {
        pick_port_kind(cx, selector);
        assert!(says(cx, "This type is unavailable in the Run input form."));
        assert!(!says(cx, "Required."));
    }
    click(cx, "data-port-apply");
    assert!(says(cx, "This type is unavailable in the Run input form."));
    assert!(!says(cx, "required at run time"));
}

#[gpui::test]
fn data_page_add_input_saves_explicit_defaults_in_one_undo(app: &mut TestAppContext) {
    use lensweft_editor::{Date, SavedValue};

    let (studio, cx) = mount(app, (640., 430.));
    click(cx, "data-tab");
    for (name, kind, text, value) in [
        ("Unset", "data-port-kind-0", "", None),
        (
            "Blank",
            "data-port-kind-0",
            "",
            Some(SavedValue::Text(String::new())),
        ),
        (
            "Approved",
            "data-port-kind-4",
            "",
            Some(SavedValue::Boolean(false)),
        ),
        (
            "Count",
            "data-port-kind-5",
            "0",
            Some(SavedValue::Integer(0)),
        ),
        (
            "Due",
            "data-port-kind-6",
            "2028-02-29",
            Some(SavedValue::Date(Date::from_wire("2028-02-29").unwrap())),
        ),
    ] {
        click(cx, "data-add-input");
        cx.simulate_input(name);
        settle(cx);
        if kind == "data-port-kind-6" {
            // Date is last and may be below the popup's scroll viewport.
            // The popup opens at the current value; End reveals Date.
            keys(cx, "tab");
            keys(cx, "down");
            settle_type_picker(cx);
            keys(cx, "end");
            assert!(cx.debug_bounds(kind).is_some());
            keys(cx, "enter");
            settle_type_picker(cx);
            assert!(cx.debug_bounds(kind).is_none());
        } else {
            pick_port_kind(cx, kind);
        }
        click(cx, "data-port-default-set");
        if kind == "data-port-kind-6" {
            assert!(cx.debug_bounds("data-date-hint").is_some());
        }
        if value.is_none() {
            click(cx, "data-port-default-set");
            assert!(cx.debug_bounds("data-port-default-value").is_none());
        }
        if kind == "data-port-kind-4" {
            click(cx, "data-port-default-yes");
            click(cx, "data-port-default-no");
        }
        if !text.is_empty() {
            cx.simulate_input(text);
            settle(cx);
        }
        assert!(cx.debug_bounds("data-date-hint").is_none());
        click(cx, "data-port-apply");
        let input = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let input = draft.document().variables().last().unwrap();
            assert_eq!(input.name, name);
            assert_eq!(draft.document().saved_value(&input.id), value.as_ref());
            assert_eq!(draft.editor().undo_depth(), 1);
            input.id.clone()
        });
        keys(cx, "ctrl-z");
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.document().variables().len(), 4);
            assert_eq!(draft.document().saved_value(&input), None);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
        keys(cx, "ctrl-shift-z");
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.document().variables().last().unwrap().id, input);
            assert_eq!(draft.document().saved_value(&input), value.as_ref());
            assert_eq!(draft.editor().undo_depth(), 1);
        });
        keys(cx, "ctrl-z");
    }
}

#[gpui::test]
fn data_page_invalid_input_default_stays_local_and_switching_type_clears_it(
    app: &mut TestAppContext,
) {
    let (studio, cx) = mount(app, (1440., 900.));
    click(cx, "data-tab");
    click(cx, "data-add-input");
    cx.simulate_input("Requested");
    settle(cx);
    pick_port_kind(cx, "data-port-kind-5");
    click(cx, "data-port-default-set");
    click(cx, "data-port-apply");
    assert!(says(cx, "Enter a whole number, like 25."));
    // Kit filters letters at input. A syntactically numeric draft can
    // still be invalid for the workflow's signed whole number.
    let overflow = "9223372036854775808";
    cx.simulate_input(overflow);
    settle(cx);
    assert!(says(cx, overflow));
    keys(cx, "ctrl-z");
    assert!(!says(cx, overflow));
    keys(cx, "ctrl-shift-z");
    assert!(says(cx, overflow));
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.document().variables().len(), 4);
        assert_eq!(draft.editor().undo_depth(), 0);
    });
    click(cx, "data-port-apply");
    assert!(says(cx, overflow));
    assert!(says(cx, "Enter a whole number, like 25."));
    pick_port_kind(cx, "data-port-kind-3");
    assert!(cx.debug_bounds("data-port-default-value").is_none());
    click(cx, "data-port-apply");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let input = draft.document().variables().last().unwrap();
        assert_eq!(input.ty, Scalar::Record);
        assert_eq!(draft.document().saved_value(&input.id), None);
        assert_eq!(draft.editor().undo_depth(), 1);
    });
}

#[gpui::test]
fn data_page_delete_only_filtered_input_returns_focus_to_search(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (420., 480.));
    studio.update_in(cx, |_, _, c| crate::ui::prompt::install(c));
    click(cx, "data-tab");
    click(cx, "data-find");
    cx.simulate_input("Note");
    settle(cx);
    look_at(cx, "data-item-note");
    let delete = studio.read_with(cx, |s, _| s.data.0.as_ref().unwrap().delete_port.clone());
    cx.update(|w, c| w.focus(&delete, c));
    keys(cx, "enter");
    crate::ui::prompt::arm_for_test(cx);
    click(cx, "prompt-answer-1");
    assert!(cx.debug_bounds("data-find").is_some());
    assert!(cx.debug_bounds("data-item-footer").is_none());
    assert_eq!(chosen(&studio, cx), None);
    cx.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.document().variables().len(), 3);
        let page = s.data.0.as_ref().unwrap();
        assert!(page.find.focus_handle(c).is_focused(w));
    });
    keys(cx, "ctrl-a backspace");
    assert!(cx.debug_bounds("data-item-footer").is_some());
}

#[gpui::test]
fn data_page_stale_remove_requires_a_fresh_confirmation(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    studio.update_in(cx, |_, _, c| crate::ui::prompt::install(c));
    click(cx, "data-tab");
    click(cx, "data-item-note");
    click(cx, "data-delete-port");
    assert!(says(cx, "No step uses it."));
    studio.update_in(cx, |s, _, c| {
        let draft = s.document.editable_mut().unwrap();
        let document = draft.document();
        let command = lensweft_editor::Command::RenameVariable {
            workflow: document.id().clone(),
            revision: document.revision(),
            variable: id("note"),
            name: "Review note".into(),
        };
        draft.workflow_draft_mut().dispatch(command).unwrap();
        c.notify();
    });
    settle(cx);
    crate::ui::prompt::arm_for_test(cx);
    click(cx, "prompt-answer-1");
    assert!(says(cx, "The draft changed while the dialog was open."));
    assert!(
        named(&studio, cx)
            .iter()
            .any(|entry| entry == "Review note Text Input")
    );
    click(cx, "data-delete-port");
    assert!(says(cx, "Delete input “Review note”?"));
    crate::ui::prompt::arm_for_test(cx);
    click(cx, "prompt-answer-1");
    assert!(
        !named(&studio, cx)
            .iter()
            .any(|entry| entry == "Review note Text Input")
    );
    keys(cx, "ctrl-z");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.document().variables()[1].id, id("note"));
        assert_eq!(draft.document().variables()[1].name, "Review note");
        assert_eq!(draft.editor().undo_depth(), 1);
    });
}

#[path = "data_page_frame.rs"]
mod frame;

#[gpui::test]
fn data_page_drop_checks_the_saved_step_and_commits_once(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let mut renderer = crate::ui::form_controls::field::gallery::renderer(app);
    let (studio, cx) = mount(app, (1440., 900.));
    #[cfg(target_os = "linux")]
    if let Some(head) = &mut renderer {
        head.simulate_window_scale_factor_change(cx.update(|w, _| w.window_handle()), 1.);
    }

    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().selected = Some(id("trim"));
        c.notify();
    });
    settle(cx);
    click(cx, "data-tab");
    let snapshot = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            (draft.workflow_bytes(), draft.editor().undo_depth())
        })
    };
    let original = snapshot(cx);
    frame::capture_data(&studio, "drag", cx);
    assert_eq!(snapshot(cx), original);
    let target = start_note_drag(cx);
    assert_eq!(snapshot(cx), original);
    cx.simulate_mouse_up(target, MouseButton::Left, Default::default());
    settle(cx);
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), original.1 + 1);
        let Some(Node::Action {
            action: Action::Catalog(step),
            ..
        }) = draft.selected_node()
        else {
            panic!("saved step")
        };
        assert_eq!(
            step.bindings().inputs.get("text"),
            Some(&Input::Variable(id("note")))
        );
    });
    keys(cx, "ctrl-z");
    // Undo restores the document while the revision advances to fence stale edits.
    let (bytes, depth) = snapshot(cx);
    let mut restored: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let initial: serde_json::Value = serde_json::from_slice(&original.0).unwrap();
    assert_eq!(depth, original.1);
    assert_eq!(restored["revision"], 2);
    restored["revision"] = initial["revision"].clone();
    assert_eq!(restored, initial);
}

#[gpui::test]
fn data_page_virtual_scroll_keeps_the_last_input_reachable(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let mut renderer = crate::ui::form_controls::field::gallery::renderer(app);
    let (studio, cx) = mount(app, (1440., 900.));
    #[cfg(target_os = "linux")]
    if let Some(head) = &mut renderer {
        head.simulate_window_scale_factor_change(cx.update(|w, _| w.window_handle()), 1.);
    }

    for count in [0, 60, 1000] {
        let variables: Vec<_> = (0..count)
            .map(|i| {
                json!({
                    "id":format!("v{i}"), "name":format!("Mã đơn hàng từ chi nhánh Đà Nẵng {i}"),
                    "type":"Text","scope":"input"
                })
            })
            .collect();
        let wire = json!({
            "schema_version":1,"workflow_id":"inputs","name":"Orders","revision":0,
            "variables":variables,"resources":[],"subflows":[],"layout":{"positions":{}},"body":[]
        });
        let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("editable sample")
        };
        studio.update_in(cx, |s, w, c| {
            s.close_data();
            s.replace_document(Document::Editable(Box::new(Draft::new(flow))), "", w, c);
        });
        settle(cx);
        click(cx, "data-tab");
        if count == 0 {
            frame::capture_data(&studio, "empty", cx);
            continue;
        }
        let list = studio.read_with(cx, |s, _| s.data.0.as_ref().unwrap().long_list.clone());
        assert!(list.item_count() >= count);
        let last: &'static str = format!("data-item-v{}", count - 1).leak();
        assert!(cx.debug_bounds("data-item-v0").is_some());
        assert!(cx.debug_bounds(last).is_none());
        if count == 60 {
            frame::capture_data(&studio, "sixty", cx);
        }
        if let Some(dir) = std::env::var_os("LENSWEFT_DATA_TIMING")
            .or_else(|| std::env::var_os("LENSWEFT_DATA_GALLERY"))
        {
            let mut times = vec![];
            for _ in 0..40 {
                let started = std::time::Instant::now();
                list.scroll_by(px(34.));
                cx.update(|w, c| {
                    w.refresh();
                    w.draw(c).clear(c);
                });
                times.push(started.elapsed().as_micros());
            }
            times.sort();
            std::fs::write(
                std::path::PathBuf::from(dir).join(format!("scroll-{count}.txt")),
                format!("p95 {} us, mounted GPUI, 40 frames\n{times:?}", times[37]),
            )
            .unwrap();
        }
        studio.update_in(cx, |s, w, c| {
            s.choose_data(&id(&format!("v{}", count - 1)), w, c)
        });
        settle(cx);
        assert!(
            cx.debug_bounds(last).is_some(),
            "{count}, {:?}, {:?}",
            list.logical_scroll_top(),
            list.viewport_bounds()
        );
        assert!(cx.debug_bounds("data-item-v0").is_none());
    }
}

fn start_note_drag(cx: &mut VisualTestContext) -> Point<Pixels> {
    let start = in_sight(cx, "data-item-note");
    cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
    cx.simulate_mouse_move(
        start + point(px(16.), px(0.)),
        MouseButton::Left,
        Default::default(),
    );
    settle(cx);
    let target = cx.debug_bounds("data-drop-0").unwrap().center();
    cx.simulate_mouse_move(target, MouseButton::Left, Default::default());
    settle(cx);
    target
}

#[gpui::test]
fn data_secret_cells_never_become_samples(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    run(
        &studio,
        cx,
        vec![(
            "orders",
            table(
                "Password,Mật khẩu,City,Info\ncanary-Z198,private-V561,Paris,access_token=CANARY918\n",
            ),
        )],
    );
    click(cx, "data-tab");
    look_at(cx, "data-item-orders");
    let cells = studio.read_with(cx, |s, _| {
        s.first_data_row(&id("orders"), 4)
            .into_iter()
            .map(|sample| sample.value.unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(cells, ["Hidden", "Hidden", "Paris", "Hidden"]);
    click(cx, "data-explore");
    assert!(!says(cx, "CANARY918"));
    assert!(!says(cx, "canary-Z198") && !says(cx, "private-V561"));
    click(cx, "data-facts");
    assert!(says(cx, "Hidden"));
    assert!(!says(cx, "CANARY918"));
    assert!(!says(cx, "canary-Z198") && !says(cx, "private-V561"));
}

#[gpui::test]
fn data_lost_worker_marks_retained_result(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    run(&studio, cx, vec![("footer", Value::Text("Old".into()))]);
    studio.update(cx, |s, c| {
        s.run_left = Some(s.run_ended().unwrap() + Duration::from_secs(1));
        c.notify();
    });
    click(cx, "data-tab");
    look_at(cx, "data-item-footer");
    assert!(says(cx, "outcome unknown"));
}

#[gpui::test]
fn data_large_text_preview_is_bounded(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    run(
        &studio,
        cx,
        vec![("footer", Value::Text("x".repeat(5_000_000)))],
    );
    let start = std::time::Instant::now();
    let len = studio.read_with(cx, |s, _| s.data_last_value(&id("footer")).unwrap().len());
    eprintln!("5 MB preview {:?}, {len} bytes", start.elapsed());
    assert!(len < 4096);
}

#[gpui::test]
fn data_grid_retains_all_rows(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    let count = 100_000;
    run(
        &studio,
        cx,
        vec![("orders", table(&format!("Code\n{}", "A\n".repeat(count))))],
    );
    click(cx, "data-tab");
    look_at(cx, "data-item-orders");
    let start = std::time::Instant::now();
    click(cx, "data-explore");
    eprintln!("100k mounted grid {:?}", start.elapsed());
    assert_eq!(
        studio.read_with(cx, |s, c| s
            .variables
            .as_ref()
            .unwrap()
            .overview
            .as_ref()
            .unwrap()
            .rows
            .as_ref()
            .unwrap()
            .visible_count(c)),
        count
    );
}

#[gpui::test]
fn data_enter_inspects_without_edit(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().selected = Some(id("trim"));
        c.notify();
    });
    settle(cx);
    click(cx, "data-tab");
    studio.update_in(cx, |s, w, c| s.focus_data_item(&id("note"), w, c));
    settle(cx);
    keys(cx, "enter");
    assert_eq!(
        studio.read_with(cx, |s, _| s
            .document
            .editable()
            .unwrap()
            .editor()
            .undo_depth()),
        0
    );
    assert!(cx.debug_bounds("data-detail").is_some());
    keys(cx, "ctrl-enter");
    assert!(cx.debug_bounds("data-use").is_some());
    assert!(says(cx, "MenuItem"));
    keys(cx, "enter");
    assert_eq!(
        studio.read_with(cx, |s, _| s
            .document
            .editable()
            .unwrap()
            .editor()
            .undo_depth()),
        1
    );
}

#[gpui::test]
fn json_preview_hides_credentials_in_the_panel_and_overview(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.));
    let json = lensweft_editor::workflow::JsonValue::parse(
        r#"{"items":[{"access_token":"CANARY028","city":"Paris"}]}"#,
    )
    .unwrap();
    run(&studio, cx, vec![("footer", Value::Json(json))]);
    click(cx, "data-tab");
    look_at(cx, "data-item-footer");
    let shown = studio.read_with(cx, |s, _| s.data_last_value(&id("footer")).unwrap());
    assert!(shown.contains("Paris") && !shown.contains("CANARY028"));
    assert!(says(cx, "Hidden"));
    click(cx, "data-explore");
    assert!(says(cx, "Paris") && !says(cx, "CANARY028"));
}

#[test]
fn data_file_caption_checks_the_path_before_shortening_the_name() {
    let file = format!("C:/{}orders.csv", "folder/".repeat(40));
    assert_eq!(view::file_caption(&file, Locale::En), "orders.csv");
    assert_eq!(
        view::file_caption("password=secret/orders.csv", Locale::En),
        "Hidden"
    );
}
