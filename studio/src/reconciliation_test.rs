// Synthetic customer statement reconciliation, using only the mounted controls.
use super::*;
use runtime_v1::Terminal;
use std::path::Path;

const FIRST: [&str; 2] = [
    "id,amount\n0009,90\n0007,7.00\n0002,25\n0001,100\n",
    "id,amount\n0004,50\n0002,250\n0007,7.00\n0003,30\n",
];
const NEXT: [&str; 2] = [
    "id,amount\n0102,0\n0100,9007199254740993\n0101,1\n",
    "id,amount\n0101,1\n0100,9007199254740992\n0103,4\n",
];
const HEADER: &str = "\u{feff}id,amount (Unpaid),amount (Ledger),Difference\r\n";
const FIRST_ROWS: &str = "0009,90,\"\",Only in Unpaid\r\n\
                          0002,25,250,amount\r\n\
                          0001,100,\"\",Only in Unpaid\r\n\
                          0004,\"\",50,Only in Ledger\r\n\
                          0003,\"\",30,Only in Ledger\r\n";
const NEXT_ROWS: &str = "0102,0,\"\",Only in Unpaid\r\n\
                         0100,9007199254740993,9007199254740992,amount\r\n\
                         0103,\"\",4,Only in Ledger\r\n";

fn prepare(cx: &mut VisualTestContext, files: Option<&[PathBuf; 2]>) {
    cx.executor().advance_clock(Duration::from_secs(1));
    click(cx, "runtime-v1-run");
    for (index, selector) in ["run-file-browse-0", "run-file-browse-1"]
        .into_iter()
        .enumerate()
    {
        if let Some(files) = files {
            click(cx, selector);
            select_comparison_file(cx, &files[index]);
        } else {
            let confirm = ["run-file-confirm-0", "run-file-confirm-1"][index];
            if cx.debug_bounds(confirm).is_some() {
                click(cx, confirm);
            }
        }
        comparison_pause(cx);
    }
}

fn finish(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Terminal {
    for _ in 0..200 {
        if studio.read_with(cx, |s, _| s.in_memory.is_none()) {
            return terminal(studio, cx);
        }
        comparison_pause(cx);
    }
    panic!("the run did not close");
}

fn export(studio: &Entity<Studio>, cx: &mut VisualTestContext, path: &Path, rows: &str) {
    crate::studio::results::tests::choose_entry(cx, "run-export-save");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(path.to_owned()));
    for _ in 0..200 {
        comparison_pause(cx);
        if studio.read_with(cx, |s, _| s.result_export.active.is_none()) {
            break;
        }
    }
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        format!("{HEADER}{rows}")
    );
}

fn no_new_table(cx: &mut VisualTestContext) {
    crate::studio::results::tests::saves_no_table(cx, true);
    assert!(cx.debug_bounds("result-rows").is_none());
    // What the run before it gave is still there, among all results.
    if cx.debug_bounds("results-list").is_none() {
        crate::studio::results::tests::choose_entry(cx, "results-toggle-list");
    }
    assert!(says(cx, "Previous run"));
}

#[gpui::test]
fn reconciliation_two_months_and_interrupted_runs(app: &mut TestAppContext) {
    app.update(gpui_component::init);
    let folder = folder();
    let dir = folder.path();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(&studio, cx, dir, FIRST);
    wait_for_comparison(
        cx,
        "1 same · 1 different · 2 only in Unpaid · 2 only in Ledger",
    );
    click(cx, "table-form-apply");
    let made = bytes(&studio, cx);
    let wire: Wire = serde_json::from_slice(&made).unwrap();
    assert_eq!(wire["body"].as_array().unwrap().len(), 3);
    prepare(cx, None);
    click(cx, "runtime-v1-submit");
    assert_eq!(finish(&studio, cx), Terminal::Succeeded);
    export(&studio, cx, &dir.join("first.csv"), FIRST_ROWS);

    let saved = dir.join("check.lwflow");
    keys(cx, "ctrl-s");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(saved.clone()));
    for _ in 0..200 {
        comparison_pause(cx);
        if saved.exists() {
            break;
        }
    }
    assert_eq!(std::fs::read(&saved).unwrap(), made);
    keys(cx, "ctrl-o");
    select_comparison_file(cx, &saved);
    comparison_pause(cx);
    assert_eq!(bytes(&studio, cx), made);
    assert!(studio.read_with(cx, |s, _| s.last_report().is_none()));

    let mut next = [dir.join("new-left.csv"), dir.join("new-right.csv")];
    for (path, text) in next.iter().zip(NEXT) {
        std::fs::write(path, text).unwrap();
    }
    prepare(cx, Some(&next));
    click(cx, "runtime-v1-submit");
    assert_eq!(finish(&studio, cx), Terminal::Succeeded);
    export(&studio, cx, &dir.join("next.csv"), NEXT_ROWS);
    assert_eq!(bytes(&studio, cx), made);

    // Pause on the first event so Stop cannot race the tiny CSVs.
    prepare(cx, Some(&next));
    let (reached, started) = mpsc::channel();
    let (resume, worker) = mpsc::channel();
    studio.read_with(cx, |s, _| {
        *s.in_memory.as_ref().unwrap().worker_pause.borrow_mut() = Some(progress::WorkerPause {
            after: 0,
            reached,
            resume: worker,
        });
    });
    click(cx, "runtime-v1-submit");
    started.recv_timeout(Duration::from_secs(15)).unwrap();
    assert!(cx.debug_bounds("run-results-running").is_some());
    // What the last run gave is in sight, and waits for the new one.
    click(cx, "results-export-menu");
    assert!(cx.debug_bounds("run-export-save").is_none());
    assert!(cx.debug_bounds("run-export-copy").is_none(), "it opens nothing");
    assert!(says(cx, "Wait for the new results"));
    assert!(!cx.did_prompt_for_new_path());
    keys(cx, "shift-f5");
    resume.send(()).unwrap();
    assert_eq!(finish(&studio, cx), Terminal::Stopped);
    no_new_table(cx);

    for (side, name) in [(1, "Ledger"), (0, "Unpaid")] {
        next[side] = dir.join(format!("duplicate-{side}.csv"));
        std::fs::write(&next[side], "id,amount\n0999,18\n0999,19\n").unwrap();
        prepare(cx, Some(&next));
        click(cx, "runtime-v1-submit");
        assert_eq!(
            finish(&studio, cx),
            Terminal::Failed(runtime_v1::Failure::DuplicateKey)
        );
        assert!(says(
            cx,
            &format!("{name} has the same id in more than one row: “0999”")
        ));
        no_new_table(cx);
        std::fs::write(&next[side], NEXT[side]).unwrap();
    }
    assert_eq!(bytes(&studio, cx), made);
}

fn gap(studio: &Entity<Studio>, cx: &mut VisualTestContext, key: &str) {
    let center = studio.read_with(cx, |s, _| {
        s.canvas_controls.borrow()[key].bounds.get().center()
    });
    cx.simulate_click(center, Modifiers::default());
    settle(cx);
    assert!(
        studio.read_with(cx, |s, _| s.picker.is_some()),
        "open {key}"
    );
}

fn nested(app: &mut TestAppContext, branch: &str) {
    app.update(gpui_component::init);
    // A pre-existing control structure. Insert both readers ahead of it and
    // use its empty + slot for the actual comparison.
    let shell = if branch == "then" {
        flow(
            json!([]),
            json!([{"kind":"if","id":"gate","version":2,
        "condition":{"kind":"literal","value":{"type":"Boolean","value":true}},
        "then":[],"else":[]}]),
        )
    } else {
        flow(
            json!([
                variable("months", "List", "local"),
                variable("month", "Text", "local")
            ]),
            json!([{"kind":"action","id":"split","action":"text.split","version":1,
        "inputs":{"text":typed("Text","a,b"),"delimiter":typed("Text",",")},"outputs":{"parts":"months"}},
        {"kind":"for_each","id":"gate","items":"months","item":"month","body":[]}]),
        )
    };
    let dir = folder();
    let (studio, cx) = mount(app, &shell, Locale::En, false);
    resize(cx, (1440., 900.));
    for (i, name) in ["unpaid.csv", "ledger.csv"].into_iter().enumerate() {
        let path = dir.path().join(name);
        std::fs::write(&path, FIRST[i]).unwrap();
        if i == 0 {
            gap(&studio, cx, "insert/~");
        } else {
            keys(cx, "a");
        }
        cx.simulate_input("Read CSV");
        keys(cx, "enter");
        click(cx, "read-browse");
        select_comparison_file(cx, &path);
        wait_for_comparison(cx, "4 rows");
        click(cx, "table-form-apply");
        for _ in 0..200 {
            if !studio.read_with(cx, |s, _| s.reads_file_columns()) {
                break;
            }
            comparison_pause(cx);
        }
    }
    let contents = |cx: &mut VisualTestContext| {
        let wire: Wire = serde_json::from_slice(&bytes(&studio, cx)).unwrap();
        (wire["body"].clone(), wire["variables"].clone())
    };
    let before = contents(cx);
    gap(&studio, cx, &format!("insert/gate/{branch}/~"));
    cx.simulate_input("Compare tables");
    settle(cx);
    click(cx, "picker-compare-authorized");
    wait_for_comparison(
        cx,
        "1 same · 1 different · 2 only in Unpaid · 2 only in Ledger",
    );
    click(cx, "table-form-apply");
    let added = contents(cx);
    let node = &added.0.as_array().unwrap().last().unwrap()[branch][0];
    assert_eq!(node["action"], "data.join");
    assert_eq!(node["version"], 3);
    keys(cx, "ctrl-z");
    assert_eq!(contents(cx), before);
    keys(cx, "ctrl-shift-z");
    assert_eq!(contents(cx), added);
    prepare(cx, None);
    click(cx, "runtime-v1-submit");
    assert_eq!(finish(&studio, cx), Terminal::Succeeded);
    studio.read_with(cx, |s, _| {
        let events = &s.last_report().unwrap().events;
        let count = events
            .iter()
            .filter(|event| node["id"] == event.node.as_str() && event.phase == Phase::Completed)
            .count();
        assert_eq!(count, if branch == "then" { 1 } else { 2 });
    });
    keys(cx, "ctrl-z");
    assert_eq!(contents(cx), before);
    assert!(says(cx, "From before your last change"));
}

#[gpui::test]
fn reconciliation_inside_if(app: &mut TestAppContext) {
    nested(app, "then");
}

#[gpui::test]
fn reconciliation_inside_loop(app: &mut TestAppContext) {
    nested(app, "body");
}

/// The only difference is beyond the sixteen automatically selected values.
#[gpui::test]
fn reconciliation_needs_consent_to_omit_amount(app: &mut TestAppContext) {
    app.update(gpui_component::init);
    let dir = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    let columns = (1..=16).map(|i| format!("v{i},")).collect::<String>();
    let statements =
        [17, 18].map(|amount| format!("id,{columns}amount\n001,{}{amount}\n", "x,".repeat(16)));
    compare_fresh(
        &studio,
        cx,
        dir.path(),
        statements.each_ref().map(String::as_str),
    );
    let before = bytes(&studio, cx);
    wait_for_comparison(cx, "1 same");
    click(cx, "table-form-apply");
    assert_eq!(bytes(&studio, cx), before, "Apply must wait for consent");
    assert!(says(cx, "Left out of the first table (1) · amount"));
    click(cx, "compare-accept-columns");
    assert!(says(cx, "Left out of the second table (1) · amount"));
    click(cx, "table-form-apply");
    let saved: Wire = serde_json::from_slice(&bytes(&studio, cx)).unwrap();
    assert_eq!(saved["body"][2]["action"], "data.join");
    assert_eq!(saved["body"][2]["version"], 3);
}
