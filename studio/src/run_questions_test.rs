use super::*;
use crate::studio::{Document, Draft};
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use lensweft_runtime::runtime_v1::Terminal;
use serde_json::json;

/// It asks for a day, for yes or no and for a text, and uses all three.
fn wire(name: &str) -> Vec<u8> {
    let text = |value: &str| json!({"kind":"literal","value":{"type":"Text","value":value}});
    let from = |id: &str| json!({"kind":"variable","id":id});
    let wire = json!({
        "schema_version": 1, "workflow_id": name, "name": name, "revision": 0,
        "variables": [
            {"id":"due","name":"Keep orders due before","type":"Date","scope":"input"},
            {"id":"contract","name":"Only customers with a contract?","type":"Boolean","scope":"input"},
            {"id":"footer","name":"Text under the table","type":"Text","scope":"input"},
            {"id":"later","name":"Two weeks later","type":"Date","scope":"output"},
            {"id":"clean","name":"Clean text","type":"Text","scope":"output"}
        ],
        "resources": [], "subflows": [], "layout": {"positions": {}},
        "body": [
            {"id":"add","kind":"action","action":"date.add","version":1,
             "inputs":{"value":from("due"),
                       "amount":{"kind":"literal","value":{"type":"Integer","value":14}},
                       "unit":text("day")},
             "outputs":{"date":"later"}},
            {"id":"trim","kind":"action","action":"text.trim","version":1,
             "inputs":{"text":from("footer")},"outputs":{"text":"clean"}},
            {"id":"if","kind":"if","version":2,"condition":from("contract"),"then":[],"else":[]}
        ]
    });
    serde_json::to_vec(&wire).unwrap()
}

/// It reads one file that it names itself, and asks for nothing else.
fn file_wire(path: &str) -> Vec<u8> {
    let wire = json!({
        "schema_version": 1, "workflow_id": "file", "name": "file", "revision": 0,
        "variables": [{"id":"rows","name":"Rows","type":"DataTable","scope":"output"}],
        "resources": [], "subflows": [], "layout": {"positions": {}},
        "body": [{"id":"read","kind":"action","action":"csv.read","version":1,
            "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":path}}},
            "outputs":{"table":"rows"}}]
    });
    serde_json::to_vec(&wire).unwrap()
}

fn show(studio: &Entity<Studio>, cx: &mut VisualTestContext, name: &str) {
    open(studio, cx, &wire(name));
}

fn open(studio: &Entity<Studio>, cx: &mut VisualTestContext, wire: &[u8]) {
    let OpenedWorkflow::Editable(flow) = decode(wire).unwrap() else {
        panic!("an editable workflow");
    };
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(Draft::new(flow))), "", w, c);
        w.activate_window();
        w.focus(&s.focus, c);
    });
    settle(cx);
}

fn mount(app: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(Studio::new);
    cx.simulate_resize(size(px(1440.), px(900.)));
    show(&studio, cx, "orders");
    (studio, cx)
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        cx.run_until_parked();
        // What waits for the next frame runs before that frame is drawn.
        cx.update(|w, c| {
            w.refresh();
            w.simulate_next_frame(c);
            w.draw(c).clear(c);
        });
    }
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    settle(cx);
}

/// The key is down for long, and then goes up.
fn hold(cx: &mut VisualTestContext, key: &'static str) {
    let keystroke = gpui::Keystroke::parse(key).unwrap();
    for repeat in 0..6 {
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: repeat > 0,
            prefer_character_input: false,
        });
        settle(cx);
    }
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    settle(cx);
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    if selector == "runtime-v1-submit" || selector.starts_with("run-file-") {
        read_first(cx);
    }
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector}"));
    cx.simulate_click(at.center(), Modifiers::default());
    settle(cx);
}

fn answers(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<String> {
    studio.read_with(cx, |s, c| {
        let inputs = &s.in_memory.as_ref().expect("the questions").inputs;
        let answer = |input: &RunInput| input.field.read(c).value().to_owned();
        inputs.iter().map(answer).collect()
    })
}

/// The run ends, and the workbench is back.
fn finish(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Terminal {
    for _ in 0..60 {
        settle(cx);
        if studio.read_with(cx, |s, _| s.in_memory.is_none()) {
            break;
        }
    }
    studio.read_with(cx, |s, _| s.last_report().expect("a report").terminal)
}

#[gpui::test]
fn every_kind_of_question_has_its_own_control_and_nothing_runs_unanswered(
    app: &mut TestAppContext,
) {
    let (studio, cx) = mount(app);
    let before = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    keys(cx, "ctrl-f5");
    assert!(cx.debug_bounds("runtime-v1-dialog").is_some());
    // Nobody has answered: no answer looks chosen.
    assert_eq!(answers(&studio, cx), ["", "", ""]);

    // A first press on Run says what is missing, at the question itself.
    click(cx, "runtime-v1-submit");
    assert!(cx.debug_bounds("runtime-v1-error-due").is_some());
    assert!(cx.debug_bounds("runtime-v1-error-contract").is_some());
    // An empty text is an answer.
    assert!(cx.debug_bounds("runtime-v1-error-footer").is_none());
    cx.update(|w, c| {
        let panel = studio.read(c).in_memory.as_ref().unwrap();
        assert!(panel.active.is_none());
        assert!(panel.inputs[0].first_focus(c).is_focused(w));
    });

    click(cx, "run-calendar-0");
    assert!(cx.debug_bounds("run-month").is_some());
    click(cx, "run-month-later");
    click(cx, "run-month-earlier");
    click(cx, "run-day-15");
    assert!(cx.debug_bounds("run-month").is_none());
    let day = answers(&studio, cx).swap_remove(0);
    let today = crate::today::today().unwrap().to_string();
    assert_eq!(day, format!("{}-15", &today[..7]));
    click(cx, "run-today-0");
    click(cx, "run-answer-yes-1");
    assert_eq!(answers(&studio, cx), [today.as_str(), "true", ""]);
    click(cx, "run-answer-no-1");
    assert_eq!(answers(&studio, cx)[1], "false");
    assert!(cx.debug_bounds("runtime-v1-error-due").is_none());
    assert!(cx.debug_bounds("runtime-v1-error-contract").is_none());

    click(cx, "runtime-v1-submit");
    assert_eq!(finish(&studio, cx), Terminal::Succeeded);
    let after = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    assert_eq!(after, before);
}

#[gpui::test]
fn the_keyboard_answers_every_question(app: &mut TestAppContext) {
    let (studio, cx) = mount(app);
    keys(cx, "ctrl-f5");
    // The date field, Today, the calendar.
    keys(cx, "tab tab enter");
    let on = |s: &Studio, _: &App| s.in_memory.as_ref().unwrap().calendar.as_ref().unwrap().day;
    let first = studio.read_with(cx, on);
    keys(cx, "right down left up");
    assert_eq!(studio.read_with(cx, on), first);
    keys(cx, "home left");
    let before = studio.read_with(cx, on);
    assert_eq!(before, first.first_of_month().yesterday().unwrap());
    keys(cx, "pagedown end");
    assert_eq!(studio.read_with(cx, on), first.last_of_month());
    // Escape closes the month and leaves the questions and the answer alone.
    keys(cx, "escape");
    assert!(cx.debug_bounds("run-month").is_none());
    assert!(cx.debug_bounds("runtime-v1-dialog").is_some());
    assert_eq!(answers(&studio, cx)[0], "");
    keys(cx, "enter home enter");
    assert_eq!(answers(&studio, cx)[0], first.first_of_month().to_string());
    assert!(cx.debug_bounds("run-month").is_none());
    // Yes, No, the text, Run.
    keys(cx, "tab tab space tab");
    cx.simulate_input(" Thanks ");
    settle(cx);
    assert_eq!(answers(&studio, cx)[1..], ["false", " Thanks "]);
    keys(cx, "tab");
    cx.update(|w, c| {
        let panel = studio.read(c).in_memory.as_ref().unwrap();
        assert!(panel.launch.is_focused(w));
    });
    // Cancel, Close, and round to the first question.
    keys(cx, "tab tab tab");
    cx.update(|w, c| {
        let panel = studio.read(c).in_memory.as_ref().unwrap();
        assert!(panel.inputs[0].first_focus(c).is_focused(w));
    });
    keys(cx, "shift-f5");
    assert!(studio.read_with(cx, |s, _| s.in_memory.as_ref().unwrap().active.is_none()));
    keys(cx, "ctrl-f5");
    assert_eq!(finish(&studio, cx), Terminal::Succeeded);
}

#[gpui::test]
fn the_last_answers_come_back_for_the_same_workflow_only(app: &mut TestAppContext) {
    let (studio, cx) = mount(app);
    let given = ["2026-12-31", "true", "Thanks"];
    keys(cx, "ctrl-f5");
    studio.update_in(cx, |s, w, c| {
        for (at, answer) in given.iter().enumerate() {
            s.answer(at, answer, w, c);
        }
    });
    // Closing without a run keeps nothing.
    keys(cx, "escape");
    assert!(studio.read_with(cx, |s, _| s.in_memory.is_none()));
    keys(cx, "ctrl-f5");
    assert_eq!(answers(&studio, cx), ["", "", ""]);
    studio.update_in(cx, |s, w, c| {
        for (at, answer) in given.iter().enumerate() {
            s.answer(at, answer, w, c);
        }
    });
    read_first(cx);
    keys(cx, "ctrl-f5");
    assert_eq!(finish(&studio, cx), Terminal::Succeeded);
    // The key that ends a run cannot start the next one, and one that is held
    // down comes again within a second.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    settle(cx);
    keys(cx, "ctrl-f5");
    assert_eq!(answers(&studio, cx), given);
    // The next letter replaces an answer that is only offered.
    cx.simulate_input("2027-01-05");
    settle(cx);
    assert_eq!(answers(&studio, cx)[0], "2027-01-05");
    cx.simulate_accessibility_activation();
    settle(cx);
    let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
    assert!(tree.contains("Run orders"), "the dialog has its name");
    keys(cx, "escape");
    // Another workflow with the same questions starts empty.
    show(&studio, cx, "bills");
    keys(cx, "ctrl-f5");
    assert_eq!(answers(&studio, cx), ["", "", ""]);
}

#[gpui::test]
fn the_workbench_behind_the_questions_takes_no_press_and_no_key(app: &mut TestAppContext) {
    let (studio, cx) = mount(app);
    keys(cx, "ctrl-f5");
    let snapshot = |s: &Studio, _: &App| {
        let draft = s.document.editable().unwrap();
        let history = draft.editor().history_state();
        (draft.workflow_bytes(), history, draft.selected.clone())
    };
    let before = studio.read_with(cx, snapshot);
    for at in [(30., 190.), (1300., 300.), (690., 850.)] {
        cx.simulate_click(point(px(at.0), px(at.1)), Modifiers::default());
        settle(cx);
        assert!(cx.debug_bounds("runtime-v1-dialog").is_some());
    }
    keys(cx, "ctrl-n ctrl-z ctrl-s delete");
    assert_eq!(studio.read_with(cx, snapshot), before);
    assert!(studio.read_with(cx, |s, _| s.in_memory.is_some()));
    // The dialog has the one Run that works. The one on the bar waits.
    click(cx, "runtime-v1-run");
    assert!(studio.read_with(cx, |s, _| s.in_memory.as_ref().unwrap().active.is_none()));
    assert!(cx.debug_bounds("runtime-v1-error-due").is_none());
    // The keyboard is still in the dialog, and Escape still closes it.
    cx.update(|w, c| {
        let panel = studio.read(c).in_memory.as_ref().unwrap();
        assert!(panel.inputs[0].first_focus(c).is_focused(w));
    });
    keys(cx, "escape");
    assert!(studio.read_with(cx, |s, _| s.in_memory.is_none()));
}

#[gpui::test]
fn the_day_under_the_keyboard_is_in_sight_in_a_low_window(app: &mut TestAppContext) {
    let (studio, cx) = mount(app);
    // Every window has room for the dialog and its Run.
    keys(cx, "ctrl-f5");
    for (width, height) in [(1440., 900.), (640., 430.), (420., 320.), (352., 260.)] {
        cx.simulate_resize(size(px(width), px(height)));
        settle(cx);
        let bar = cx.debug_bounds("studio-document-titlebar").unwrap();
        let dialog = cx.debug_bounds("runtime-v1-dialog").unwrap();
        let run = cx.debug_bounds("runtime-v1-submit").unwrap();
        let at = format!("{width}x{height} {dialog:?}");
        assert!(
            dialog.top() >= bar.bottom() && dialog.bottom() <= px(height),
            "{at}"
        );
        assert!(
            dialog.left() >= px(0.) && dialog.right() <= px(width),
            "{at}"
        );
        assert!(dialog.contains(&run.origin) && dialog.contains(&run.bottom_right()));
    }
    keys(cx, "escape");
    cx.simulate_resize(size(px(640.), px(430.)));
    settle(cx);
    keys(cx, "ctrl-f5");
    keys(cx, "tab tab enter");
    keys(cx, "end");
    let in_sight = |studio: &Entity<Studio>, cx: &mut VisualTestContext| {
        let on = studio.read_with(cx, |s, _| {
            let panel = s.in_memory.as_ref().unwrap();
            panel.calendar.as_ref().unwrap().day.day()
        });
        let day = cx.debug_bounds(format!("run-day-{on}").leak()).unwrap();
        let view = cx.debug_bounds("runtime-v1-setup-aperture").unwrap();
        assert!(view.contains(&day.center()), "{day:?} in {view:?}");
    };
    in_sight(&studio, cx);
    // The keys bring the month back after the wheel has moved it away.
    studio.update_in(cx, |s, _, c| {
        let scroll = &s.in_memory.as_ref().unwrap().setup_scroll;
        scroll.set_offset(point(px(0.), px(0.)));
        c.notify();
    });
    keys(cx, "left");
    in_sight(&studio, cx);
}

#[gpui::test]
fn a_key_that_is_held_answers_once_and_never_runs(app: &mut TestAppContext) {
    let (studio, cx) = mount(app);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("orders.csv");
    std::fs::write(&path, "Order,Paid\n1,yes\n").unwrap();
    open(&studio, cx, &file_wire(path.to_str().unwrap()));
    // One long press on Run asks. It neither allows the file nor runs.
    for key in ["enter", "space"] {
        cx.update(|w, c| w.focus(&studio.read(c).runtime_run_trigger.clone(), c));
        hold(cx, key);
        studio.read_with(cx, |s, _| {
            let panel = s.in_memory.as_ref().expect("the question");
            assert!(panel.active.is_none() && !panel.files.all_chosen());
        });
        // One long press on the file allows it and does not run.
        read_first(cx);
        hold(cx, key);
        studio.read_with(cx, |s, _| {
            let panel = s.in_memory.as_ref().expect("the question");
            assert!(panel.active.is_none() && panel.files.all_chosen());
        });
        // One long press on Cancel closes and does not ask again.
        cx.update(|w, c| {
            let back = studio.read(c).in_memory.as_ref().unwrap().back.clone();
            w.focus(&back, c);
        });
        hold(cx, key);
        assert!(studio.read_with(cx, |s, _| s.in_memory.is_none()));
    }

    show(&studio, cx, "orders");
    keys(cx, "ctrl-f5");
    studio.update_in(cx, |s, w, c| s.answer(0, "2026-12-15", w, c));
    settle(cx);
    // Run with an answer missing goes to it and does not give it.
    read_first(cx);
    cx.update(|w, c| {
        let launch = studio.read(c).in_memory.as_ref().unwrap().launch.clone();
        w.focus(&launch, c);
    });
    hold(cx, "enter");
    assert_eq!(answers(&studio, cx), ["2026-12-15", "", ""]);
    cx.update(|w, c| {
        let panel = studio.read(c).in_memory.as_ref().unwrap();
        assert!(panel.inputs[1].first_focus(c).is_focused(w));
    });
    // A day is taken once, and the month stays closed.
    click(cx, "run-calendar-0");
    keys(cx, "right");
    hold(cx, "enter");
    assert_eq!(answers(&studio, cx)[0], "2026-12-16");
    assert!(cx.debug_bounds("run-month").is_none());
}

#[gpui::test]
fn the_month_follows_its_field_and_stops_at_the_last_year(app: &mut TestAppContext) {
    let (studio, cx) = mount(app);
    let on = |s: &Studio, _: &App| s.in_memory.as_ref().unwrap().calendar.as_ref().unwrap().day;
    let type_day = |studio: &Entity<Studio>, cx: &mut VisualTestContext, day: &str| {
        cx.update(|w, c| {
            let panel = studio.read(c).in_memory.as_ref().unwrap();
            let field = panel.inputs[0].field.focus_handle(c);
            w.focus(&field, c);
        });
        keys(cx, "ctrl-a");
        cx.simulate_input(day);
        settle(cx);
    };
    keys(cx, "ctrl-f5");
    click(cx, "run-calendar-0");
    type_day(&studio, cx, "2027-03-01");
    assert_eq!(studio.read_with(cx, on).to_string(), "2027-03-01");
    // Only what a run takes as a date moves the month.
    for no_day in ["0000-03-05", "20270405", "2027-02-29"] {
        type_day(&studio, cx, no_day);
        assert_eq!(studio.read_with(cx, on).to_string(), "2027-03-01");
    }
    // There is no month before the first or after the last.
    type_day(&studio, cx, "9999-12-30");
    assert!(cx.debug_bounds("run-month-later").is_none());
    assert!(cx.debug_bounds("run-month-earlier").is_some());
    cx.update(|w, c| {
        let days = studio.read(c).in_memory.as_ref().unwrap();
        let days = days.calendar.as_ref().unwrap().focus[1].clone();
        w.focus(&days, c);
    });
    keys(cx, "right right pagedown down");
    assert_eq!(studio.read_with(cx, on).to_string(), "9999-12-31");
    type_day(&studio, cx, "0001-01-02");
    assert!(cx.debug_bounds("run-month-earlier").is_none());
}

#[test]
fn a_month_has_its_name_in_both_languages() {
    let day: Day = "2026-12-24".parse().unwrap();
    assert_eq!(month_words(day, Locale::En), "December 2026");
    assert_eq!(month_words(day, Locale::Vi), "Tháng 12 năm 2026");
}

/// The second of two quick presses on Run lands on "Use this file" or on Run in
/// the dialog, and nobody has read yet what it asks.
#[gpui::test]
fn a_quick_second_press_answers_nothing(app: &mut TestAppContext) {
    let (studio, cx) = mount(app);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("orders.csv");
    std::fs::write(&path, "Order,Paid\n1,yes\n").unwrap();
    open(&studio, cx, &file_wire(path.to_str().unwrap()));
    cx.update(|w, c| w.focus(&studio.read(c).runtime_run_trigger.clone(), c));
    let chosen = |s: &Studio, _: &App| {
        let panel = s.in_memory.as_ref().expect("the question");
        (panel.active.is_none(), panel.files.all_chosen())
    };
    hold(cx, "enter");
    hold(cx, "enter");
    assert_eq!(studio.read_with(cx, chosen), (true, false));
    read_first(cx);
    hold(cx, "enter");
    assert_eq!(studio.read_with(cx, chosen), (true, true));
}
