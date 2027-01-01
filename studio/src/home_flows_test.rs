//! What the cards of Home say about the last runs, and what the first day gives.
use super::known::named;
use super::sketch::{Bead, Scale, Sketch, Went};
use super::*;
use crate::run_log::{End, Error, Files, Keeper, Run, Step, place_of};
use gpui::{TestAppContext, VisualTestContext, size};
use lensweft_runtime::runtime_v1::{Terminal, Value};
use serde_json::{Value as Json, json};
use std::time::SystemTime;

pub(super) const HOUR: Duration = Duration::from_secs(60 * 60);

pub(super) fn mount(app: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|cx| {
        crate::ui::init_studio_kit(cx);
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.simulate_accessibility_activation();
    cx.update(|w, _| w.activate_window());
    settle(cx);
    (studio, cx)
}

pub(super) fn settle(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
            w.simulate_next_frame(c);
        });
    }
    cx.run_until_parked();
}

pub(super) fn click(cx: &mut VisualTestContext, id: &'static str) {
    let bounds = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_click(bounds.center(), Default::default());
    settle(cx);
}

pub(super) fn says(cx: &mut VisualTestContext, text: &str) -> bool {
    cx.update(|w, _| crate::ui::spoken(w.debug_a11y_tree_json()).contains(text))
}

/// A step that writes to the log, or one with steps inside.
fn step(id: &str, ways: &[(&str, Vec<Json>)]) -> Json {
    match ways {
        [] => json!({"id": id, "kind": "action", "action": "system.log", "version": 1,
            "inputs": {"message": {"kind": "literal", "value": {"type": "Text", "value": id}}},
            "outputs": {}, "label": id}),
        [(_, body)] => json!({"id": id, "kind": "for_each", "items": "parts", "item": "part",
            "body": body, "label": id}),
        [(_, then), (_, other)] => json!({"id": id, "kind": "if",
            "condition": {"kind": "literal", "value": {"type": "Boolean", "value": true}},
            "then": then, "else": other, "label": id}),
        _ => unreachable!(),
    }
}

fn each(id: &str, body: Vec<Json>) -> Json {
    step(id, &[("body", body)])
}

pub(super) fn split(id: &str, then: Vec<Json>, other: Vec<Json>) -> Json {
    step(id, &[("then", then), ("else", other)])
}

pub(super) fn log(id: &str) -> Json {
    step(id, &[])
}

/// The step that gives a loop its list.
fn parts() -> Json {
    json!({"id": "parts", "kind": "action", "action": "text.split", "version": 1,
        "inputs": {
            "text": {"kind": "literal", "value": {"type": "Text", "value": "North, South"}},
            "delimiter": {"kind": "literal", "value": {"type": "Text", "value": ", "}},
        },
        "outputs": {"parts": "parts"}})
}

fn flow(id: &str, body: Vec<Json>) -> Vec<u8> {
    let list = |id: &str, kind: &str| json!({"id": id, "name": id, "type": kind, "scope": "local"});
    serde_json::to_vec(&json!({
        "schema_version": 1, "workflow_id": id, "name": id, "revision": 1,
        "variables": [list("parts", "List"), list("part", "Text")],
        "resources": [], "subflows": [], "layout": {"positions": {}}, "body": body,
    }))
    .unwrap()
}

fn drawn(body: Vec<Json>) -> Sketch {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Flow.lwflow");
    std::fs::write(&path, flow("flow", body)).unwrap();
    let document = Document::open(path).unwrap();
    if let Document::ReadOnly { workflow, .. } = &document {
        panic!("{:?}", workflow.reason());
    }
    Sketch::of_draft(
        document.editable().expect("an ordinary workflow"),
        Locale::En,
    )
}

fn body_at(path: &Path) -> Option<u64> {
    look_at(path, Locale::En, None).unwrap().seen.body
}

/// A run of the file in this place, as it is now.
pub(super) fn ran(path: &Path, ago: Duration, end: End, step: Option<(u32, &str)>) -> Run {
    let failed = end == End::Failed;
    let id = shown_name(path).to_lowercase();
    let flow = Id::new(&id).unwrap();
    Run {
        pending: None,
        workflow: shown_name(path),
        place: Some(place_of(&flow, path)),
        flow: Some(flow),
        body: body_at(path),
        started: SystemTime::now() - ago,
        duration: Duration::from_millis(400),
        end,
        stop_id: None,
        step: step.map(|(number, name)| Step {
            number,
            name: name.into(),
        }),
        error: failed.then_some(Error::Column),
        files: Files::of(vec!["orders.csv".into()], false),
        rows_read: None,
        rows_made: (!failed).then_some(33),
    }
}

/// These files in Recent, the first one newest, and these runs in the list.
pub(super) fn at_home(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    dir: &Path,
    files: &[&Path],
    runs: Vec<Run>,
) {
    studio.update_in(cx, |s, w, c| {
        for path in files.iter().rev() {
            s.change_recents(RecentEdit::Visit(path, preferences::now(), None), c);
        }
        let log = Keeper::open(dir.join("log"));
        runs.into_iter().for_each(|run| log.record(run));
        assert!(log.flush(Duration::from_secs(10)));
        s.run_log = Some(log.into());
        s.start_at_home(w, c);
    });
    for _ in 0..3 {
        settle(cx);
        cx.executor().advance_clock(PATIENCE);
    }
    settle(cx);
}

pub(super) fn written(dir: &Path, name: &str, body: Vec<Json>) -> PathBuf {
    let path = dir.join(format!("{name}.lwflow"));
    std::fs::write(&path, flow(&name.to_lowercase(), body)).unwrap();
    path
}

pub(super) fn names(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<String> {
    studio.read_with(cx, |s, _| {
        let rows = s.home_rows("");
        rows.iter().map(|row| s.row_name(row)).collect()
    })
}

pub(super) fn went(studio: &Entity<Studio>, cx: &mut VisualTestContext, at: usize) -> Went {
    studio.read_with(cx, |s, _| {
        let home = s.home.as_ref().unwrap();
        s.known(home, s.home_rows(""))[at].went()
    })
}

pub(super) fn wait_for_run(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    for _ in 0..200 {
        settle(cx);
        cx.executor().advance_clock(Duration::from_millis(50));
        if studio.read_with(cx, |s, _| s.last_report().is_some()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("it did not run");
}

/// What Home shows of the sample is what its steps give, in both languages.
#[gpui::test]
fn the_sample_gives_what_home_shows(app: &mut TestAppContext) {
    let (studio, cx) = mount(app);
    for locale in Locale::ALL {
        studio.update_in(cx, |s, w, c| {
            s.home = None;
            (s.in_memory, s.results) = (None, None);
            s.document = Document::Editable(Box::new(Draft::new(Example::Blank.draft().unwrap())));
            s.preferences = Some(preferences::Store::local().unwrap());
            s.locale = locale;
            s.start_at_home(w, c);
        });
        cx.executor().advance_clock(Duration::from_secs(1));
        settle(cx);
        studio.read_with(cx, |s, _| {
            let home = s.home.as_ref().unwrap();
            assert_eq!(home.sample.as_ref().map(|sketch| sketch.steps), Some(3));
        });
        click(cx, "home-try");
        wait_for_run(&studio, cx);
        assert!(!cx.has_pending_prompt());
        studio.read_with(cx, |s, _| {
            let report = s.last_report().unwrap();
            assert_eq!(report.terminal, Terminal::Succeeded, "{locale:?}");
            let (_, Value::Table(table)) = report.outputs.last().unwrap() else {
                panic!("a table is what it gives")
            };
            let mut gives = vec![
                table
                    .columns()
                    .map(|column| column.name.to_string())
                    .collect::<Vec<_>>(),
            ];
            gives.extend(table.rows().iter().map(|row| row.cells().to_vec()));
            let shown: Vec<Vec<String>> = { sample::Sample::of(locale).gives.iter() }
                .map(|row| row.map(str::to_owned).to_vec())
                .collect();
            assert_eq!(gives, shown, "{locale:?}");
            assert!(s.document.path().is_none(), "it is a new workflow");
        });
    }
}

/// Every way to begin opens a new workflow at its step.
#[gpui::test]
fn a_way_to_begin_opens_the_form_of_its_step(app: &mut TestAppContext) {
    let (studio, cx) = mount(app);
    for (at, (_, id, version)) in flows::FIRSTS.into_iter().enumerate() {
        if id == flows::COMPARE {
            continue;
        }
        studio.update_in(cx, |s, w, c| {
            s.home = None;
            s.document = Document::Editable(Box::new(Draft::new(Example::Blank.draft().unwrap())));
            s.start_at_home(w, c);
        });
        settle(cx);
        click(cx, format!("home-first-{at}").leak());
        studio.read_with(cx, |s, _| {
            assert!(s.home.is_none(), "{id}");
            assert!(
                s.document.editable().unwrap().document().body().is_empty(),
                "{id}"
            );
            assert!(s.picker.is_some(), "{id}: its form is open");
            let entry = crate::catalog::registered_entry(id, version);
            assert!(entry.is_some() || id == crate::catalog::LOOP_ID, "{id}");
        });
        studio.update(cx, |s, _| s.picker = None);
    }
}

#[gpui::test]
fn what_stopped_stands_first_and_opens_at_its_step(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let fine = written(dir.path(), "Fine", vec![log("One"), log("Two")]);
    let body = vec![
        log("Read"),
        split("Ask", vec![log("Compare")], vec![]),
        log("Write"),
    ];
    let bad = written(dir.path(), "Bad", body);
    let new = written(dir.path(), "New", vec![log("Only")]);
    let runs = vec![
        ran(&fine, HOUR * 3, End::Finished, None),
        ran(&bad, HOUR * 2, End::Failed, Some((3, "Compare"))),
    ];
    at_home(&studio, cx, dir.path(), &[&new, &fine, &bad], runs);
    assert_eq!(names(&studio, cx), ["Bad", "New", "Fine"]);
    assert_eq!(went(&studio, cx, 0), Went::To(3));
    assert_eq!(went(&studio, cx, 1), Went::Unknown);
    assert_eq!(went(&studio, cx, 2), Went::Through);
    assert!(says(cx, "Bad, Stopped at step 3, "));
    assert!(says(cx, "4 steps"));
    assert!(cx.debug_bounds("home-why").is_some());
    assert!(
        cx.debug_bounds("home-several").is_none(),
        "one says it itself"
    );
    click(cx, "home-row-step-0");
    studio.read_with(cx, |s, _| {
        assert_eq!(s.document.path(), Some(bad.as_path()));
        let chosen = s.document.editable().unwrap().selected.clone();
        assert_eq!(chosen.as_ref().map(Id::as_str), Some("Compare"));
        assert!(s.in_memory.is_none(), "it only looks");
    });
}

#[gpui::test]
fn only_several_that_stopped_have_a_sentence(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let [a, b, c] = ["A", "B", "C"].map(|name| written(dir.path(), name, vec![log("One")]));
    let runs = vec![
        ran(&a, HOUR, End::Failed, Some((1, "One"))),
        ran(&b, HOUR, End::Finished, None),
        ran(&c, HOUR, End::Failed, Some((1, "One"))),
    ];
    at_home(&studio, cx, dir.path(), &[&a, &b, &c], runs);
    assert_eq!(names(&studio, cx), ["A", "C", "B"]);
    assert!(cx.debug_bounds("home-several").is_some());
    assert!(says(cx, "A and C stopped. 1 finished."));
}

/// Only what finished is counted: one here never ran and one is gone.
#[gpui::test]
fn the_sentence_counts_only_what_finished(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let files = ["A", "B", "C", "D", "E", "F"];
    let files = files.map(|name| written(dir.path(), name, vec![log("One")]));
    let [a, b, c, d, _, f] = &files;
    let runs = vec![
        ran(a, HOUR, End::Failed, Some((1, "One"))),
        ran(b, HOUR, End::Failed, Some((1, "One"))),
        ran(c, HOUR, End::Finished, None),
        ran(d, HOUR, End::Finished, None),
        ran(f, HOUR, End::Finished, None),
    ];
    std::fs::remove_file(f).unwrap();
    let paths = files.each_ref().map(PathBuf::as_path);
    at_home(&studio, cx, dir.path(), &paths, runs);
    assert!(says(cx, "A and B stopped. 2 finished."));
}

/// Properties and Results say of the last run what the card said, and nothing
/// else is said about the opening, except for a screen reader.
#[gpui::test]
fn an_opened_workflow_keeps_the_words_of_its_card(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let fine = written(dir.path(), "Fine", vec![log("One"), log("Two")]);
    let copy = written(dir.path(), "Copy", vec![log("One")]);
    let edited = written(dir.path(), "Edited", vec![log("One")]);
    let runs = vec![
        ran(&fine, HOUR * 3, End::Finished, None),
        ran(&edited, HOUR, End::Finished, None),
    ];
    written(dir.path(), "Edited", vec![log("One"), log("Two")]);
    at_home(&studio, cx, dir.path(), &[&fine, &copy, &edited], runs);
    for (at, told) in [
        ("home-row-open-0", "33 rows made "),
        ("home-row-open-1", "Not run yet"),
        ("home-row-open-2", "Changed since the last run, "),
    ] {
        click(cx, at);
        cx.executor().advance_clock(Duration::from_millis(400));
        settle(cx);
        assert!(says(cx, &format!("Last run: {told}")), "{told}");
        assert!(cx.debug_bounds("studio-status").is_none(), "{told}");
        let name = studio.read_with(cx, |s, _| s.document.title());
        assert!(says(cx, &format!("Opened {name}")));
        studio.update_in(cx, |s, w, c| s.open_home(w, c));
        settle(cx);
    }
}

/// A step in the room of a loop has its name under it, like the others.
#[test]
fn a_step_inside_a_loop_has_a_name() {
    let sketch = drawn(vec![parts(), each("Each", vec![log("Write")])]);
    let names = Scale::LARGE.named(&sketch.beads);
    assert_eq!(names[1..], ["Each", "Write"]);
    // Two ways lie over each other, so there is no place for names.
    let sketch = drawn(vec![split("Ask", vec![log("Yes")], vec![log("No")])]);
    assert_eq!(Scale::LARGE.named(&sketch.beads), ["Ask"]);
}

/// The run on the line is one of this file as it is now, or none.
#[gpui::test]
fn a_run_of_another_version_or_a_copy_leaves_no_mark(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let old = written(dir.path(), "Old", vec![log("One"), log("Two")]);
    let renamed = written(dir.path(), "Renamed", vec![log("One")]);
    let whole = written(dir.path(), "Whole", vec![log("One")]);
    let mut unknown = ran(&whole, HOUR, End::Finished, None);
    unknown.body = None;
    let runs = vec![
        ran(&old, HOUR, End::Failed, Some((2, "Two"))),
        ran(&renamed, HOUR, End::Finished, None),
        unknown,
    ];
    // One has a step more, one only another name for its step.
    written(
        dir.path(),
        "Old",
        vec![log("One"), log("Two"), log("Three")],
    );
    let text = std::fs::read_to_string(&renamed).unwrap();
    std::fs::write(
        &renamed,
        text.replace("\"label\":\"One\"", "\"label\":\"First\""),
    )
    .unwrap();
    let copy = dir.path().join("Copy.lwflow");
    std::fs::copy(&whole, &copy).unwrap();
    at_home(
        &studio,
        cx,
        dir.path(),
        &[&copy, &old, &renamed, &whole],
        runs,
    );
    // What failed was not this version of Old, so it does not stand first.
    assert_eq!(names(&studio, cx), ["Copy", "Old", "Renamed", "Whole"]);
    assert!(says(cx, "Old, Changed since the last run, "));
    assert!(
        says(cx, "Copy, Not run yet, "),
        "its runs belong to the other file"
    );
    assert_eq!(went(&studio, cx, 1), Went::Unknown);
    assert!(cx.debug_bounds("home-why").is_none());
    assert!(cx.debug_bounds("home-row-step-0").is_none());
    assert_eq!(
        went(&studio, cx, 2),
        Went::Through,
        "a name changes nothing"
    );
    assert_eq!(
        went(&studio, cx, 3),
        Went::Unknown,
        "nobody knows which one ran"
    );
}

/// The column comes from the workflow, by its place in the step.
#[test]
fn the_reason_names_the_column_when_its_place_is_known() {
    let says = |column, locale| named("Compare prices", Error::Column, column, &[], locale);
    assert_eq!(
        says(Some("Price"), Locale::En),
        "Compare prices needs the column Price."
    );
    assert_eq!(says(Some("Giá"), Locale::Vi), "Compare prices cần cột Giá.");
    assert!(says(None, Locale::En).starts_with("Compare prices needs a column that"));
    let draft = sample::Sample::of(Locale::En).draft("/orders.csv").unwrap();
    let sketch = Sketch::of_draft(&draft, Locale::En);
    assert_eq!(sketch.name_of(2), Some("Keep the paid ones"));
    assert_eq!(sketch.column_of(2, 0), Some("Status"));
    assert_eq!(sketch.column_of(3, 0), Some("Shop"));
    assert_eq!(sketch.column_of(1, 0), None);
}

/// Home reads the name from the file after reopening the list of runs.
#[gpui::test]
fn home_names_a_saved_compare_column_only_for_the_workflow_that_ran(app: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let reference = |table, name| {
        json!({
            "table_id": table, "provider_id": "p", "schema_id": "s", "schema_revision": "r",
            "column_id": format!("column_p_0000000000000001:{name}")
        })
    };
    let text = json!({"kind": "text", "ignore_case": false});
    let pair = |left, right| {
        json!({
            "left": reference("left", left), "right": reference("right", right),
            "compare": {"left": text, "right": text, "ignore_spaces": false}
        })
    };
    let mut price = pair("Price", "Total");
    // This pair has distinct column identities from the match pair.
    price["left"]["column_id"] = json!("column_p_0000000000000002:Price");
    price["right"]["column_id"] = json!("column_p_0000000000000002:Total");
    price["label"] = json!("Amount");
    price["left_name"] = json!("Price A");
    price["right_name"] = json!("Price B");
    let draft = |id| {
        let variable =
            |id, scope| json!({"id": id, "name": id, "type": "DataTable", "scope": scope});
        json!({
            "schema_version": 1, "workflow_id": id, "name": id, "revision": 1,
            "variables": [variable("left", "input"), variable("right", "input"), variable("out", "output")],
            "resources": [], "subflows": [], "layout": {"positions": {}},
            "body": [{
                "id": "compare", "kind": "action", "action": "data.join", "version": 3,
                "label": "Compare prices",
                "inputs": {
                    "left": {"kind": "variable", "id": "left"},
                    "right": {"kind": "variable", "id": "right"},
                    "options": {"kind": "literal", "value": {"type": "JSON", "value": {
                        "pairs": [pair("Order", "Order ID")], "values": [price], "rows": "all",
                        "status": {"name": "Status", "only_left": "Left", "only_right": "Right", "same": "Same"}
                    }}}
                },
                "outputs": {"table": "out"}
            }]
        }).to_string()
    };
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let mut rows = Vec::new();
    let [same, changed, old] = ["same", "changed", "old"].map(|id| {
        let path = dir.path().join(format!("{id}.lwflow"));
        let wire = draft(id);
        std::fs::write(&path, &wire).unwrap();
        let body = body_at(&path).expect("an editable comparison workflow");
        let place = place_of(&Id::new(id).unwrap(), &path);
        let mut row = json!({
            "workflow": id, "workflow_id": id, "workflow_place": place, "workflow_body": body,
            "started": now - 1000, "duration": 0, "end": "failed", "step": [1, "Compare prices"],
            "error": "column", "files": [], "more_files": 0, "folder": false,
            "rows_read": null, "rows_made": null
        });
        if id != "old" {
            row["compare_column"] = json!([1, 1, 0]);
        }
        if id == "changed" {
            std::fs::write(&path, wire.replace(":Total", ":Renamed")).unwrap();
            assert_ne!(body_at(&path), Some(body));
        }
        rows.push(row);
        path
    });
    let folder = dir.path().join("log");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(
        folder.join("run-log.json"),
        json!({
            "version": 1, "recording": true, "switched": 0, "cleared": 0, "runs": rows
        })
        .to_string(),
    )
    .unwrap();
    at_home(&studio, cx, dir.path(), &[&same, &changed, &old], vec![]);
    studio.read_with(cx, |s, _| {
        let cards = s.known(s.home.as_ref().unwrap(), s.home_rows(""));
        let card = |path: &Path| {
            cards
                .iter()
                .find(|card| card.row == Row::File(path.into()))
                .unwrap()
        };
        let unchanged = card(&same);
        assert_eq!(
            unchanged.why(Locale::En).as_deref(),
            Some("Compare prices needs the column Total.")
        );
        assert_eq!(
            unchanged.why(Locale::Vi).as_deref(),
            Some("Compare prices cần cột Total.")
        );
        let edited = card(&changed);
        assert!(
            edited.line.starts_with("Changed since the last run"),
            "{}",
            edited.line
        );
        assert_eq!(edited.why(Locale::En), None);
        assert!(
            card(&old)
                .why(Locale::En)
                .unwrap()
                .starts_with("Compare prices needs a column that")
        );
    });
}

fn numbers(beads: &[Bead]) -> Vec<(u32, u32)> {
    beads
        .iter()
        .map(|bead| (bead.number, bead.folded))
        .collect()
}

/// A long workflow is folded in the middle and never drawn smaller.
#[test]
fn a_long_workflow_folds_and_keeps_the_step_that_stopped() {
    let ids: Vec<_> = (1..=25).map(|at| format!("s{at}")).collect();
    let sketch = drawn(ids.iter().map(|id| log(id)).collect());
    assert_eq!(sketch.steps, 25);
    let room = 320.;
    for stopped in 0..=25 {
        let shown = Scale::SMALL.fit(&sketch.beads, stopped, room);
        let shown = numbers(&shown);
        let steps = shown.iter().filter(|(_, folded)| *folded == 0).count() as u32;
        let folded: u32 = shown.iter().map(|(_, folded)| folded).sum();
        assert_eq!(
            steps + folded,
            25,
            "every step is there or counted: {shown:?}"
        );
        assert!(shown.len() <= 7, "{shown:?}");
        if stopped > 0 {
            assert!(shown.contains(&(stopped, 0)), "{stopped}: {shown:?}");
        }
    }
}

#[test]
fn ways_inside_ways_fold_and_keep_the_step_that_stopped() {
    // 1, 2 If ( 3 If ( 4 | 5 ), 6 | 7 ), 8 If ( 9 Loop ( 10 11 ) | 12 ), 13
    let sketch = drawn(vec![
        parts(),
        split(
            "a",
            vec![split("b", vec![log("c")], vec![log("d")]), log("e")],
            vec![log("f")],
        ),
        split(
            "g",
            vec![each("h", vec![log("i"), log("j")])],
            vec![log("k")],
        ),
        log("l"),
    ]);
    assert_eq!(sketch.steps, 13);
    fn all(beads: &[Bead], into: &mut Vec<u32>, folded: &mut u32) {
        for bead in beads {
            if bead.folded == 0 {
                into.push(bead.number);
            }
            *folded += bead.folded;
            bead.ways.iter().for_each(|way| all(way, into, folded));
        }
    }
    for scale in [
        Scale::SMALL,
        Scale::LARGE,
        Scale::SMALL.low(),
        Scale::LARGE.low(),
    ] {
        for stopped in 0..=13 {
            let (mut steps, mut folded) = (Vec::new(), 0);
            all(
                &scale.fit(&sketch.beads, stopped, 320.),
                &mut steps,
                &mut folded,
            );
            assert_eq!(steps.len() as u32 + folded, 13, "{stopped}: {steps:?}");
            assert!(
                stopped == 0 || steps.contains(&stopped),
                "{stopped}: {steps:?}"
            );
        }
    }
}

/// The card grows into the canvas and the canvas goes back into it, within the
/// time that was given. With motion off it is a plain change.
#[gpui::test]
fn opening_is_a_zoom_only_with_motion(app: &mut TestAppContext) {
    assert!(zoom::LASTS < Duration::from_millis(200));
    let dir = tempfile::tempdir().unwrap();
    let (studio, cx) = mount(app);
    let path = written(dir.path(), "One", vec![log("One")]);
    at_home(&studio, cx, dir.path(), &[&path], vec![]);
    let zooms = |cx: &mut VisualTestContext| studio.read_with(cx, |s, _| s.zoom.is_some());
    for moves in [false, true] {
        cx.update(|_, c| c.set_reduce_motion(!moves));
        click(cx, "home-row-open-0");
        assert_eq!(zooms(cx), moves, "into it");
        studio.read_with(cx, |s, _| {
            assert_eq!(s.document.path(), Some(path.as_path()))
        });
        cx.executor().advance_clock(zoom::LASTS);
        settle(cx);
        assert!(!zooms(cx));
        click(cx, "designer-home");
        assert_eq!(zooms(cx), moves, "back");
        cx.executor().advance_clock(zoom::LASTS);
        settle(cx);
        assert!(!zooms(cx));
    }
}
