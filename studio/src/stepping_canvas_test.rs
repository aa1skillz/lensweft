//! What stands on the flowchart while a run waits, and the steps before which
//! it always stops. The files are synthetic.
use super::*;

const ORDERS: &str = "id,shop,amount\n1,North,10\n2,South,20\n3,East,30\n4,West,40\n";
const INVOICES: &str = "id,shop,amount\n1,North,10\n2,South,21\n4,West,40\n";

fn table(id: &str, name: &str, scope: &str) -> Json {
    json!({"id":id,"name":name,"type":"DataTable","scope":scope})
}

fn read(id: &str, file: &std::path::Path, to: &str) -> Json {
    json!({"id":id,"kind":"action","action":"csv.read","version":1,
        "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":file}}},
        "outputs":{"table":to}})
}

fn compare() -> Json {
    let column = |table: &str, at: usize, name: &str| {
        json!({"table_id":table,"provider_id":"session_2",
            "schema_id":format!("schema_session_2_{table}"),
            "schema_revision":format!("revision_session_2_{table}"),
            "column_id":format!("column_session_2_{at:016x}:{name}")})
    };
    let text = json!({"kind":"text","ignore_case":false});
    let rule =
        |spaces: bool| json!({"left":text.clone(),"right":text.clone(),"ignore_spaces":spaces});
    let options = json!({
        "pairs":[{"left":column("l", 1, "id"),"right":column("r", 4, "id"),"compare":rule(true)}],
        "values":[{"left":column("l", 3, "amount"),"right":column("r", 6, "amount"),
            "compare":rule(false),"label":"amount",
            "left_name":"amount (Orders)","right_name":"amount (Invoices)"}],
        "rows":"different",
        "status":{"name":"Difference","only_left":"Only in Orders",
            "only_right":"Only in Invoices","same":"Same"}});
    json!({"id":"compare","kind":"action","action":"data.join","version":3,
        "inputs":{"left":from("l"),"right":from("r"),
            "options":{"kind":"literal","value":{"type":"JSON","value":options}}},
        "outputs":{"table":"o"}})
}

/// Two files, a comparison of them, and one more step.
fn two_tables(folder: &std::path::Path) -> Vec<u8> {
    let [orders, invoices] = [("orders.csv", ORDERS), ("invoices.csv", INVOICES)].map(|it| {
        let file = folder.join(it.0);
        std::fs::write(&file, it.1).unwrap();
        file
    });
    let wire = json!({
        "schema_version":1,"workflow_id":"two","name":"Two","revision":0,
        "variables":[table("l", "Orders", "local"), table("r", "Invoices", "local"),
            table("o", "Differences", "output"),
            {"id":"one","name":"API token","type":"Text","scope":"local"},
            {"id":"two","name":"Two","type":"Text","scope":"output"}],
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "body":[read("left", &orders, "l"), read("right", &invoices, "r"), compare(),
            trim("key", said("Text", json!(" do-not-show ")), "one"),
            trim("uses", from("one"), "two")]
    });
    serde_json::to_vec(&wire).unwrap()
}

/// The user agrees to both files of the workflow, and the run waits.
fn step_with_files(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    press(cx, "f10");
    cx.executor().allow_parking();
    for (at, row) in ["run-file-0", "run-file-1"].into_iter().enumerate() {
        questions::read_first(cx);
        assert!(cx.debug_bounds(row).is_some(), "{row}");
        studio.update_in(cx, |s, w, c| {
            let panel = s.in_memory.as_ref().unwrap();
            let mut controls = panel.files.controls();
            let (_, control) = controls.find(|(row, _)| *row == at).unwrap();
            w.focus(&control, c);
        });
        settle(cx);
        press(cx, "enter");
        until(studio, cx, "the file", |s| {
            s.in_memory.as_ref().unwrap().files.names().len() == at + 1
        });
    }
    questions::read_first(cx);
    click(cx, "runtime-v1-submit");
    waits_for(studio, cx, "left");
}

/// The end of the way to the new place.
fn arrive(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(200));
    settle(cx);
}

fn there(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

#[gpui::test]
fn an_idle_held_canvas_does_not_request_another_frame(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.), quiet());
    press(cx, "f10");
    waits_for(&studio, cx, "first");
    arrive(cx);
    studio.read_with(cx, |s, _| {
        assert!(s.navigation.held.get().is_some());
        assert!(s.scroll.max_offset().x >= px(1.));
    });
    assert!(!there(cx, "sideways-track"));
    let callbacks = cx.update(|w, c| {
        w.draw(c).clear(c);
        w.simulate_next_frame(c)
    });
    assert_eq!(callbacks, 0);
}

#[gpui::test]
fn the_step_that_waits_stays_at_one_place_of_the_window(app: &mut TestAppContext) {
    let (studio, cx) = mount(
        app,
        (1440., 900.),
        serde_json::to_vec(&with_tail()).unwrap(),
    );
    cx.update(|_, c| c.set_reduce_motion(false));
    let offset = studio.read_with(cx, |s, _| s.scroll.offset());
    press(cx, "f10");
    waits_for(&studio, cx, "first");
    arrive(cx);
    let at = cx.debug_bounds("flowchart-next-first").unwrap();
    for (step, card) in [
        ("split", "flowchart-next-split"),
        ("every", "flowchart-next-every"),
        ("each", "flowchart-next-each"),
        ("each", "flowchart-next-each"),
        ("gate", "flowchart-next-gate"),
        ("yes", "flowchart-next-yes"),
        ("tail-0", "flowchart-next-tail-0"),
        ("tail-1", "flowchart-next-tail-1"),
    ] {
        let before = studio.read_with(cx, |s, _| stops(s));
        press(cx, "f10");
        until(&studio, cx, step, |s| stops(s) == before + 1);
        assert_eq!(
            studio.read_with(cx, |s, _| waits(s).map(str::to_owned)),
            Some(step.to_owned())
        );
        arrive(cx);
        let now = cx.debug_bounds(card).expect(card);
        assert!(
            (now.origin.y - at.origin.y).abs() < px(2.),
            "{step} {now:?} {at:?}"
        );
        assert!(
            (now.origin.x - at.origin.x).abs() < px(2.),
            "{step} {now:?} {at:?}"
        );
    }
    // The user looks round: everything goes along, and the next step is back.
    look_away(&studio, cx);
    let away = cx.debug_bounds("flowchart-next-tail-1");
    assert!(away.is_none_or(|away| away.origin.y < at.origin.y - px(400.)));
    press(cx, "f10");
    waits_for(&studio, cx, "tail-2");
    arrive(cx);
    let now = cx.debug_bounds("flowchart-next-tail-2").unwrap();
    assert!((now.origin.y - at.origin.y).abs() < px(2.));
    press(cx, "shift-f5");
    assert_eq!(ends(&studio, cx), Terminal::Stopped);
    // The flowchart lies as it did before the run.
    assert_eq!(studio.read_with(cx, |s, _| s.scroll.offset()), offset);
    assert!(studio.read_with(cx, |s, _| s.navigation.held.get().is_none()));
}

#[gpui::test]
fn reduced_motion_brings_the_step_to_its_place_at_once(app: &mut TestAppContext) {
    for still in [true, false] {
        let (studio, cx) = mount(app, (1440., 900.), quiet());
        cx.update(|_, c| c.set_reduce_motion(still));
        let pose = |s: &Studio, _: &App| s.navigation.held.get().unwrap();
        cx.simulate_keystrokes("f10");
        let start = Instant::now();
        while studio.read_with(cx, |s, _| waits(s).is_none()) {
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(2));
            cx.executor().advance_clock(Duration::from_millis(16));
            cx.run_until_parked();
        }
        cx.update(|w, c| w.draw(c).clear(c));
        let first = studio.read_with(cx, pose);
        arrive(cx);
        assert_eq!(studio.read_with(cx, pose) == first, still);
        press(cx, "shift-f5");
        ends(&studio, cx);
    }
}

#[gpui::test]
fn tables_stand_above_the_step_that_takes_them_and_not_in_the_panel(app: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app, (1440., 900.), two_tables(folder.path()));
    step_with_files(&studio, cx);
    press(cx, "f10");
    waits_for(&studio, cx, "right");
    // Orders do not go into this step, so the panel has them.
    assert!(!there(cx, "stop-table-l") && there(cx, "run-step-value-l"));
    press(cx, "f10");
    waits_for(&studio, cx, "compare");
    arrive(cx);
    let [left, right, card] = ["stop-table-l", "stop-table-r", "flowchart-next-compare"]
        .map(|it| cx.debug_bounds(it).expect(it));
    assert!(left.right() < right.left(), "the left table is at the left");
    assert!(left.bottom() < card.top() && right.bottom() < card.top());
    assert!(!there(cx, "run-step-value-l") && !there(cx, "run-step-value-r"));
    // Id and amount are compared, so they come before the shop.
    studio.read_with(cx, |s, _| {
        let stepping = active(s).unwrap().stepping.as_ref().unwrap();
        let row = stepping.rows.iter().find(|row| row.id.as_str() == "l");
        let Seen::Table { names, first, .. } = &row.unwrap().seen else {
            panic!("a table");
        };
        let draft = s.document.editable().unwrap();
        let used =
            super::super::canvas::used_columns(draft.node(&Id::new("compare").unwrap()).unwrap());
        let narrow = super::super::canvas::fitting(names, first, &used, 130.);
        let narrow: Vec<_> = narrow.iter().map(|(at, used, _)| (*at, *used)).collect();
        assert_eq!(narrow, [(0, true), (2, true)]);
    });

    // All rows, and back with Escape to where the keyboard was.
    click(cx, "stop-rows-l");
    assert!(there(cx, "stop-whole"));
    assert!(says(cx, "West"), "the fourth row is not on the line");
    press(cx, "escape");
    assert!(!there(cx, "stop-whole"));
    assert_eq!(
        studio.read_with(cx, |s, _| waits(s).map(str::to_owned)),
        Some("compare".into()),
        "Escape closed the table and did not stop the run"
    );

    // No room for tables: the panel has them.
    cx.simulate_resize(size(px(700.), px(460.)));
    settle(cx);
    assert!(!there(cx, "stop-table-l") && there(cx, "run-step-value-l"));
    cx.simulate_resize(size(px(1440.), px(900.)));
    settle(cx);
    assert!(there(cx, "stop-table-l"));

    press(cx, "f10");
    waits_for(&studio, cx, "key");
    assert!(!there(cx, "stop-table-l") && there(cx, "run-step-value-l"));
    // A secret is never shown, and not how long it is.
    press(cx, "f10");
    waits_for(&studio, cx, "uses");
    assert!(there(cx, "stop-value-one"));
    assert!(says(cx, "API token. Hidden"));
    assert!(!says(cx, "do-not-show"));
    press(cx, "f10");
    assert_eq!(ends(&studio, cx), Terminal::Succeeded);
}

#[gpui::test]
fn a_run_stops_at_the_marks_and_goes_on_to_the_next(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.), quiet());
    choose(&studio, cx, "each");
    let bytes = |s: &Studio, _: &App| s.document.editable().unwrap().workflow_bytes();
    let before = studio.read_with(cx, bytes);
    press(cx, "f9");
    let marks = |s: &Studio| s.stop_marks(s.document.editable().unwrap()).len();
    assert_eq!(studio.read_with(cx, |s, _| marks(s)), 1);
    assert_eq!(studio.read_with(cx, bytes), before, "a mark is no edit");
    press(cx, "ctrl-f5");
    waits_for(&studio, cx, "each");
    assert!(says(cx, "item 1 of 2"));
    // F5 goes on to the mark in the next round.
    press(cx, "f5");
    until(&studio, cx, "the second round", |s| stops(s) == 2);
    assert!(says(cx, "item 2 of 2"));
    // The value on the line says what it was in the round before.
    assert!(says(cx, "Before: x"));
    // The mark can go while the run waits. Then nothing stops it any more.
    press(cx, "f9");
    assert_eq!(studio.read_with(cx, |s, _| marks(s)), 0);
    click(cx, "run-go-on");
    assert_eq!(ends(&studio, cx), Terminal::Succeeded);
    // Without a mark a run does not wait at all.
    press(cx, "ctrl-f5");
    assert_eq!(ends(&studio, cx), Terminal::Succeeded);
}

#[gpui::test]
fn the_dot_the_menu_and_the_key_set_the_same_mark(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.), quiet());
    let marked = |studio: &Entity<Studio>, cx: &mut VisualTestContext| {
        let id = Id::new("first").unwrap();
        studio.read_with(cx, |s, _| s.document.editable().unwrap().stops_before(&id))
    };
    click(cx, "flowchart-stop-first");
    assert!(marked(&studio, cx));
    assert!(says(cx, "A run stops here"));
    choose(&studio, cx, "first");
    studio.update_in(cx, |s, w, c| {
        assert!(!s.can_mark(true) && s.can_mark(false));
        s.execute(Cmd::NoStopBefore, w, c);
    });
    settle(cx);
    assert!(!marked(&studio, cx));
    // In a field F9 is for the text.
    press(cx, "f9");
    assert!(marked(&studio, cx));
    // The same dot in Steps.
    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().view = View::Steps;
        c.notify();
    });
    settle(cx);
    click(cx, "flowchart-stop-first");
    assert!(!marked(&studio, cx));
}

#[gpui::test]
fn the_mark_of_a_deleted_step_comes_back_with_it_and_goes_to_no_other(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, (1440., 900.), quiet());
    let yes = Id::new("yes").unwrap();
    choose(&studio, cx, "yes");
    press(cx, "f9");
    studio.update(cx, |s, _| {
        let draft = s.document.editable_mut().unwrap();
        let target = draft.action_target().unwrap();
        draft.delete_action(&target).unwrap();
        assert!(draft.node(&yes).is_none());
        assert!(s.stop_marks(s.document.editable().unwrap()).is_empty());
        let draft = s.document.editable_mut().unwrap();
        draft.undo().unwrap();
        assert!(draft.node(&yes).is_some() && draft.stops_before(&yes));
        // An id with a mark is given to no new step.
        let revision = draft.document().revision();
        let id = draft.fresh_authored_id("read", revision);
        draft.marks.insert(id.clone());
        assert!(draft.fresh_authored_id("read", revision) != id);
    });
}

#[gpui::test]
fn marks_are_kept_for_the_file_on_this_computer(app: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let store = folder.path().join("store");
    std::fs::create_dir(&store).unwrap();
    let [one, two] = ["one.lwflow", "two.lwflow"].map(|name| {
        let file = folder.path().join(name);
        std::fs::write(&file, quiet()).unwrap();
        file
    });
    let (studio, cx) = mount(app, (1440., 900.), quiet());
    let first = Id::new("first").unwrap();
    let open = |cx: &mut VisualTestContext, file: &std::path::Path| {
        let file = file.to_path_buf();
        studio.update_in(cx, |s, w, c| s.load_fixture(file, w, c));
        settle(cx);
        studio.read_with(cx, |s, _| {
            s.document.editable().unwrap().stops_before(&first)
        })
    };
    // As when the app starts: the disk answers after the file is open.
    let start = |cx: &mut VisualTestContext| {
        studio.update(cx, |s, c| {
            s.marks_kept = Default::default();
            s.load_marks(store.clone(), c);
        });
    };
    start(cx);
    assert!(!open(cx, &one));
    choose(&studio, cx, "first");
    press(cx, "f9");
    assert!(!open(cx, &two), "the other file has the same step");
    assert!(open(cx, &one));
    let kept = std::fs::read_to_string(store.join("stop-marks.json")).unwrap();
    assert!(
        kept.contains("one.lwflow") && !kept.contains("Trim"),
        "{kept}"
    );
    assert_eq!(
        std::fs::read(&one).unwrap(),
        quiet(),
        "the workflow has no mark"
    );
    start(cx);
    assert!(open(cx, &one));
    // Taken away, and gone the next time as well.
    choose(&studio, cx, "first");
    press(cx, "f9");
    start(cx);
    assert!(!open(cx, &one));
}

#[gpui::test]
fn a_step_that_asks_a_website_says_so_before_it_runs(app: &mut TestAppContext) {
    let ask = |id: &str| {
        json!({"id":id,"kind":"action","action":"http.request","version":2,
            "inputs":{"host":said("Text", json!("shop.example")),"path":said("Text", json!("/one"))},
            "outputs":{"text":"text"}})
    };
    let text = json!({"id":"text","name":"Text","type":"Text","scope":"local"});
    let wire = json!({
        "schema_version":1,"workflow_id":"asks","name":"Asks","revision":0,
        "variables":[{"id":"one","name":"One","type":"Text","scope":"local"}, text.clone()],
        "resources":[],"layout":{"positions":{}},
        "subflows":[{"id":"inside","name":"Inside","layout":{"positions":{}},"variables":[
                {"id":"inner","name":"Inner","type":"Text","scope":"local"}],
            "body":[{"id":"deep","kind":"action","action":"http.request","version":2,
                "inputs":{"host":said("Text", json!("shop.example")),
                    "path":said("Text", json!("/two"))},
                "outputs":{"text":"inner"}}]}],
        "body":[trim("first", said("Text", json!(" a ")), "one"), ask("ask"),
            {"id":"call","kind":"call","version":1,"subflow":"inside","inputs":{},"outputs":{}}]
    });
    let (studio, cx) = mount(app, (1440., 900.), serde_json::to_vec(&wire).unwrap());
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let says = |step: &str, locale| {
            let node = draft.node(&Id::new(step).unwrap()).unwrap();
            super::super::canvas::effect(draft, node, locale)
        };
        assert_eq!(says("first", Locale::En), None);
        assert_eq!(
            says("ask", Locale::En).as_deref(),
            Some("Asks shop.example")
        );
        assert_eq!(says("ask", Locale::Vi).as_deref(), Some("Hỏi shop.example"));
        // A subflow says what the first such step in it does.
        assert_eq!(
            says("call", Locale::En).as_deref(),
            Some("Asks shop.example")
        );
    });
}
